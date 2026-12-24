// The preset by relative path: inside the workspace its package export only has built output,
// and the config loader can't be told to prefer sources.
import { splinter } from "../../src/vite";

export default { plugins: [splinter({ entry: "src/main.ts" })] };
