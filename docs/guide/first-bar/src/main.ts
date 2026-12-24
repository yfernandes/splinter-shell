// The entry Splinter runs once for every surface in shell.toml.
import { mountRoot } from "@splinter-shell/svelte";
import Bar from "./Bar.svelte";

// The host calls these to deliver events, timers and frames. A bundle without them fails to build.
export { busReceive, dispatch, runFrame, runTimers } from "@splinter-shell/svelte";

// `output` is the connector of the monitor this surface is on, such as "DP-1".
export function start(ctx: { root: number; surface: string; output: string | null }): void {
	mountRoot(Bar, ctx.root, { output: ctx.output });
}
