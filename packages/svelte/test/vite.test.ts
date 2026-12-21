import { expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import { build, type Rollup } from "vite";
import { splinter } from "../src/vite.ts";

const shell = fileURLToPath(new URL("./shell/", import.meta.url));

async function bundle(root: string, entry: string): Promise<Rollup.RollupOutput> {
	const result = await build({
		root,
		configFile: false,
		logLevel: "silent",
		plugins: [splinter({ entry })],
		build: { write: false },
	});
	return (Array.isArray(result) ? result[0] : result) as Rollup.RollupOutput;
}

test("the preset builds a shell into one ES module with the host hooks", async () => {
	const { output } = await bundle(shell, "src/main.ts");
	const chunks = output.filter((file) => file.type === "chunk");
	expect(chunks.map((chunk) => chunk.fileName)).toEqual(["app.js"]);
	expect([...chunks[0].exports].sort()).toEqual(["busReceive", "dispatch", "runFrame", "runTimers", "start"]);

	const code = chunks[0].code;
	// An ES module the host can evaluate by itself: no imports, no IIFE wrapper.
	expect(code).not.toMatch(/^\s*import\s/m);
	expect(code).toMatch(/^export \{[^}]*\bstart\b[^}]*\};?$/m);
	expect(code).not.toContain("(function");

	// The component's scoped CSS is emitted next to it.
	const css = output.find((file) => file.type === "asset" && file.fileName === "app.css");
	expect(css?.type === "asset" && String(css.source)).toContain("display: flex");
});

test("components are compiled against the custom renderer", async () => {
	const { output } = await bundle(shell, "src/main.ts");
	const code = output.find((file) => file.type === "chunk")!.code;
	expect(code).toContain("createRenderer");
	expect(code).toContain("pop_renderer");
});

test("the build fails when the entry lacks a host hook", async () => {
	const root = fileURLToPath(new URL("./missing/", import.meta.url));
	const error = await bundle(root, "main.ts").then(
		() => "",
		(err: Error) => err.message,
	);
	expect(error).toContain("`dispatch`, `runTimers`, `runFrame`, `busReceive`");
});
