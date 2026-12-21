/// <reference path="../../../../../packages/sdk/src/dom/host.d.ts" />

// A small renderer over the host functions. It makes the same kinds of calls as a UI library's
// custom renderer: detached fragments, anchors, one flush per microtask, and listeners kept in
// JS under node ids.

import { dispatchToWindow, errorText } from "../../../../../packages/sdk/src/dom/index.ts";

export type Listener = (event: any) => void;

/** id -> type -> listeners. Purged when Rust drops a node, because ids get reused. */
const listeners = new Map<NodeId, Map<string, Listener[]>>();

function forget(ids: NodeId[]): void {
	for (const id of ids) {
		for (const [type, list] of listeners.get(id) ?? []) __listen(type, -list.length);
		listeners.delete(id);
	}
}

/**
 * Nodes taken out of the tree in this batch. One may be put straight back, so they are only
 * dropped when the batch ends.
 */
const detached = new Set<NodeId>();

let flushQueued = false;
function changed(): void {
	if (flushQueued) return;
	flushQueued = true;
	queueMicrotask(() => {
		flushQueued = false;
		for (const id of detached) forget(__remove(id));
		detached.clear();
		__flush();
	});
}

export function el(tag: string, attrs: Record<string, string> = {}, ...children: (NodeId | string)[]): NodeId {
	const id = __el(tag);
	for (const [name, value] of Object.entries(attrs)) __attr(id, name, value);
	const nodes = children.map((child) => (typeof child === "string" ? __text(child) : child));
	if (nodes.length > 0) __insert(id, nodes, null);
	changed();
	return id;
}

export function insert(parent: NodeId, nodes: NodeId[], anchor: NodeId | null = null): void {
	for (const id of nodes) detached.delete(id);
	__insert(parent, nodes, anchor);
	changed();
}

/** Insert through a fragment, which is a real node on the Rust side until it is emptied. */
export function insertFragment(parent: NodeId, nodes: NodeId[], anchor: NodeId | null): void {
	const fragment = __frag();
	__insert(fragment, nodes, null);
	insert(parent, __children(fragment), anchor);
	forget(__remove(fragment));
}

export function remove(id: NodeId): void {
	__detach(id);
	detached.add(id);
	changed();
}

export function attr(id: NodeId, name: string, value: string): void {
	__attr(id, name, value);
	changed();
}

export function style(id: NodeId, name: string, value: string): void {
	__style(id, name, value);
	changed();
}

/** Replace the text of an element that holds one text node. */
export function setText(id: NodeId, text: string): void {
	__setText(__first(id)!, text);
	changed();
}

export function focus(id: NodeId): void {
	__focus(id);
	changed();
}

export function on(id: NodeId, type: string, listener: Listener): void {
	let byType = listeners.get(id);
	if (byType === undefined) listeners.set(id, (byType = new Map()));
	const list = byType.get(type) ?? [];
	byType.set(type, [...list, listener]);
	__listen(type, 1);
}

const PREVENTED = 1;

/** Called by Rust once per Blitz event, with the target-to-root chain. */
export function dispatch(chain: NodeId[], type: string, detail: Record<string, unknown>): number {
	let prevented = false;
	const event = {
		type,
		...detail,
		preventDefault() {
			prevented = true;
		},
	};
	for (const id of chain) {
		for (const listener of listeners.get(id)?.get(type) ?? []) {
			try {
				listener(event);
			} catch (err) {
				__log(`listener for ${type} threw: ${errorText(err)}`);
			}
		}
	}
	dispatchToWindow(type, event);
	return prevented ? PREVENTED : 0;
}
