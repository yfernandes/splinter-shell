// Vite preset for a Splinter shell. A shell's `vite.config.ts` is
//
//   import { splinter } from "@splinter-shell/svelte/vite";
//   export default { plugins: [splinter({ entry: "src/main.ts" })] };
//
// It builds one ES module for the QuickJS host, `dist/app.js`, with the shell's scoped CSS in
// `dist/app.css` (the host injects it as a <style> element at startup). The entry must export
// `start`, `dispatch`, `runTimers`, `runFrame` and `busReceive`; the build fails otherwise.
import { fileURLToPath } from "node:url";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defaultClientConditions, type Plugin } from "vite";

/** The exports the host requires of every bundle (docs/sdk.md, "Shell entry contract"). */
export const REQUIRED_EXPORTS = ["start", "dispatch", "runTimers", "runFrame", "busReceive"] as const;

export interface SplinterOptions {
	/** The shell's entry module, relative to the Vite root. */
	entry: string;
	/** Output folder, relative to the Vite root. Default `dist`. */
	outDir?: string;
	/** File name without extension for the JS and CSS output. Default `app`. */
	fileName?: string;
	/** Enable Svelte's runes mode for every component. Default true. */
	runes?: boolean;
}

// This file runs as TypeScript inside the Splinter workspace and as built JavaScript once installed.
// In the workspace the packages' exports point at src/ under the `splinter-source` condition, so
// the build follows them without anyone running `bun run build` first.
const fromSource = import.meta.url.endsWith(".ts");

// Components import the renderer by this path, so it must not be relative.
const renderer = fileURLToPath(new URL(fromSource ? "./renderer.ts" : "./renderer.js", import.meta.url));

export function splinter({ entry, outDir = "dist", fileName = "app", runes = true }: SplinterOptions): Plugin[] {
	const build: Plugin = {
		name: "splinter:build",
		config: (user) => ({
			resolve: {
				// A second copy of Svelte would have its own state and break reactivity.
				dedupe: ["svelte"],
				// Setting any conditions replaces Vite's defaults, so they are listed again.
				conditions: fromSource ? [...defaultClientConditions, "splinter-source"] : undefined,
			},
			build: {
				// `vite build --outDir` wins over the option.
				outDir: user.build?.outDir ?? outDir,
				emptyOutDir: true,
				// QuickJS-ng covers ES2023; keep the output readable for debugging.
				target: "es2022",
				minify: false,
				cssCodeSplit: false,
				lib: {
					entry,
					formats: ["es"],
					fileName: () => `${fileName}.js`,
					cssFileName: fileName,
				},
				rolldownOptions: {
					// The host evaluates a single module, so it can't load further chunks.
					output: { codeSplitting: false },
				},
			},
		}),
		// Library mode keeps the entry's exports as they are, so this is where a shell that
		// forgot a hook is caught, not at runtime in the daemon.
		generateBundle(_options, bundle) {
			for (const chunk of Object.values(bundle)) {
				if (chunk.type !== "chunk" || !chunk.isEntry) continue;
				const missing = REQUIRED_EXPORTS.filter((name) => !chunk.exports.includes(name));
				if (missing.length > 0) {
					this.error(`the entry must export ${missing.map((name) => `\`${name}\``).join(", ")}`);
				}
			}
		},
	};
	return [
		build,
		...svelte({
			compilerOptions: {
				css: "external",
				runes,
				experimental: { customRenderer: renderer },
			},
			emitCss: true,
		}),
	];
}
