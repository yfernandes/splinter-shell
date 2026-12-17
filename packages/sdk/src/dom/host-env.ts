/// <reference path="./host.d.ts" />

// Browser globals a shell bundle needs and QuickJS-ng doesn't have: timers,
// requestAnimationFrame, performance.now and window-level listeners.
//
// Import this module first in the shell entry point, because downstream modules
// may read these globals while they evaluate. JS owns the callbacks; Rust only
// learns when to call back: `__wake` sets the next timer deadline, `__frame`
// asks for a Wayland frame callback.

type Task = { fn: (...args: unknown[]) => void; args: unknown[]; due: number; every?: number };

const timers = new Map<number, Task>();
let frames = new Map<number, (time: number) => void>();
let nextId = 1;

function report(what: string, err: unknown): void {
	__log(`${what} threw: ${errorText(err)}`);
}

export function errorText(err: unknown): string {
	try {
		if (err instanceof Error) return `${err.message}\n${err.stack ?? ""}`;
		return String(err);
	} catch {
		// String() throws on values without a usable toString, such as Object.create(null).
		return Object.prototype.toString.call(err);
	}
}

function updateWake(): void {
	let due = Infinity;
	for (const task of timers.values()) due = Math.min(due, task.due);
	__wake(due === Infinity ? -1 : due);
}

function addTimer(fn: Task["fn"], delay: unknown, args: unknown[], repeat: boolean): number {
	const id = nextId++;
	const ms = Math.max(Number(delay) || 0, 0);
	// A zero-delay interval would never let runTimers finish a pass.
	const every = repeat ? Math.max(ms, 1) : undefined;
	timers.set(id, { fn, args, due: __now() + ms, every });
	updateWake();
	return id;
}

function clearTimer(id: number | undefined): void {
	if (id !== undefined && timers.delete(id)) updateWake();
}

/** Called by Rust once the deadline passed to `__wake` is reached. */
export function runTimers(): void {
	const now = __now();
	// Timers added by these callbacks wait for the next pass, as in a browser.
	const due = [...timers].filter(([, t]) => t.due <= now).sort((a, b) => a[1].due - b[1].due);
	for (const [id, task] of due) {
		// An earlier callback in this pass may have cleared it.
		if (!timers.has(id)) continue;
		if (task.every === undefined) timers.delete(id);
		else task.due = now + task.every;
		try {
			task.fn(...task.args);
		} catch (err) {
			report("timer", err);
		}
	}
	updateWake();
}

// The batch runFrame is working through, so cancelAnimationFrame can still reach it.
let running: typeof frames = new Map();

/** Called by Rust for each Wayland frame callback, with the frame's time in ms. */
export function runFrame(time: number): void {
	running = frames;
	frames = new Map();
	__frame(false);
	// A Map skips entries deleted during iteration.
	for (const fn of running.values()) {
		try {
			fn(time);
		} catch (err) {
			report("animation frame", err);
		}
	}
	running.clear();
}

const windowListeners = new Map<string, Set<(event: unknown) => void>>();

/** The last stop of event bubbling: listeners added on `window`. */
export function dispatchToWindow(type: string, event: unknown): boolean {
	const list = windowListeners.get(type);
	if (list === undefined || list.size === 0) return false;
	for (const fn of [...list]) {
		// As in the DOM, a listener removed by an earlier one does not run for this event.
		if (!list.has(fn)) continue;
		try {
			fn(event);
		} catch (err) {
			report(`window listener for ${type}`, err);
		}
	}
	return true;
}

// Date and performance share the host's clock, so JS timing, rAF timestamps and
// Blitz's CSS animations agree (and tests can drive all three).
const epoch = Date.now() - __now();
Date.now = () => Math.floor(epoch + __now());

Object.assign(globalThis, {
	performance: { now: () => __now(), timeOrigin: epoch },
	setTimeout: (fn: Task["fn"], ms?: number, ...args: unknown[]) => addTimer(fn, ms, args, false),
	setInterval: (fn: Task["fn"], ms?: number, ...args: unknown[]) => addTimer(fn, ms, args, true),
	clearTimeout: clearTimer,
	clearInterval: clearTimer,
	requestAnimationFrame(fn: (time: number) => void): number {
		const id = nextId++;
		frames.set(id, fn);
		__frame(true);
		return id;
	},
	cancelAnimationFrame(id: number): void {
		running.delete(id);
		if (frames.delete(id) && frames.size === 0) __frame(false);
	},
	window: {
		addEventListener(type: string, fn: (event: unknown) => void): void {
			let list = windowListeners.get(type);
			if (list === undefined) windowListeners.set(type, (list = new Set()));
			if (list.has(fn)) return;
			list.add(fn);
			__listen(type, 1);
		},
		removeEventListener(type: string, fn: (event: unknown) => void): void {
			if (windowListeners.get(type)?.delete(fn)) __listen(type, -1);
		},
	},
});
