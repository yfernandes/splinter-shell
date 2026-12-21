// The shell the splinter-ui tests run. Each surface exercises one part of the JS host.
import { runFrame, runTimers } from "../../../../../packages/sdk/src/dom/index.ts"; // First: it installs the globals.
import { attr, dispatch, el, focus, insert, insertFragment, on, remove, setText, style } from "./dom.ts";

export { dispatch, runFrame, runTimers };

export function busReceive(_envelopeJson: string): void {}

type Start = { root: NodeId; surface: string; output: string | null };

export function start(ctx: Start): void {
	(globalThis as any).startContext = ctx;
	const surfaces: Record<string, (ctx: Start) => NodeId> = { counter, rail, osd, search };
	const surface = surfaces[ctx.surface];
	if (surface === undefined) throw new Error(`no surface named ${ctx.surface}`);
	insert(ctx.root, [surface(ctx)]);
}

/** Clicks, and a conditional block of two nodes that opens on odd counts. */
function counter(): NodeId {
	let count = 0;
	const button = el("button", { class: "counter" }, "0 clicks");
	const anchor = __comment("if");
	const bar = el("div", { class: "bar" }, el("span", { class: "title" }, "counter"), button, anchor);
	let block: NodeId[] = [];
	on(button, "click", () => {
		count++;
		setText(button, `${count} ${count === 1 ? "click" : "clicks"}`);
		if (count % 2 === 1) {
			block = [el("span", { class: "badge" }, "odd"), el("span", {}, "!")];
			insertFragment(bar, block, anchor);
		} else {
			block.forEach(remove);
		}
	});
	return bar;
}

/** A vertical bar: wheel, hover from JS, an SVG and an icon-font ligature. */
function rail({ output }: Start): NodeId {
	let active = output === "DP-1" ? 0 : 4;
	const labels = ["1", "2", "3", "4", "5"].map((n) => el("span", { class: "workspace" }, n));
	const mark = () => labels.forEach((id, i) => attr(id, "class", i === active ? "workspace active" : "workspace"));
	mark();
	const workspaces = el("div", { class: "workspaces" }, ...labels);
	on(workspaces, "wheel", (event) => {
		active = Math.min(Math.max(active + Math.sign(event.deltaY), 0), labels.length - 1);
		mark();
	});

	const tray = el("div", { class: "tray" });
	const toggle = el("button", { class: "toggle" }, "more");
	on(toggle, "click", () => insert(tray, [el("span", { class: "network" }, "wifi")]));

	const overlay = el("span", { class: "overlay" });
	const power = el("button", { class: "power" }, overlay, el("span", { class: "icon" }, "power"));
	on(power, "mouseenter", () => attr(overlay, "class", "overlay hovered"));
	on(power, "mouseleave", () => attr(overlay, "class", "overlay"));

	const logo = el("svg", { viewBox: "0 0 10 10", width: "20", height: "20" }, el("path", { d: "M0 0H10V10Z" }));
	return el("div", { class: "rail" }, logo, workspaces, tray, toggle, power);
}

/**
 * A panel that slides in from the right edge: on hover until the pointer leaves, or for 2 s
 * through `showOsd()`. Its slider drags through `window` listeners.
 */
function osd(): NodeId {
	const ripples = el("span", { class: "ripples" });
	const slider = el("div", { class: "slider", role: "slider", "aria-valuenow": "0.6" }, ripples);
	const panel = el("div", { class: "panel" }, slider);
	const edge = el("div", { class: "edge" });
	const root = el("div", { class: "osd" }, edge, panel);
	const show = (open: boolean) => attr(panel, "class", open ? "panel open" : "panel");
	on(edge, "mouseenter", () => show(true));
	on(root, "mouseleave", () => show(false));
	(globalThis as any).showOsd = () => {
		show(true);
		setTimeout(() => show(false), 2000);
	};

	const drag = (event: any) => {
		const [, y, , height] = __rect(slider);
		attr(slider, "aria-valuenow", String(Math.min(Math.max(1 - (event.clientY - y) / height, 0), 1)));
	};
	const release = () => {
		window.removeEventListener("pointermove", drag as any);
		window.removeEventListener("pointerup", release);
	};
	on(slider, "pointerdown", (event) => {
		drag(event);
		window.addEventListener("pointermove", drag as any);
		window.addEventListener("pointerup", release);
	});

	// The size is written in an animation frame, so the CSS transition starts from 0.
	on(ripples, "mousedown", () => {
		const [, , width, height] = __rect(ripples);
		const ripple = el("span", { class: "ripple" });
		insert(ripples, [ripple]);
		requestAnimationFrame(() => style(ripple, "width", `${Math.hypot(width, height)}px`));
		setTimeout(() => {
			style(ripple, "opacity", "0");
			setTimeout(() => remove(ripple), 200);
		}, 700);
	});
	return root;
}

const APPS = [
	"Firefox", "Calculator", "Calendar", "Files", "Htop", "Images", "Music", "Settings", "Terminal",
];
const ACTIONS = ["calc"];

/** A query field that filters a list, as a launcher does. It writes the query back on input. */
function search(): NodeId {
	let query = "";
	let highlighted = 0;
	let names: string[] = [];
	let rows: NodeId[] = [];
	const input = el("input", { type: "text", value: "" });
	const clear = el("button", { class: "clear" }, "x");
	const field = el("div", { class: "field" }, input);
	const anchor = __comment("each");
	const list = el("div", { class: "list" }, anchor);

	const highlight = () =>
		rows.forEach((row, i) => attr(row, "class", i === highlighted ? "row active" : "row"));
	const update = (text: string) => {
		if (query === "" && text !== "") insert(field, [clear]);
		if (query !== "" && text === "") __detach(clear);
		query = text;
		attr(input, "value", query);
		names = query.startsWith(":")
			? ACTIONS.filter((name) => name.startsWith(query.slice(1)))
			: APPS.filter((name) => name.toLowerCase().includes(query.toLowerCase()));
		// Clearing the list takes its anchor out too, then puts it back in the same batch.
		[...rows, anchor].forEach(remove);
		insert(list, [anchor]);
		rows = names.map((name) => el("div", {}, name));
		insertFragment(list, rows, anchor);
		highlighted = 0;
		highlight();
	};
	on(input, "input", () => update(__value(input) ?? ""));
	on(clear, "click", () => {
		update("");
		focus(input);
	});
	on(input, "keydown", (event) => {
		const step = ({ Tab: 1, ArrowDown: 1, ArrowUp: -1 } as Record<string, number>)[event.key];
		if (step !== undefined) {
			highlighted = Math.min(Math.max(highlighted + step, 0), rows.length - 1);
			highlight();
		} else if (event.key === "Escape") {
			__close();
		} else if (event.key === "Enter") {
			if (query.startsWith(":")) update(`:${names[highlighted]} `);
			else __close();
		} else {
			return;
		}
		event.preventDefault();
	});
	update("");
	setTimeout(() => focus(input), 50);
	return el("div", { class: "search" }, list, field);
}
