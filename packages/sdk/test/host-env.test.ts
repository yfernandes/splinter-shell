import { afterAll, beforeEach, describe, expect, test } from "bun:test";

type HostGlobals = {
	setTimeout: (fn: (...args: unknown[]) => void, ms?: number, ...args: unknown[]) => number;
	setInterval: (fn: (...args: unknown[]) => void, ms?: number, ...args: unknown[]) => number;
	clearTimeout: (id: number | undefined) => void;
	clearInterval: (id: number | undefined) => void;
	requestAnimationFrame: (fn: (time: number) => void) => number;
	cancelAnimationFrame: (id: number) => void;
	window: {
		addEventListener: (type: string, fn: (event: unknown) => void) => void;
		removeEventListener: (type: string, fn: (event: unknown) => void) => void;
	};
};

const savedDateNow = Date.now;
const trackedKeys = [
	"performance",
	"setTimeout",
	"setInterval",
	"clearTimeout",
	"clearInterval",
	"requestAnimationFrame",
	"cancelAnimationFrame",
	"window",
	"__now",
	"__wake",
	"__frame",
	"__listen",
	"__log",
] as const;

const savedDescriptors = new Map<string, PropertyDescriptor | undefined>();
for (const key of trackedKeys) {
	savedDescriptors.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
}

let now = 0;
const wakes: number[] = [];
const frameRequests: boolean[] = [];
const listens: Array<[string, number]> = [];
const logs: string[] = [];

Object.assign(globalThis, {
	__now: (): number => now,
	__wake: (deadline: number): void => {
		wakes.push(deadline);
	},
	__frame: (wanted: boolean): void => {
		frameRequests.push(wanted);
	},
	__listen: (type: string, delta: number): void => {
		listens.push([type, delta]);
	},
	__log: (msg: string): void => {
		logs.push(msg);
	},
});

const { runTimers, runFrame, dispatchToWindow, errorText } = await import(
	"../src/dom/host-env.ts"
);
const host = globalThis as unknown as HostGlobals;

afterAll(() => {
	Date.now = savedDateNow;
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
	wakes.length = 0;
	frameRequests.length = 0;
	listens.length = 0;
	logs.length = 0;
});

describe("host-env timers", () => {
	test("run in deadline order with arguments and skip timers that are not due", () => {
		now = 100;
		const calls: Array<[string, ...unknown[]]> = [];

		host.setTimeout((...args) => calls.push(["a", ...args]), 50, "x", 1);
		host.setTimeout((...args) => calls.push(["b", ...args]), 10, "y", 2);
		host.setTimeout((...args) => calls.push(["c", ...args]), 100, "z");

		now = 150;
		runTimers();
		expect(calls).toEqual([
			["b", "y", 2],
			["a", "x", 1],
		]);

		now = 200;
		runTimers();
		expect(calls).toEqual([
			["b", "y", 2],
			["a", "x", 1],
			["c", "z"],
		]);
	});

	test("__wake receives the earliest deadline and -1 when no timers remain", () => {
		now = 1000;
		const id1 = host.setTimeout(() => {}, 50);
		host.setTimeout(() => {}, 20);
		host.setTimeout(() => {}, 40);

		expect(wakes).toEqual([1050, 1020, 1020]);

		wakes.length = 0;
		now = 1020;
		runTimers();
		expect(wakes).toEqual([1040]);

		wakes.length = 0;
		now = 1040;
		runTimers();
		expect(wakes).toEqual([1050]);

		wakes.length = 0;
		host.clearTimeout(id1);
		expect(wakes).toEqual([-1]);
	});

	test("clearing a later timer inside an earlier callback stops it", () => {
		now = 2000;
		const ran: string[] = [];
		let secondId = 0;

		host.setTimeout(() => {
			ran.push("first");
			host.clearTimeout(secondId);
		}, 10);
		secondId = host.setTimeout(() => {
			ran.push("second");
		}, 20);

		wakes.length = 0;
		now = 2020;
		runTimers();

		expect(ran).toEqual(["first"]);
		expect(wakes).toEqual([-1, -1]);
	});

	test("a timer added inside a callback waits for the next runTimers", () => {
		now = 3000;
		const ran: string[] = [];

		host.setTimeout(() => {
			ran.push("outer");
			host.setTimeout(() => {
				ran.push("inner");
			}, 0);
		}, 10);

		wakes.length = 0;
		now = 3010;
		runTimers();

		expect(ran).toEqual(["outer"]);
		expect(wakes).toEqual([3010, 3010]);

		wakes.length = 0;
		runTimers();
		expect(ran).toEqual(["outer", "inner"]);
		expect(wakes).toEqual([-1]);
	});

	test("intervals repeat, reschedule from current time, stop when cleared, and clamp 0 ms to 1 ms", () => {
		now = 4000;
		const ticks: Array<[number, unknown]> = [];
		let selfId = 0;

		selfId = host.setInterval((label) => {
			ticks.push([now, label]);
			if (ticks.length === 2) {
				host.clearInterval(selfId);
			}
		}, 10, "tick");

		expect(wakes).toEqual([4010]);

		wakes.length = 0;
		now = 4015;
		runTimers();
		expect(ticks).toEqual([[4015, "tick"]]);
		expect(wakes).toEqual([4025]);

		wakes.length = 0;
		now = 4024;
		runTimers();
		expect(ticks).toEqual([[4015, "tick"]]);
		expect(wakes).toEqual([4025]);

		wakes.length = 0;
		now = 4025;
		runTimers();
		expect(ticks).toEqual([
			[4015, "tick"],
			[4025, "tick"],
		]);
		expect(wakes).toEqual([-1, -1]);

		// 0 ms interval is raised to 1 ms so runTimers can finish
		wakes.length = 0;
		now = 5000;
		const zeroTicks: number[] = [];
		const zeroId = host.setInterval(() => {
			zeroTicks.push(now);
		}, 0);

		expect(wakes).toEqual([5000]);

		wakes.length = 0;
		runTimers();
		expect(zeroTicks).toEqual([5000]);
		expect(wakes).toEqual([5001]);

		wakes.length = 0;
		runTimers();
		expect(zeroTicks).toEqual([5000]);
		expect(wakes).toEqual([5001]);

		wakes.length = 0;
		now = 5001;
		runTimers();
		expect(zeroTicks).toEqual([5000, 5001]);
		expect(wakes).toEqual([5002]);

		host.clearInterval(zeroId);
		expect(wakes).toEqual([5002, -1]);
	});

	test("a throwing callback is logged through __log and others still run", () => {
		now = 6000;
		const ran: string[] = [];

		host.setTimeout(() => {
			throw new Error("boom");
		}, 10);
		host.setTimeout(() => {
			ran.push("after");
		}, 20);

		now = 6020;
		runTimers();

		expect(ran).toEqual(["after"]);
		expect(logs.length).toBe(1);
		expect(logs[0]?.startsWith("timer threw: boom")).toBe(true);
		expect(errorText("plain")).toBe("plain");
	});

	test("a thrown value that cannot be turned into a string does not stop the pass", () => {
		now = 7000;
		logs.length = 0;
		const ran: string[] = [];

		host.setTimeout(() => {
			throw Object.create(null);
		}, 10);
		host.setTimeout(() => {
			ran.push("after");
		}, 20);

		now = 7020;
		runTimers();

		expect(ran).toEqual(["after"]);
		expect(logs).toEqual(["timer threw: [object Object]"]);
	});
});

