// Host functions the Rust side (src/js.rs) installs on globalThis before the bundle runs.
// Nodes are blitz-dom NodeIds. A missing node or value comes back as `undefined`.

type NodeId = number;
type HostNodeType = "element" | "text" | "comment" | "fragment";

declare function __el(name: string): NodeId;
declare function __text(data: string): NodeId;
declare function __comment(data: string): NodeId;
/** A detached container element standing in for a DocumentFragment. */
declare function __frag(): NodeId;
declare function __type(id: NodeId): HostNodeType;
declare function __setText(id: NodeId, data: string): void;
declare function __getText(id: NodeId): string | undefined;
declare function __attr(id: NodeId, name: string, value: string): void;
declare function __rmAttr(id: NodeId, name: string): void;
declare function __getAttr(id: NodeId, name: string): string | undefined;
/** Move `nodes` under `parent`, before `anchor` (or at the end when it is null). */
declare function __insert(parent: NodeId, nodes: NodeId[], anchor: NodeId | null): void;
/** Children of a node, in order. */
declare function __children(id: NodeId): NodeId[];
/** Take a node out of its parent, keeping it and its subtree alive. */
declare function __detach(id: NodeId): void;
/** Remove and drop a node and its subtree. Returns every dropped id (slab ids get reused). */
declare function __remove(id: NodeId): NodeId[];
declare function __parent(id: NodeId): NodeId | undefined;
declare function __first(id: NodeId): NodeId | undefined;
declare function __last(id: NodeId): NodeId | undefined;
declare function __next(id: NodeId): NodeId | undefined;
declare function __style(id: NodeId, name: string, value: string): void;
declare function __rmStyle(id: NodeId, name: string): void;
/** [x, y, width, height] of the border box with CSS transforms applied, on fresh layout. */
declare function __rect(id: NodeId): [number, number, number, number];
/** Current text of a text input (what the user typed), or `undefined` for other nodes. */
declare function __value(id: NodeId): string | undefined;
/** Move keyboard focus to a node. */
declare function __focus(id: NodeId): void;
/** Ask the host to close this page's surface. */
declare function __close(): void;
/** Milliseconds since the process started: the clock frames and events use. */
declare function __now(): number;
/** When to call `runTimers` next, in `__now` time. Negative for never. */
declare function __wake(deadline: number): void;
/** Whether `requestAnimationFrame` callbacks are waiting for a frame. */
declare function __frame(wanted: boolean): void;
/** End of a batch of mutations: the host marks the document dirty and requests a frame. */
declare function __flush(): void;
/** Count of listeners per event type, so Rust only calls into JS for types someone handles. */
declare function __listen(type: string, delta: number): void;
declare function __log(msg: string): void;
/** The in-process bus transport, one JSON envelope per call. */
declare function __busSend(envelopeJson: string): void;
