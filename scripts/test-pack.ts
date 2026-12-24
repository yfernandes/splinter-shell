// `bun run test:pack`: proves the packages work as published, without touching the workspace.
//
// Builds both packages, packs them into a temporary directory, checks what the tarballs hold, then
// installs them with npm into projects outside the workspace: one SDK-only (no Svelte may come
// along), and one built from the README examples plus examples/minimal's component. That project
// must typecheck and build to the same bundle as the workspace build of examples/minimal. Last, the
// template in templates/shell and the guide's finished bar in docs/guide/first-bar are copied out
// like an author would and built against the tarballs, and the guide's snippets are checked against
// that code.
// Needs registry access for svelte, vite and typescript. Nothing is published.
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { checkGuide } from "./check-guide.ts";

const root = fileURLToPath(new URL("../", import.meta.url));
const tmp = mkdtempSync("/var/tmp/splinter-pack-");
const failures: string[] = [];

function run(cmd: string[], cwd: string, env: Record<string, string> = {}): string {
	const result = Bun.spawnSync(cmd, { cwd, env: { ...process.env, ...env }, stdout: "pipe", stderr: "pipe" });
	if (result.exitCode !== 0) {
		throw new Error(`${cmd.join(" ")} (in ${cwd}) failed:\n${result.stdout}${result.stderr}`);
	}
	return result.stdout.toString();
}

function check(ok: boolean, what: string): void {
	console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
	if (!ok) failures.push(what);
}

/** The fenced `ts` blocks of a README, in order. */
function tsBlocks(path: string): string[] {
	const text = readFileSync(join(root, path), "utf8");
	return [...text.matchAll(/```ts\n([\s\S]*?)```/g)].map((match) => match[1]);
}

/** The installed version of a package, as the workspace resolved it (so the bundles compare). */
function installedVersion(name: string): string {
	const require = createRequire(join(root, "packages/svelte/package.json"));
	return JSON.parse(readFileSync(require.resolve(`${name}/package.json`), "utf8")).version;
}

