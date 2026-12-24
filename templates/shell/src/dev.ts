// The entry of `bun run dev`: the Bar in a browser tab, one per monitor of the SDK's fixtures. The
// SDK has no Splinter to talk to there, so it serves fixture data and ignores commands.
import { mount } from "svelte";
import Bar from "./Bar.svelte";

for (const output of ["DP-1", "HDMI-A-1"]) {
	const target = document.createElement("div");
	// Same height as the surface in shell.toml.
	target.style.cssText = "height: 32px; margin-bottom: 8px";
	document.getElementById("app")?.append(target);
	mount(Bar, { target, props: { output } });
}
