// W2-14 measurement bundle. Panels slide with CSS transitions; JS only flips a class every 1.2 s.
// Surfaces: "merged" (frame, bar and three panels as one shape, with content), "bare" (the same
// without content), "plain" (the same content on ordinary CSS backgrounds, no merged shape).
const IDLE = 3000, STEP = 1200, STEPS = 10;
const el = (tag, attrs, parent) => {
  const id = __el(tag);
  for (const [k, v] of Object.entries(attrs)) __attr(id, k, v);
  __insert(parent, [id], null);
  return id;
};
const text = (parent, s) => __insert(parent, [__text(s)], null);
let body, step = 0, calls = 0;
export function start({ root, surface }) {
  body = el("div", { class: `screen ${surface}` }, root);
  if (surface !== "plain") {
    el("merged-shape", {
      members: ".panel", blend: "32", frame: "10", "frame-radius": "25",
    }, body);
  }
  const content = surface !== "bare";
  const bar = el("div", { class: "panel bar" }, body);
  const dash = el("div", { class: "panel dash" }, body);
  const side = el("div", { class: "panel side" }, body);
  const osd = el("div", { class: "panel osd" }, body);
  if (content) {
    for (let i = 0; i < 8; i++) text(el("div", { class: "ws" }, bar), String(i + 1));
    for (const [title, n] of [["Weather", 6], ["Media", 6], ["System", 12]]) {
      const card = el("div", { class: "card" }, dash);
      text(el("div", { class: "title" }, card), title);
      for (let i = 0; i < n; i++) {
        const row = el("div", { class: "row" }, card);
        el("div", { class: "dot" }, row);
        text(el("div", {}, row), `${title} reading ${i}: ${(i * 37) % 100}%`);
      }
    }
    for (let i = 0; i < 6; i++) {
      const note = el("div", { class: "note" }, side);
      text(el("div", { class: "title" }, note), `Notification ${i}`);
      text(el("div", {}, note), "Some text that wraps over two lines in the narrow panel");
    }
    el("div", { class: "fill" }, el("div", { class: "track" }, osd));
  }
  __wake(IDLE);
}
export function dispatch() { return 0; }
export function runTimers() {
  if (__now() < IDLE + step * STEP) return;
  step++;
  __attr(body, "class", __getAttr(body, "class").replace(" open", "") + (step % 2 ? " open" : ""));
  __flush();
  __wake(step < STEPS ? IDLE + step * STEP : -1);
  if (step === STEPS) __log(`runFrame calls: ${calls}`);
}
export function runFrame() { calls++; }
