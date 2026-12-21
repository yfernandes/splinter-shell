// The Svelte side of a shell bundle. A shell's entry re-exports the host hooks and mounts its
// root component in `start`:
//
//   export { busReceive, dispatch, runFrame, runTimers } from "@splinter-shell/svelte";
//   export function start(ctx: { root: number; surface: string }) {
//   	mountRoot(ctx.surface === "bar" ? Bar : Osd, ctx.root);
//   }
//
// The SDK's DOM module comes first: it installs the timer and animation-frame globals, which
// the modules after it may read while they evaluate.
import { runFrame, runTimers } from "@splinter-shell/sdk/dom";
import { busReceive } from "@splinter-shell/sdk";
import { mount } from "svelte";
import renderer, { dispatch, node } from "./renderer.ts";

export { busReceive, dispatch, node, renderer, runFrame, runTimers };
export { HostEvent, HostNode, HostStyle } from "./renderer.ts";
export type { HostRect } from "./renderer.ts";

type Component = Parameters<typeof mount>[0];

/** Mount a component on the host node `root` (the `root` that `start` receives) with the renderer. */
export function mountRoot(component: unknown, root: number, props: Record<string, unknown> = {}): unknown {
	// `renderer` is an accepted mount option once the custom-renderer flag is on, but the
	// public types don't list it.
	const options = { target: node(root), renderer, props };
	return mount(component as Component, options as unknown as Parameters<typeof mount>[1]);
}
