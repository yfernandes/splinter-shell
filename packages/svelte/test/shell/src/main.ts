import { mountRoot } from "@splinter-shell/svelte";
import App from "./App.svelte";

export { busReceive, dispatch, runFrame, runTimers } from "@splinter-shell/svelte";

export function start(ctx: { root: number; surface: string; output: string | null }): void {
	mountRoot(App, ctx.root, { surface: ctx.surface });
}