describe("host-env animation frames", () => {
	test("runFrame passes time, runs each callback once, and defers nested requests", () => {
		const times: Array<[string, number]> = [];

		host.requestAnimationFrame((t1) => {
			times.push(["first", t1]);
			host.requestAnimationFrame((t2) => {
				times.push(["second", t2]);
			});
		});

		expect(frameRequests).toEqual([true]);

		frameRequests.length = 0;
		runFrame(123.5);
		expect(times).toEqual([["first", 123.5]]);
		expect(frameRequests).toEqual([false, true]);

		frameRequests.length = 0;
		runFrame(140);
		expect(times).toEqual([
			["first", 123.5],
			["second", 140],
		]);
		expect(frameRequests).toEqual([false]);

		runFrame(156);
		expect(times).toEqual([
			["first", 123.5],
			["second", 140],
		]);
	});

	test("cancelled frames do not run and cancelling the last one calls __frame(false)", () => {
		const ran: string[] = [];

		const f1 = host.requestAnimationFrame(() => ran.push("f1"));
		const f2 = host.requestAnimationFrame(() => ran.push("f2"));
		expect(frameRequests).toEqual([true, true]);

		frameRequests.length = 0;
		host.cancelAnimationFrame(f1);
		expect(frameRequests).toEqual([]);

		host.cancelAnimationFrame(f2);
		expect(frameRequests).toEqual([false]);

		runFrame(200);
		expect(ran).toEqual([]);

		frameRequests.length = 0;
		let f4 = 0;
		host.requestAnimationFrame(() => {
			ran.push("f3");
			host.cancelAnimationFrame(f4);
		});
		f4 = host.requestAnimationFrame(() => {
			ran.push("f4");
		});

		runFrame(216);
		expect(ran).toEqual(["f3"]);
	});
});

describe("host-env window listeners", () => {
	test("dispatchToWindow calls listeners, returns presence, and deduplicates __listen", () => {
		const received: Array<[string, unknown]> = [];
		const fn1 = (event: unknown): void => {
			received.push(["fn1", event]);
		};
		const fn2 = (event: unknown): void => {
			received.push(["fn2", event]);
		};

		expect(dispatchToWindow("keydown", { key: "a" })).toBe(false);

		host.window.addEventListener("keydown", fn1);
		host.window.addEventListener("keydown", fn1);
		host.window.addEventListener("keydown", fn2);
		expect(listens).toEqual([
			["keydown", 1],
			["keydown", 1],
		]);

		const payload = { key: "Enter" };
		expect(dispatchToWindow("keydown", payload)).toBe(true);
		expect(received).toEqual([
			["fn1", payload],
			["fn2", payload],
		]);

		listens.length = 0;
		host.window.removeEventListener("keydown", fn1);
		host.window.removeEventListener("keydown", fn1);
		host.window.removeEventListener("keydown", fn2);
		expect(listens).toEqual([
			["keydown", -1],
			["keydown", -1],
		]);

		expect(dispatchToWindow("keydown", payload)).toBe(false);
	});

	test("a window listener removed during dispatch does not run for that event", () => {
		const ran: string[] = [];
		const second = (): void => {
			ran.push("second");
		};
		const first = (): void => {
			ran.push("first");
			host.window.removeEventListener("keyup", second);
		};
		host.window.addEventListener("keyup", first);
		host.window.addEventListener("keyup", second);

		dispatchToWindow("keyup", {});
		expect(ran).toEqual(["first"]);
		host.window.removeEventListener("keyup", first);
	});
});
