import { afterAll, beforeEach, describe, expect, test } from "bun:test";
import { IPC_VERSION } from "../src/ipc-types.ts";
import { IpcClient, Store, busReceive, store } from "../src/ipc-client.ts";

const trackedKeys = ["__busSend", "setTimeout", "clearTimeout"] as const;
const savedDescriptors = new Map<string, PropertyDescriptor | undefined>();
for (const key of trackedKeys) {
	savedDescriptors.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
}

const savedConsoleWarn = console.warn;
const savedConsoleError = console.error;

const sent: string[] = [];

function installFakeBus(): void {
	globalThis.__busSend = (json: string) => {
		sent.push(json);
	};
}

function removeFakeBus(): void {
	Reflect.deleteProperty(globalThis, "__busSend");
}

afterAll(() => {
	console.warn = savedConsoleWarn;
	console.error = savedConsoleError;
	for (const key of trackedKeys) {
		const desc = savedDescriptors.get(key);
		if (desc === undefined) {
			Reflect.deleteProperty(globalThis, key);
		} else {
			Object.defineProperty(globalThis, key, desc);
		}
	}
});

beforeEach(() => {
	sent.length = 0;
	console.warn = savedConsoleWarn;
	console.error = savedConsoleError;
	installFakeBus();
});

describe("IpcClient live mode", () => {
	test("subscribe sends the envelope and delivers the event", async () => {
		const client = IpcClient.create();
		expect(client.isMock).toBe(false);
		await client.ready;

		const received: unknown[] = [];
		const off = client.subscribe("audio.sink.default", (payload) => {
			received.push(payload);
		});

		expect(sent.map((s) => JSON.parse(s))).toEqual([
			{ v: IPC_VERSION, type: "subscribe", channel: "audio.sink.default" },
		]);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "audio.sink.default",
				payload: { volume: 80, muted: false },
			}),
		);

		expect(received).toEqual([{ volume: 80, muted: false }]);
		off();
	});

	test("prefix match delivers matching events and ignores channels sharing only a segment prefix", () => {
		const client = IpcClient.create();
		const received: unknown[] = [];
		const off = client.subscribe("hyprland.*", (payload) => {
			received.push(payload);
		});

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "hyprland.active_workspace",
				payload: { id: 1, name: "1", monitor: "DP-1" },
			}),
		);
		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "hyprland_extra.active",
				payload: { id: 2 },
			}),
		);
		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "hyprland",
				payload: { id: 3 },
			}),
		);

		expect(received).toEqual([{ id: 1, name: "1", monitor: "DP-1" }]);
		off();
	});

	test("unsubscribe is sent only when the last subscription for that channel goes", () => {
		const client = IpcClient.create();
		const off1 = client.subscribe("system.cpu", () => {});
		const off2 = client.subscribe("system.cpu", () => {});

		expect(sent.length).toBe(2);
		sent.length = 0;

		off1();
		expect(sent).toEqual([]);

		off2();
		expect(sent.map((s) => JSON.parse(s))).toEqual([
			{ v: IPC_VERSION, type: "unsubscribe", channel: "system.cpu" },
		]);
	});

	test("a channel used by two clients is unsubscribed only when both are done", () => {
		const off1 = IpcClient.create().subscribe("system.memory", () => {});
		const off2 = IpcClient.create().subscribe("system.memory", () => {});
		sent.length = 0;

		off1();
		off1();
		expect(sent).toEqual([]);

		off2();
		expect(sent.map((s) => JSON.parse(s).type)).toEqual(["unsubscribe"]);
	});

	test("a reply resolves its command", async () => {
		const client = IpcClient.create();
		const promise = client.command("ui.toggle", { key: "bar" });

		const cmd = JSON.parse(sent[0]!);
		expect(cmd).toEqual({
			v: IPC_VERSION,
			type: "command",
			id: cmd.id,
			channel: "ui.toggle",
			payload: { key: "bar" },
		});

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "reply",
				id: cmd.id,
				channel: "ui.toggle",
				payload: { value: true },
			}),
		);

		await expect(promise).resolves.toEqual({ value: true });
	});

	test("an error rejects its command with code and message", async () => {
		const client = IpcClient.create();
		const promise = client.command("hyprland.dispatch", { cmd: "bad" });
		const cmd = JSON.parse(sent[0]!);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "error",
				id: cmd.id,
				channel: "hyprland.dispatch",
				payload: { code: "internal", message: "dispatch failed" },
			}),
		);

		await expect(promise).rejects.toThrow("internal: dispatch failed");
	});

	test("command times out after 5 seconds using stubbed timers", async () => {
		const origSetTimeout = globalThis.setTimeout;
		const origClearTimeout = globalThis.clearTimeout;
		let capturedFn: (() => void) | undefined;
		let capturedMs: number | undefined;
		let nextId = 1;

		globalThis.setTimeout = ((fn: () => void, ms?: number) => {
			capturedFn = fn;
			capturedMs = ms;
			return nextId++ as unknown as ReturnType<typeof setTimeout>;
		}) as typeof setTimeout;
		globalThis.clearTimeout = (() => {}) as typeof clearTimeout;

		try {
			const client = IpcClient.create();
			const promise = client.command("apps.launch", { id: "firefox.desktop" });

			expect(capturedMs).toBe(5_000);
			expect(capturedFn).toBeDefined();
			capturedFn!();

			await expect(promise).rejects.toThrow("command timeout: apps.launch");
		} finally {
			globalThis.setTimeout = origSetTimeout;
			globalThis.clearTimeout = origClearTimeout;
		}
	});

	test("two live clients do not settle or log errors for each other's commands", async () => {
		const errors: unknown[][] = [];
		console.error = (...args: unknown[]) => {
			errors.push(args);
		};

		const client1 = IpcClient.create();
		const client2 = IpcClient.create();

		const p1 = client1.command("ui.toggle", { key: "one" });
		const p2 = client2.command("ui.toggle", { key: "two" });

		const cmd1 = JSON.parse(sent[0]!);
		const cmd2 = JSON.parse(sent[1]!);
		expect(cmd1.id).not.toBe(cmd2.id);

		let p1Settled = false;
		p1.then(
			() => {
				p1Settled = true;
			},
			() => {
				p1Settled = true;
			},
		);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "reply",
				id: cmd2.id,
				channel: "ui.toggle",
				payload: { value: false },
			}),
		);

		await expect(p2).resolves.toEqual({ value: false });
		expect(p1Settled).toBe(false);
		expect(errors).toEqual([]);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "error",
				id: cmd1.id,
				channel: "ui.toggle",
				payload: { code: "bad_request", message: "nope" },
			}),
		);

		await expect(p1).rejects.toThrow("bad_request: nope");
		expect(errors).toEqual([]);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "error",
				id: "cmd-never-sent",
				payload: { code: "unknown_command", message: "unknown" },
			}),
		);
		expect(errors.length).toBeGreaterThan(0);
	});

	test("a throwing subscriber does not stop subsequent subscribers", () => {
		const errors: unknown[][] = [];
		console.error = (...args: unknown[]) => {
			errors.push(args);
		};

		const client = IpcClient.create();
		const received: unknown[] = [];

		const off1 = client.subscribe("system.cpu", () => {
			throw new Error("boom");
		});
		const off2 = client.subscribe("system.cpu", (payload) => {
			received.push(payload);
		});

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "system.cpu",
				payload: { percent: 42 },
			}),
		);

		expect(received).toEqual([{ percent: 42 }]);
		expect(errors.length).toBe(1);

		off1();
		off2();
	});

	test("invalid JSON is ignored with a warning", () => {
		const warnings: unknown[][] = [];
		console.warn = (...args: unknown[]) => {
			warnings.push(args);
		};

		const client = IpcClient.create();
		const received: unknown[] = [];
		const off = client.subscribe("system.cpu", (payload) => {
			received.push(payload);
		});

		busReceive("{not valid json");
		busReceive("null");

		expect(received).toEqual([]);
		expect(warnings.length).toBe(2);
		off();
	});

	test("a send that throws leaves no subscription behind", () => {
		globalThis.__busSend = () => {
			throw new Error("transport down");
		};
		const client = IpcClient.create();
		const failed: unknown[] = [];
		expect(() => client.subscribe("system.memory", (p) => failed.push(p))).toThrow("transport down");

		installFakeBus();
		const off = client.subscribe("system.memory", () => {});
		busReceive(JSON.stringify({ v: IPC_VERSION, type: "event", channel: "system.memory", payload: {} }));
		expect(failed).toEqual([]);

		sent.length = 0;
		off();
		expect(sent.map((s) => JSON.parse(s).type)).toEqual(["unsubscribe"]);
	});

	test("dispose unsubscribes, rejects pending commands and stops delivery", async () => {
		const client = IpcClient.create();
		const received: unknown[] = [];
		client.subscribe("system.disk", (p) => received.push(p));
		const pending = client.command("ui.toggle", { key: "bar" });

		sent.length = 0;
		client.dispose();
		expect(sent.map((s) => JSON.parse(s))).toEqual([
			{ v: IPC_VERSION, type: "unsubscribe", channel: "system.disk" },
		]);
		await expect(pending).rejects.toThrow("client disposed");

		busReceive(JSON.stringify({ v: IPC_VERSION, type: "event", channel: "system.disk", payload: {} }));
		expect(received).toEqual([]);
	});
});

