// The build Splinter runs: one ES module, dist/app.js, and the components' CSS, dist/app.css.
// `shell.toml` points at both. The preset compiles Svelte with Splinter's own renderer.
import { splinter } from "@splinter-shell/svelte/vite";

export default { plugins: [splinter({ entry: "src/main.ts" })] };
