// `bun run test:guide`: proves the guides teach the code they are about: docs/guide/first-bar.md
// against docs/guide/first-bar, plugin-protocol.md against examples/plugins/hello and
// extension-recipes.md against docs/guide/extension-recipes.
//
// Every fenced block of a guide whose info string names a file (```svelte
// src/Bar.svelte) must be made of lines of that file, in the file's order: the whole file, or a
// partial version that leaves lines out, as an early step does before a later one adds them. The
// blocks of one file together must also cover every line of it, so a reader who follows the guide
// ends with the finished file. Blank lines and indentation are ignored. Blocks with no file name
// (shell commands) are not code of the project and are not checked.
//
// The first-bar folder must also stay out of the workspace and hold no lockfile, build output or
// installed packages in git. `scripts/test-pack.ts` builds the folder against the packed packages.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
/** A guide, and the folder with the files its blocks show. `project` marks a buildable project. */
const guides = [
	{ guidePath: "docs/guide/first-bar.md", folder: "docs/guide/first-bar", project: true },
	{ guidePath: "docs/guide/plugin-protocol.md", folder: "examples/plugins/hello", project: false },
	{ guidePath: "docs/guide/extension-recipes.md", folder: "docs/guide/extension-recipes", project: false },
];

/** The non-blank lines of a text, trimmed. */
const linesOf = (text: string): string[] =>
	text
		.split("\n")
		.map((line) => line.trim())
		.filter((line) => line !== "");

/** The problems found in one guide; an empty list means it matches the code. */
function checkOne({ guidePath, folder, project }: (typeof guides)[number]): string[] {
	const problems: string[] = [];
	const git = (...args: string[]) => {
		const result = Bun.spawnSync(["git", ...args], { cwd: root, stdout: "pipe", stderr: "pipe" });
		return result.exitCode === 0 ? result.stdout.toString().split("\n").filter(Boolean) : null;
	};

	// The files of the folder that git tracks or would track.
	const files = git("ls-files", "-co", "--exclude-standard", "--", folder)?.map((path) => path.slice(folder.length + 1));
	if (files === undefined || files === null || files.length === 0) return [`no files found in ${folder}`];
	if (project) {
		const forbidden = files.filter((file) => /(^|\/)(bun\.lockb?|package-lock\.json|dist|node_modules)(\/|$)/.test(file));
		if (forbidden.length > 0) problems.push(`${folder} holds files that must not be committed: ${forbidden.join(", ")}`);

		const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as { workspaces?: string[] };
		for (const pattern of manifest.workspaces ?? []) {
			const prefix = pattern.replace(/\*.*$/, "");
			if (`${folder}/`.startsWith(prefix) && prefix !== "") problems.push(`the root workspaces ("${pattern}") include ${folder}`);
		}
	}

	const text = readFileSync(join(root, guidePath), "utf8");
	const covered = new Map<string, Set<string>>();
	let blocks = 0;
	for (const match of text.matchAll(/^```(\S*)[ \t]*(\S*)\n([\s\S]*?)^```$/gm)) {
		const [, , file, body] = match;
		if (file === "") continue;
		blocks += 1;
		const where = `${guidePath}: the ${file} block that starts "${linesOf(body)[0] ?? ""}"`;
		if (!files.includes(file)) {
			problems.push(`${where} names a file that is not in ${folder}`);
			continue;
		}
		const actual = linesOf(readFileSync(join(root, folder, file), "utf8"));
		let at = 0;
		for (const line of linesOf(body)) {
			const found = actual.indexOf(line, at);
			if (found === -1) {
				problems.push(`${where} has a line the file doesn't have there: ${line}`);
				break;
			}
			at = found + 1;
		}
		const seen = covered.get(file) ?? new Set<string>();
		for (const line of linesOf(body)) seen.add(line);
		covered.set(file, seen);
	}
	if (blocks === 0) problems.push(`${guidePath} has no block that names a file`);

	for (const file of files.filter((name) => name !== ".gitignore")) {
		const seen = covered.get(file);
		if (seen === undefined) {
			problems.push(`${guidePath} never shows ${file}`);
			continue;
		}
		const missing = linesOf(readFileSync(join(root, folder, file), "utf8")).filter((line) => !seen.has(line));
		if (missing.length > 0) problems.push(`${guidePath} leaves out lines of ${file}: ${missing.join(" | ")}`);
	}
	return problems;
}

/** The problems found in all guides. */
export function checkGuide(): string[] {
	return guides.flatMap(checkOne);
}

if (import.meta.main) {
	const problems = checkGuide();
	for (const problem of problems) console.error(`FAIL ${problem}`);
	if (problems.length > 0) process.exit(1);
	console.log("test:guide passed");
}
