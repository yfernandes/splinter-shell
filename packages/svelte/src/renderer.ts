// Svelte custom renderer backed by blitz-dom. Rust owns the tree; JS holds nodes as
// integer ids wrapped in handle objects (Svelte compares nodes by identity, so each id
// maps to exactly one handle). The host functions it calls are declared in the SDK's
// `dom/host.d.ts`; see docs/sdk.md, "DOM host API".
import { dispatchToWindow, errorText } from "@splinter-shell/sdk/dom";
import { createRenderer } from "svelte/renderer";

// The same names as in `dom/host.d.ts`, whose globals only exist for code that reads the SDK's
// sources. Declared here so the built declarations of this package stand alone.
type NodeId = number;
type HostNodeType = "element" | "text" | "comment" | "fragment";

type Listener = (event: HostEvent) => unknown;

/** The part of DOMRect that components read. */
export interface HostRect {
	x: number;
	y: number;
	left: number;
	top: number;
	right: number;
	bottom: number;
	width: number;
	height: number;
}

/** `element.style`: writes single properties through blitz's `set_style_property`. */
export class HostStyle {
	constructor(private readonly node: HostNode) {}

	set(name: string, value: string | number): void {
		__style(this.node.id, name, String(value));
		changed();
	}
	setProperty(name: string, value: string | number): void {
		this.set(name, value);
	}
	removeProperty(name: string): void {
		__rmStyle(this.node.id, name);
		changed();
	}
}

/** A node handle, with the few DOM element APIs shell components call. */
export class HostNode {
	constructor(
		/** For a fragment, `UNALLOCATED` while it holds no children (see `fragmentId`). */
		public id: NodeId,
		readonly type: HostNodeType,
	) {}

	get style(): HostStyle {
		return new HostStyle(this);
	}

	/** Border box in surface coordinates, CSS transforms included. Flushes layout. */
	rect(): HostRect {
		const [x, y, width, height] = __rect(this.id);
		return { x, y, width, height, left: x, top: y, right: x + width, bottom: y + height };
	}
	getBoundingClientRect(): HostRect {
		return this.rect();
	}

	/** An input's live text. The `value` attribute only holds what was last written to it. */
	get value(): string {
		return __value(this.id) ?? "";
	}
	set value(text: string) {
		__attr(this.id, "value", text);
		changed();
	}

	focus(): void {
		__focus(this.id);
		changed();
	}
}

/**
 * Fragments are backed by a detached Rust node, but only while they hold children.
 * Svelte drops its fragment objects once they're emptied, and nothing tells the
 * renderer, so an always-allocated node would leak once per `{#if}` open or template
 * instance. Instead the node is dropped whenever a fragment becomes empty, and allocated
 * again if the same fragment object gets children later.
 */
const UNALLOCATED = -1;

function fragmentId(frag: HostNode): NodeId {
	if (frag.id === UNALLOCATED) {
		frag.id = __frag();
		handles.set(frag.id, frag);
	}
	return frag.id;
}

/** Drop a fragment's Rust node if it has no children left. */
function releaseIfEmpty(frag: HostNode): void {
	if (frag.id === UNALLOCATED || __first(frag.id) != null) return;
	forget(__remove(frag.id));
	frag.id = UNALLOCATED;
}

/** The fragment handle `id` belongs to, if it's a fragment's Rust node. */
function fragmentParent(id: NodeId): HostNode | undefined {
	const parent = __parent(id);
	if (parent == null) return undefined;
	const handle = handles.get(parent);
	return handle?.type === "fragment" ? handle : undefined;
}

/** id -> handle. Purged when Rust drops a node, because blitz reuses slab ids. */
const handles = new Map<NodeId, HostNode>();
/** id -> type -> listeners, kept in registration order. */
const listeners = new Map<NodeId, Map<string, Listener[]>>();
/** id -> name -> value for function-valued props, which never go to Rust. */
const fnProps = new Map<NodeId, Map<string, unknown>>();

function wrap(id: NodeId, type?: HostNodeType): HostNode {
	let node = handles.get(id);
	if (node === undefined) {
		node = new HostNode(id, type ?? __type(id));
		handles.set(id, node);
	}
	return node;
}

/** Handle for a node the host created (such as the mount target). */
export function node(id: NodeId): HostNode {
	return wrap(id);
}

// Host functions return `undefined` for a missing node or value.
function maybe(id: NodeId | null | undefined): HostNode | null {
	return id == null ? null : wrap(id);
}

/**
 * Nodes taken out of the tree in this batch. Svelte may put one straight back (emptying an
 * `{#each}` removes its anchor and re-appends it), so they are dropped when the batch ends.
 */
const detached = new Set<NodeId>();

function dropDetached(): void {
	for (const id of detached) forget(__remove(id));
	detached.clear();
}

// One flush per microtask, however many mutations the batch made.
let flushQueued = false;
function changed(): void {
	if (flushQueued) return;
	flushQueued = true;
	queueMicrotask(() => {
		flushQueued = false;
		dropDetached();
		__flush();
	});
}

function forget(ids: NodeId[]): void {
	for (const id of ids) {
		handles.delete(id);
		const byType = listeners.get(id);
		if (byType !== undefined) {
			for (const [type, list] of byType) __listen(type, -list.length);
		}
		listeners.delete(id);
		fnProps.delete(id);
	}
}

