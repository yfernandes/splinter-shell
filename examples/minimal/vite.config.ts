// A published shell imports the preset from "@splinter-shell/svelte/vite". Inside the workspace
// that export only has built output (the config loader can't be told to prefer sources), so this
// config takes the preset by relative path.
import { splinter } from "../../packages/svelte/src/vite";

export default { plugins: [splinter({ entry: "src/main.ts" })] };