describe("IpcClient mock mode", () => {
	test("without __busSend the client is a mock, subscribe delivers the fixture, and command rejects", async () => {
		removeFakeBus();
		const client = IpcClient.create();
		expect(client.isMock).toBe(true);
		await client.ready;

		const received = await new Promise<unknown>((resolve) => {
			client.subscribe("audio.sink.default", (payload) => {
				resolve(payload);
			});
		});

		expect(received).toEqual({ volume: 52, muted: false });

		const late: unknown[] = [];
		const off = client.subscribe("audio.sink.default", (p) => late.push(p));
		off();
		await new Promise((resolve) => setTimeout(resolve, 10));
		expect(late).toEqual([]);
		await expect(client.command("ui.toggle", { key: "bar" })).rejects.toThrow(
			'[ipc:mock] no fixture command handler for "ui.toggle"',
		);
	});
});

describe("Store", () => {
	test("get, on, and dispose track updates and clean up", () => {
		const client = IpcClient.create();
		const cpuStore: Store<{ percent: number }> = store(client, "system.cpu");

		expect(cpuStore.get()).toBeUndefined();

		const firstListenerValues: number[] = [];
		const offListener = cpuStore.on((v) => {
			firstListenerValues.push(v.percent);
		});
		expect(firstListenerValues).toEqual([]);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "system.cpu",
				payload: { percent: 25 },
			}),
		);

		expect(cpuStore.get()).toEqual({ percent: 25 });
		expect(firstListenerValues).toEqual([25]);

		const lateListenerValues: number[] = [];
		cpuStore.on((v) => {
			lateListenerValues.push(v.percent);
		});
		expect(lateListenerValues).toEqual([25]);

		offListener();
		sent.length = 0;
		cpuStore.dispose();

		expect(sent.map((s) => JSON.parse(s))).toEqual([
			{ v: IPC_VERSION, type: "unsubscribe", channel: "system.cpu" },
		]);

		busReceive(
			JSON.stringify({
				v: IPC_VERSION,
				type: "event",
				channel: "system.cpu",
				payload: { percent: 99 },
			}),
		);

		expect(cpuStore.get()).toEqual({ percent: 25 });
		expect(lateListenerValues).toEqual([25]);
	});
});
