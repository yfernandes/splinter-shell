// `bun run dev:shell`: rebuild the bundle when a source changes, and run Splinter in dev mode, which
// reads the bundle again as soon as the build writes it. Stop with Ctrl-C.
import { spawn, spawnSync } from "node:child_process";

// Splinter needs the bundle to exist when it starts, so the first build is not left to the watcher.
const first = spawnSync("npx", ["vite", "build", "--config", "vite.shell.config.ts"], { stdio: "inherit" });
if (first.status !== 0) process.exit(first.status ?? 1);

const children = [
	spawn("npx", ["vite", "build", "--watch", "--config", "vite.shell.config.ts"], { stdio: "inherit" }),
	// SPLINTER_DEV=1 makes splinter-shell watch dist/app.js and dist/app.css.
	spawn("splinter-shell", ["."], { stdio: "inherit", env: { ...process.env, SPLINTER_DEV: "1" } }),
];

let stopping = false;
const stop = (code) => {
	if (stopping) return;
	stopping = true;
	for (const child of children) child.kill("SIGTERM");
	process.exitCode = code;
};
for (const child of children) {
	child.on("exit", (code) => stop(code ?? 1));
	child.on("error", (error) => {
		console.error(error.message);
		stop(1);
	});
}
process.on("SIGINT", () => stop(0));
process.on("SIGTERM", () => stop(0));
