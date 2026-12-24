// The build for a browser tab (`bun run dev`): the same components, compiled as ordinary Svelte.
// Splinter's own build is vite.shell.config.ts.
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
	plugins: [svelte({ compilerOptions: { runes: true } })],
	build: { outDir: "dist-web" },
});
