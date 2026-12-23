import { mountRoot } from "@splinter-shell/svelte";
import Bar from "./Bar.svelte";

export { busReceive, dispatch, runFrame, runTimers } from "@splinter-shell/svelte";

export function start(ctx: { root: number; surface: string; output: string | null }): void {
	mountRoot(Bar, ctx.root, { output: ctx.output });
}