const renderer = createRenderer<{
	fragment: HostNode;
	element: HostNode;
	text: HostNode;
	comment: HostNode;
}>({
	createFragment: () => new HostNode(UNALLOCATED, "fragment"),
	createElement: (name) => wrap(__el(name), "element"),
	createText: (data) => wrap(__text(data), "text"),
	createComment: (data) => wrap(__comment(data), "comment"),

	getNodeType: (node) => node.type,
	getText: (node) => __getText(node.id) ?? null,

	getAttribute(el, name) {
		const fn = fnProps.get(el.id)?.get(name);
		if (fn !== undefined) return fn as string;
		return __getAttr(el.id, name) ?? null;
	},
	setAttribute(el, key, value) {
		if (typeof value === "function") {
			let props = fnProps.get(el.id);
			if (props === undefined) fnProps.set(el.id, (props = new Map()));
			props.set(key, value);
			return;
		}
		fnProps.get(el.id)?.delete(key);
		if (value === null || value === undefined || value === false) {
			__rmAttr(el.id, key);
		} else {
			__attr(el.id, key, value === true ? "" : String(value));
		}
		changed();
	},
	removeAttribute(el, name) {
		fnProps.get(el.id)?.delete(name);
		__rmAttr(el.id, name);
		changed();
	},
	hasAttribute: (el, name) =>
		fnProps.get(el.id)?.has(name) === true || __getAttr(el.id, name) != null,

	setText(node, text) {
		__setText(node.id, text);
		changed();
	},

	getFirstChild: (node) => (node.id === UNALLOCATED ? null : maybe(__first(node.id))),
	getLastChild: (node) => (node.id === UNALLOCATED ? null : maybe(__last(node.id))),
	getNextSibling: (node) => maybe(__next(node.id)),
	getParent: (node) => maybe(__parent(node.id)),

	insert(parent, node, anchor) {
		const parentId = parent.type === "fragment" ? fragmentId(parent) : parent.id;
		const anchorId = anchor === null ? null : anchor.id;
		detached.delete(node.id);
		if (node.type === "fragment") {
			// Inserting a fragment moves its children and leaves it empty.
			if (node.id === UNALLOCATED) return;
			const ids = __children(node.id);
			if (ids.length > 0) __insert(parentId, ids, anchorId);
			releaseIfEmpty(node);
		} else {
			// Moving a fragment's last child out empties it.
			const from = fragmentParent(node.id);
			__insert(parentId, [node.id], anchorId);
			if (from !== undefined && from !== parent) releaseIfEmpty(from);
		}
		changed();
	},
	remove(node) {
		const from = fragmentParent(node.id);
		__detach(node.id);
		detached.add(node.id);
		if (from !== undefined) releaseIfEmpty(from);
		changed();
	},

	addEventListener(target, type, handler) {
		let byType = listeners.get(target.id);
		if (byType === undefined) listeners.set(target.id, (byType = new Map()));
		let list = byType.get(type);
		if (list === undefined) byType.set(type, (list = []));
		if (list.includes(handler)) return;
		list.push(handler);
		__listen(type, 1);
	},
	removeEventListener(target, type, handler) {
		const list = listeners.get(target.id)?.get(type);
		if (list === undefined) return;
		const i = list.indexOf(handler);
		if (i === -1) return;
		list.splice(i, 1);
		__listen(type, -1);
	},
});

export default renderer;

/** The event object handlers receive: a small subset of DOM `Event`. */
export class HostEvent {
	defaultPrevented = false;
	propagationStopped = false;
	currentTarget: HostNode | null = null;

	constructor(
		readonly type: string,
		readonly target: HostNode,
		detail: Record<string, unknown>,
	) {
		Object.assign(this, detail);
	}

	preventDefault(): void {
		this.defaultPrevented = true;
	}
	stopPropagation(): void {
		this.propagationStopped = true;
	}
	stopImmediatePropagation(): void {
		this.propagationStopped = true;
	}
}

/** Bit set in `dispatch`'s result when a handler called `preventDefault()`. */
const PREVENTED = 1;
/** Bit set when at least one listener ran. */
const HANDLED = 2;

/**
 * Called by Rust once per Blitz event, with the target-to-root chain Blitz hit-tested.
 * `keydown` arrives before Blitz acts on the key, so PREVENTED cancels it; every other
 * event arrives afterwards.
 * Bubbles through the chain (no capture phase) and returns PREVENTED | HANDLED bits.
 */
export function dispatch(chain: NodeId[], type: string, detail: Record<string, unknown>): number {
	if (chain.length === 0) return 0;
	const event = new HostEvent(type, wrap(chain[0]), detail);
	let flags = 0;
	for (const id of chain) {
		const list = listeners.get(id)?.get(type);
		if (list === undefined || list.length === 0) continue;
		event.currentTarget = wrap(id);
		// Copy: a handler may add or remove listeners while we iterate.
		for (const fn of [...list]) {
			flags |= HANDLED;
			try {
				fn.call(event.currentTarget, event);
			} catch (err) {
				__log(`listener for ${type} on node ${id} threw: ${errorText(err)}`);
			}
		}
		if (event.propagationStopped) break;
	}
	if (!event.propagationStopped) {
		event.currentTarget = null;
		if (dispatchToWindow(type, event)) flags |= HANDLED;
	}
	if (event.defaultPrevented) flags |= PREVENTED;
	return flags;
}