try {
	run(["bun", "run", "build"], root);

	// 1. What the tarballs hold.
	const tarballs = join(tmp, "tarballs");
	mkdirSync(tarballs);
	const packed = JSON.parse(
		run(["npm", "pack", "--json", "--pack-destination", tarballs, "-w", "packages/sdk", "-w", "packages/svelte"], root),
	) as { name: string; filename: string; files: { path: string }[] }[];
	for (const pkg of packed) {
		const paths = pkg.files.map((file) => file.path);
		console.log(`\n${pkg.name}: ${paths.length} files\n  ${paths.join("\n  ")}`);
		const stray = paths.filter((path) => !/^(dist\/.+\.(js|d\.ts)|README\.md|package\.json|LICENSE)$/.test(path));
		check(stray.length === 0, `${pkg.name} ships only built JS, declarations, README and package.json (stray: ${stray.join(", ") || "none"})`);
		check(paths.some((path) => path === "README.md") && paths.some((path) => path.startsWith("dist/")), `${pkg.name} has README.md and dist/`);
		const manifest = JSON.parse(run(["tar", "-xzOf", join(tarballs, pkg.filename), "package/package.json"], tmp));
		const peers: Record<string, string> = manifest.peerDependencies ?? {};
		check(
			Object.values(peers).every((range) => !range.startsWith("workspace:")),
			`${pkg.name} peerDependencies hold real ranges (${JSON.stringify(peers)})`,
		);
	}
	const sdkTarball = join(tarballs, packed.find((pkg) => pkg.name === "@splinter-shell/sdk")!.filename);
	const svelteTarball = join(tarballs, packed.find((pkg) => pkg.name === "@splinter-shell/svelte")!.filename);

	// 2. SDK only: no Svelte, every export imports in plain Node, the README example typechecks.
	const sdkOnly = join(tmp, "sdk-only");
	mkdirSync(sdkOnly);
	writeFileSync(
		join(sdkOnly, "package.json"),
		JSON.stringify({ name: "sdk-only", private: true, type: "module", dependencies: { "@splinter-shell/sdk": `file:${sdkTarball}` }, devDependencies: { typescript: "^6.0.3" } }),
	);
	writeFileSync(join(sdkOnly, "readme.ts"), tsBlocks("packages/sdk/README.md")[0]);
	writeFileSync(
		join(sdkOnly, "tsconfig.json"),
		JSON.stringify({ compilerOptions: { target: "ES2022", module: "ESNext", moduleResolution: "bundler", lib: ["ES2022", "DOM"], types: [], strict: true, noEmit: true }, include: ["readme.ts"] }),
	);
	run(["npm", "install", "--no-audit", "--no-fund"], sdkOnly);
	check(!existsSync(join(sdkOnly, "node_modules/svelte")), "SDK-only install has no node_modules/svelte");
	check(!existsSync(join(sdkOnly, "node_modules/vite")), "SDK-only install has no node_modules/vite");
	// `./dom` installs timers on top of the host's functions, which Node doesn't have: stub them.
	const hostStub = `for (const name of ["__now", "__wake", "__frame", "__log", "__listen"]) globalThis[name] = () => 0;\n`;
	for (const specifier of ["@splinter-shell/sdk", "@splinter-shell/sdk/fixtures", "@splinter-shell/sdk/dom"]) {
		const exportsOf = run(["node", "--input-type=module", "-e", `${hostStub}const m = await import("${specifier}"); console.log(Object.keys(m).length)`], sdkOnly).trim();
		check(Number(exportsOf) > 0, `plain Node imports ${specifier} (${exportsOf} exports)`);
	}
	run(["npx", "tsc", "-p", "."], sdkOnly);
	check(true, "SDK README example typechecks against the installed declarations");

	// 3. The Svelte shell: README config and entry, minimal's component, pinned to workspace versions.
	const app = join(tmp, "app");
	mkdirSync(join(app, "src"), { recursive: true });
	const [viteConfig, , ] = tsBlocks("packages/svelte/README.md");
	const entry = tsBlocks("packages/svelte/README.md")[1];
	writeFileSync(join(app, "vite.config.ts"), viteConfig);
	writeFileSync(join(app, "src/main.ts"), entry);
	writeFileSync(join(app, "src/Bar.svelte"), readFileSync(join(root, "examples/minimal/src/Bar.svelte")));
	const pinned = {
		svelte: installedVersion("svelte"),
		vite: installedVersion("vite"),
		"@sveltejs/vite-plugin-svelte": installedVersion("@sveltejs/vite-plugin-svelte"),
	};
	writeFileSync(
		join(app, "package.json"),
		JSON.stringify({
			name: "app",
			private: true,
			type: "module",
			dependencies: { "@splinter-shell/sdk": `file:${sdkTarball}`, "@splinter-shell/svelte": `file:${svelteTarball}` },
			devDependencies: { ...pinned, typescript: "^6.0.3", "@types/node": "^26.6.12" },
			overrides: pinned,
		}),
	);
	// The same compiler options as the workspace's packages/svelte/tsconfig.json, minus its source condition.
	writeFileSync(
		join(app, "tsconfig.json"),
		JSON.stringify({ compilerOptions: { target: "ES2022", module: "ESNext", moduleResolution: "bundler", lib: ["ES2022", "DOM"], types: ["node"], strict: true, verbatimModuleSyntax: true, isolatedModules: true, noEmit: true }, include: ["src/**/*.ts", "vite.config.ts"] }),
	);
	run(["npm", "install", "--no-audit", "--no-fund"], app);
	run(["npx", "tsc", "-p", "."], app);
	check(true, "app (README config and entry) typechecks against the installed declarations");
	run(["npx", "vite", "build"], app);
	check(existsSync(join(app, "dist/app.js")) && existsSync(join(app, "dist/app.css")), "app builds dist/app.js and dist/app.css with the installed preset");

	// Plain Node: the preset runs there; the renderer entry needs the host's functions, stubbed here, and Svelte's custom-renderer condition.
	const presetExports = run(["node", "--input-type=module", "-e", `const m = await import("@splinter-shell/svelte/vite"); console.log(Object.keys(m).join(","))`], app).trim();
	check(presetExports.includes("splinter"), `plain Node imports @splinter-shell/svelte/vite (${presetExports})`);
	const rendererExports = run(["node", "--conditions=svelte-custom-renderer", "--input-type=module", "-e", `${hostStub}const m = await import("@splinter-shell/svelte"); console.log(Object.keys(m).join(","))`], app).trim();
	check(rendererExports.includes("mountRoot"), `plain Node imports @splinter-shell/svelte (${rendererExports})`);

	// 4. Same bundle as the workspace build. Region comments carry install paths, so they are dropped.
	const strip = (code: string) =>
		code
			.split("\n")
			.filter((line) => !line.startsWith("// Generated by build.ts") && !/^\/\/ (\.\.\/|[\w@.-]+\/)/.test(line))
			.join("\n");
	for (const file of ["app.js", "app.css"]) {
		const installed = strip(readFileSync(join(app, "dist", file), "utf8"));
		const workspace = strip(readFileSync(join(root, "examples/minimal/dist", file), "utf8"));
		check(installed === workspace, `${file} from the packed packages equals the workspace build of examples/minimal`);
		if (installed !== workspace) {
			writeFileSync(join(tmp, `installed-${file}`), installed);
			writeFileSync(join(tmp, `workspace-${file}`), workspace);
			console.log(run(["diff", "-u", join(tmp, `workspace-${file}`), join(tmp, `installed-${file}`)], tmp).slice(0, 3000));
		}
	}

	// 5. templates/shell and docs/guide/first-bar: consumer projects, outside the workspace. Their
	// dependencies are real version ranges, which the registry will serve once the packages are
	// published; until then the tarballs stand in for them, in the copy only.
	const workspaces = JSON.parse(run(["npm", "pack", "--workspaces", "--dry-run", "--json"], root)) as { name: string }[];
	const versions = Object.fromEntries(packed.map((pkg) => [pkg.name, JSON.parse(run(["tar", "-xzOf", join(tarballs, pkg.filename), "package/package.json"], tmp)).version]));
	const sdkAndSvelte = { "@splinter-shell/sdk": `file:${sdkTarball}`, "@splinter-shell/svelte": `file:${svelteTarball}` };

	/** Copies a consumer project out of the repository like an author would, and builds it against the tarballs. */
	function buildConsumer(source: string, label: string): string {
		const dir = join(tmp, label);
		cpSync(join(root, source), dir, { recursive: true, filter: (path) => !/\/(node_modules|dist|dist-web)$/.test(path) });
		const manifest = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
		check(
			workspaces.every((pkg) => pkg.name !== manifest.name),
			`\`npm pack --workspaces\` leaves ${source} out (${workspaces.map((pkg) => pkg.name).join(", ")})`,
		);
		for (const name of ["@splinter-shell/sdk", "@splinter-shell/svelte"]) {
			check(manifest.dependencies?.[name] === `^${versions[name]}`, `${label} asks for ${name} ^${versions[name]} (${manifest.dependencies?.[name]})`);
		}
		check(
			!existsSync(join(dir, "node_modules")) && !existsSync(join(dir, "package-lock.json")) && !existsSync(join(dir, "bun.lock")),
			`${label} has no lockfile and no installed packages`,
		);
		const outside = (readdirSync(dir, { recursive: true }) as string[])
			.filter((name) => /\.(ts|svelte|mjs)$/.test(name))
			.filter((name) => /(from|import)\s*\(?\s*["']\.\.\//.test(readFileSync(join(dir, name), "utf8")));
		check(outside.length === 0, `no file of ${label} imports from outside its folder (${outside.join(", ") || "none"})`);
		writeFileSync(join(dir, "package.json"), JSON.stringify({ ...manifest, dependencies: sdkAndSvelte }));
		run(["npm", "install", "--no-audit", "--no-fund"], dir);
		run(["npm", "run", "typecheck"], dir);
		check(true, `${label} typechecks, .svelte files included (svelte-check)`);
		run(["npm", "run", "build"], dir);
		check(existsSync(join(dir, "dist/app.js")) && existsSync(join(dir, "dist/app.css")), `${label}'s \`build\` writes dist/app.js and dist/app.css, which its shell.toml names`);
		return dir;
	}

	const template = buildConsumer("templates/shell", "the template");
	run(["npx", "vite", "build"], template);
	check(existsSync(join(template, "dist-web/index.html")), "the template builds for the browser too (the `dev` configuration)");

	// The guide's code builds, and the guide shows that code (scripts/check-guide.ts).
	buildConsumer("docs/guide/first-bar", "the first-bar guide");
	const guideProblems = checkGuide();
	for (const problem of guideProblems) console.log(`FAIL ${problem}`);
	check(guideProblems.length === 0, "every snippet of docs/guide/first-bar.md comes from docs/guide/first-bar");
} catch (error) {
	console.error(error instanceof Error ? error.message : error);
	failures.push("script error");
} finally {
	if (failures.length > 0) console.error(`\nkept ${tmp} for inspection`);
	else rmSync(tmp, { recursive: true, force: true });
}
if (failures.length > 0) process.exit(1);
console.log("\ntest:pack passed");
