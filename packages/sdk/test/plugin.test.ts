import { afterAll, beforeEach, describe, expect, test } from "bun:test";
import { IpcClient, busReceive } from "../src/ipc-client.ts";
import type { PluginErrorCode, PluginServiceStatus } from "../src/ipc-types.ts";
import { PluginClient, PluginError, plugin } from "../src/plugin.ts";
import bridge from "./plugin-bridge.json";

// The envelopes come from the real host and broker: see `about` in the fixture.
type Step = keyof typeof bridge.steps;
type Sent = { type: string; id?: string; channel: string; payload?: unknown };

const savedSend = Object.getOwnPropertyDescriptor(globalThis, "__busSend");
const savedWarn = console.warn;
const savedError = console.error;
let sent: Sent[] = [];
let logged: string[] = [];
let client: IpcClient;
let rec: PluginClient;

/** Delivers a step's envelopes. Replies go to the last command sent. */
function play(step: Step): void {
	const id = sent.findLast((m) => m.type === "command")?.id;
	for (const envelope of bridge.steps[step]) {
		busReceive(JSON.stringify("id" in envelope ? { ...envelope, id } : envelope));
	}
}

/** Lets promises that have settled run their callbacks. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

async function failure(promise: Promise<unknown>): Promise<PluginError> {
	const error = await promise.then(
		() => undefined,
		(e: unknown) => e,
	);
	expect(error).toBeInstanceOf(PluginError);
	return error as PluginError;
}

beforeEach(() => {
	sent = [];
	logged = [];
	globalThis.__busSend = (json: string) => {
		sent.push(JSON.parse(json));
	};
	const log = (...args: unknown[]) => {
		logged.push(args.map(String).join(" "));
	};
	console.warn = log;
	console.error = log;
	client?.dispose();
	client = IpcClient.create();
	sent = [];
	rec = plugin(client, "rec");
});

afterAll(() => {
	client.dispose();
	console.warn = savedWarn;
	console.error = savedError;
	if (savedSend) Object.defineProperty(globalThis, "__busSend", savedSend);
	else Reflect.deleteProperty(globalThis, "__busSend");
});

describe("state", () => {
	test("absent is undefined and null is null, across a crash and a restart", () => {
		const seen: unknown[] = [];
		rec.watch("status", (value) => seen.push(value));
		expect(sent).toEqual([{ v: 1, type: "subscribe", channel: "ext.rec.status" }] as unknown as Sent[]);
		for (const step of ["absent", "ready_with_null", "value", "crashed", "restarted"] as const) {
			play(step);
		}
		expect(seen).toEqual([undefined, null, { text: "hello" }, undefined, { text: "again" }]);
		expect(sent).toHaveLength(1);
	});

	test("a store tells known absence from nothing received", () => {
		const store = rec.state<{ text: string }>("status");
		const early: unknown[] = [];
		store.on((value) => early.push(value));
		expect(early).toEqual([]);
		play("absent");
		const late: unknown[] = [];
		store.on((value) => late.push(value));
		expect([early, late]).toEqual([[undefined], [undefined]]);
		play("value");
		expect(store.get()).toEqual({ text: "hello" });
		store.dispose();
		play("crashed");
		expect(store.get()).toEqual({ text: "hello" });
		expect(sent.map((m) => m.type)).toEqual(["subscribe", "unsubscribe"]);
	});

	test("the service's status is separate and carries the crash reason", () => {
		const seen: (PluginServiceStatus | undefined)[] = [];
		rec.status((status) => seen.push(status));
		for (const step of ["service_starting", "ready_with_null", "crashed"] as const) play(step);
		expect(seen.map((s) => [s?.state, s?.reason])).toEqual([
			["starting", undefined],
			["running", undefined],
			["crashed", "exit"],
		]);
	});
});

describe("events", () => {
	test("a late listener gets the state but no event from before", () => {
		const events: unknown[] = [];
		const states: unknown[] = [];
		rec.on("saved", (payload) => events.push(payload));
		rec.watch("status", (value) => states.push(value));
		play("late_subscriber");
		expect(events).toEqual([]);
		expect(states).toEqual([{ text: "hello" }]);
		play("event");
		expect(events).toEqual([{ n: 1 }]);
		expect(states).toHaveLength(1);
	});

	test("an event and a state key with one name stay apart", () => {
		const events: unknown[] = [];
		rec.on("status", (payload) => events.push(payload));
		play("value");
		expect(events).toEqual([]);
		expect(sent[0]?.channel).toBe("ext-event.rec.status");
	});

	test("dropped events are announced before the ones that are left", () => {
		const order: unknown[] = [];
		client.subscribe("bus.dropped", ({ count }) => order.push(["dropped", count]));
		rec.on<{ n: number }>("saved", ({ n }) => order.push(n));
		play("dropped");
		expect(order).toEqual([["dropped", 2], 2, 3]);
	});
});

describe("commands", () => {
	test("a reply resolves the call", async () => {
		const reply = rec.call("start", { output: "DP-1" });
		expect(sent[0]).toMatchObject({ channel: "ext.rec.start", payload: { output: "DP-1" } });
		play("call_ok");
		expect(await reply).toEqual({ ok: 1 });
	});

	test("errors carry the plugin protocol's code, and the text only in detail", async () => {
		const cases: [Step, PluginErrorCode, string][] = [
			["call_failed", "conflict", "already: started"],
			["call_timeout", "timeout", "command deadline passed"],
			["call_not_running", "unavailable", "unknown command '<plugin channel>'"],
		];
		for (const [step, code, detail] of cases) {
			const call = rec.call("start");
			play(step);
			const error = await failure(call);
			expect([error.code, error.detail]).toEqual([code, detail]);
			expect(error.message).toBe(`[ipc] plugin call failed: ${code}`);
		}
	});

	test("timeoutMs replaces the 5 second default", async () => {
		const error = await failure(rec.call("start", null, { timeoutMs: 1 }));
		expect(error.code).toBe("timeout");
	});
});

describe("keys that are no channel", () => {
	test("the client builds exactly the channels the host would", async () => {
		for (const { kind, key, channel } of bridge.channels) {
			sent = [];
			const fresh = plugin(client, "rec");
			if (kind === "state") fresh.watch(key, () => {});
			if (kind === "event") fresh.on(key, () => {});
			if (kind === "command") fresh.call(key).catch(() => {});
			if (channel.startsWith("ext-key.")) {
				expect(sent[0]).toMatchObject({
					channel: "plugins.resolve",
					payload: { plugin: "rec", kind, key },
				});
			} else {
				expect(sent[0]?.channel).toBe(channel);
			}
			fresh.dispose();
		}
	});

	test("a watch asks for the channel, then subscribes, and asks once", async () => {
		const seen: unknown[] = [];
		rec.watch("Timer.State", (value) => seen.push(value));
		play("resolve_ok");
		await settle();
		const channel = bridge.steps.resolve_ok[0]!.payload.channel;
		expect(sent[1]).toMatchObject({ type: "subscribe", channel });
		play("resolved_value");
		expect(seen).toEqual([60]);
		rec.watch("Timer.State", () => {});
		await settle();
		expect(sent.map((m) => m.type)).toEqual(["command", "subscribe", "subscribe"]);
	});

	test("a watch stopped before the answer never subscribes", async () => {
		rec.watch("Timer.State", () => {})();
		play("resolve_ok");
		await settle();
		expect(sent.map((m) => m.type)).toEqual(["command"]);
	});

	test("a refusal is logged without the key, and a call rejects as denied", async () => {
		rec.watch("Secret.Marker", () => {});
		play("resolve_denied");
		await settle();
		expect(logged).toEqual(["[ipc] plugin state subscription refused: denied"]);
		const call = rec.call("Secret.Marker");
		play("resolve_denied");
		expect((await failure(call)).code).toBe("denied");
	});
});

test("dispose stops everything this client started and nothing else", () => {
	const seen: unknown[] = [];
	const other = plugin(client, "rec");
	other.watch("status", (value) => seen.push(value));
	rec.watch("status", () => seen.push("disposed"));
	rec.on("saved", () => seen.push("disposed"));
	rec.status(() => seen.push("disposed"));
	sent = [];
	rec.dispose();
	expect(sent.map((m) => `${m.type} ${m.channel}`)).toEqual([
		"unsubscribe ext-event.rec.saved",
		"unsubscribe bus.service.rec",
	]);
	play("value");
	play("event");
	expect(seen).toEqual([{ text: "hello" }]);
});

test("an alias can't reach into another plugin", () => {
	for (const alias of ["a.b", "", "*", "Rec", "a/b"]) {
		expect(() => plugin(client, alias)).toThrow("invalid plugin alias");
	}
});

test("nothing the client logs quotes a payload", () => {
	const marker = "synthetic-marker-7f3a";
	busReceive(`{"payload":"${marker}"`);
	busReceive(JSON.stringify(marker));
	busReceive(JSON.stringify({ payload: marker }));
	busReceive(
		JSON.stringify({
			v: 1,
			type: "error",
			id: "not-ours",
			payload: { code: "internal", message: marker },
		}),
	);
	expect(logged).toHaveLength(4);
	expect(logged.join("\n")).not.toContain(marker);
});

test("in mock mode state stays unknown and calls are unavailable", async () => {
	Reflect.deleteProperty(globalThis, "__busSend");
	const mock = plugin(IpcClient.create(), "rec");
	const store = mock.state("status");
	mock.watch("Timer.State", () => {});
	await settle();
	expect(store.get()).toBeUndefined();
	expect((await failure(mock.call("start"))).code).toBe("unavailable");
	expect(logged).toEqual([]);
});
