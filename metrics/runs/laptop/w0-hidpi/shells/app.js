// W0-33 test bundle. Timeline: idle until IDLE0 ms, animate until IDLE0+ANIM, then idle.
const IDLE0 = 5000, ANIM = 10000;
const el = (tag, cls, parent) => { const n = __el(tag); if (cls) __attr(n, "class", cls); if (parent !== undefined) __insert(parent, [n], null); return n; };
const txt = (parent, s) => { const t = __text(s); __insert(parent, [t], null); return t; };
let surface, anim = [], t0 = null, osd = null, needRegion = false, label = null, n = 0;

function buildDrawer(root) {
  const panel = el("div", "drawer", root);
  const head = el("div", "head", panel); label = txt(head, "Drawer");
  const grid = el("div", "grid", panel);
  for (let i = 0; i < 48; i++) {
    const tile = el("div", "tile", grid);
    el("div", "icon", tile); txt(el("div", "name", tile), "Application " + i);
  }
  anim.push((p) => { // p in [0,1] open amount
    __style(panel, "transform", `translateY(${((1 - p) * 40).toFixed(2)}%)`);
    __style(panel, "opacity", p.toFixed(3));
  });
}
function buildBar(root) {
  const bar = el("div", "bar", root);
  for (let i = 0; i < 8; i++) el("div", "ws", bar);
  const ind = el("div", "ind", bar);
  label = txt(el("div", "clock", bar), "00");
  anim.push((p) => __style(ind, "transform", `translateY(${(p * 280).toFixed(1)}px)`));
}
function buildOsd(root, standalone) {
  osd = el("div", standalone ? "osd solo" : "osd", root);
  const track = el("div", "track", osd); const fill = el("div", "fill", track);
  const pct = txt(el("div", "pct", osd), "50"); if (label === null) label = pct;
  anim.push((p) => { __style(fill, "height", `${(p * 100).toFixed(1)}%`);
    __style(osd, "transform", `translateX(${((1 - p) * 80).toFixed(1)}px)`); __style(osd, "opacity", (0.2 + 0.8 * p).toFixed(3)); });
}
export function start(arg) {
  surface = arg.surface;
  const root = arg.root;
  if (surface === "drawer") buildDrawer(root);
  else if (surface === "full") { buildBar(root); buildOsd(root, false); needRegion = true; }
  else if (surface === "bar") buildBar(root);
  else if (surface === "osd") buildOsd(root, true);
  for (const a of anim) a(0.5);
  __wake(IDLE0);
  if (needRegion) __frame(true);
}
export function dispatch() { return 0; }
let go = false;
export function runTimers() {
  if (!go && __now() >= IDLE0) { go = true; __wake(-1); __frame(true); }
}
export function runFrame(now) {
  if (needRegion) {
    needRegion = false;
    const r = __rect(osd).map(Math.round);
    __busSend(JSON.stringify({ v: 1, type: "command", channel: "shell.surface.set_input_region", id: "w033-region",
      payload: { name: "full", rects: [{ x: 0, y: 0, w: 48, h: 4000 }, { x: r[0], y: r[1], w: r[2], h: r[3] }] } }));
  }
  if (!go) return;
  if (t0 === null) t0 = now;
  const t = now - t0;
  if (t > ANIM) { for (const a of anim) a(1); __frame(false); return; }
  const p = 0.5 - 0.5 * Math.cos((t / 1200) * Math.PI); // 1.2 s open, 1.2 s close
  for (const a of anim) a(p);
  if ((++n % 15) === 0) __setText(label, String(n));
  __frame(true);
}
export function busReceive(json) { const m = JSON.parse(json); if (m.type !== "event") __log?.(json); }
