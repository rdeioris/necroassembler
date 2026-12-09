// Window geometry for the playground's desktop (web/desk/desktop.js): snapping, keeping a window
// reachable, layouts as fractions of the desktop, tiling and the order windows are stacked in.
// No DOM: a rectangle is { x, y, w, h } in CSS pixels, the desktop { w, h }.

/** How near, in pixels, an edge must come to another to snap to it. */
export const SNAP = 8;
export const MIN_W = 200, MIN_H = 60;
/** The height of a window's title bar: it stays on the desktop however far the window is dragged. */
export const TITLE_H = 26;
/** How much of a window's width stays on the desktop. */
export const KEEP_W = 80;

/** r with at least the minimum size and its title bar on the desktop. */
export function clampRect(r, desk) {
  const w = Math.max(MIN_W, Math.round(r.w)), h = Math.max(MIN_H, Math.round(r.h));
  const x = Math.min(Math.max(Math.round(r.x), KEEP_W - w), desk.w - KEEP_W);
  const y = Math.min(Math.max(Math.round(r.y), 0), Math.max(0, desk.h - TITLE_H));
  return { x, y, w, h };
}

/** The lines edges snap to along one axis: the desktop's two edges and each other window's two. */
function lines(others, desk, axis) {
  const [p, s, total] = axis === "x" ? ["x", "w", desk.w] : ["y", "h", desk.h];
  const out = [0, total];
  for (const o of others) out.push(o[p], o[p] + o[s]);
  return out;
}

/** The smallest shift, at most d, that puts one of `edges` on one of `targets`; 0 if there is none. */
function nearest(edges, targets, d) {
  let best = 0, bestAbs = Infinity;
  for (const e of edges) for (const t of targets) {
    const k = t - e;
    if (Math.abs(k) < bestAbs) { best = k; bestAbs = Math.abs(k); }
  }
  return bestAbs <= d ? best : 0;
}

/** A window being moved: shifted so an edge within d pixels of the desktop's or another window's
 * edge lies on it. */
export function snapMove(r, others, desk, d = SNAP) {
  const dx = nearest([r.x, r.x + r.w], lines(others, desk, "x"), d);
  const dy = nearest([r.y, r.y + r.h], lines(others, desk, "y"), d);
  return { ...r, x: r.x + dx, y: r.y + dy };
}

/** A window being resized: the edges being dragged (`edges`, letters of "nsew") snap as snapMove's
 * do; the others stay where they are. */
export function snapResize(r, edges, others, desk, d = SNAP) {
  const out = { ...r }, xs = lines(others, desk, "x"), ys = lines(others, desk, "y");
  if (edges.includes("e")) out.w += nearest([r.x + r.w], xs, d);
  if (edges.includes("w")) { const k = nearest([r.x], xs, d); out.x += k; out.w -= k; }
  if (edges.includes("s")) out.h += nearest([r.y + r.h], ys, d);
  if (edges.includes("n")) { const k = nearest([r.y], ys, d); out.y += k; out.h -= k; }
  return out;
}

/** A rectangle as fractions of the desktop, and back: a layout survives a new screen size. */
export const toFractions = (r, desk) => ({ x: r.x / desk.w, y: r.y / desk.h, w: r.w / desk.w, h: r.h / desk.h });
export const fromFractions = (f, desk) => ({
  x: Math.round(f.x * desk.w), y: Math.round(f.y * desk.h), w: Math.round(f.w * desk.w), h: Math.round(f.h * desk.h),
});

/** n rectangles filling the desktop: as many columns as the square root of n rounded up, row by
 * row, the last row's windows sharing its whole width. */
export function tile(n, desk) {
  if (!n) return [];
  const cols = Math.ceil(Math.sqrt(n)), rows = Math.ceil(n / cols), out = [];
  for (let i = 0; i < n; i++) {
    const row = Math.floor(i / cols), col = i - row * cols;
    const inRow = row === rows - 1 ? n - row * cols : cols;
    const x0 = Math.round((col * desk.w) / inRow), x1 = Math.round(((col + 1) * desk.w) / inRow);
    const y0 = Math.round((row * desk.h) / rows), y1 = Math.round(((row + 1) * desk.h) / rows);
    out.push({ x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
  }
  return out;
}

/** The stacking order, bottom first, with `id` on top. */
export const raise = (order, id) => [...order.filter((x) => x !== id), id];

export const LAYOUT_VERSION = 1;

/** A layout as stored: { version, windows }, each window { kind, state, rect (in fractions),
 * rolled, minimized, detached }, bottom first. */
export function serializeLayout(windows) {
  return JSON.stringify({ version: LAYOUT_VERSION, windows });
}

/** The windows of a stored layout, or null when it doesn't parse, has another version, or has a
 * window without a kind or a rectangle of numbers. */
export function parseLayout(text) {
  let v;
  try { v = JSON.parse(text); } catch { return null; }
  if (!v || v.version !== LAYOUT_VERSION || !Array.isArray(v.windows)) return null;
  const isRect = (r) => !!r && ["x", "y", "w", "h"].every((k) => typeof r[k] === "number" && Number.isFinite(r[k]));
  if (!v.windows.every((w) => w && typeof w.kind === "string" && isRect(w.rect))) return null;
  return v.windows.map((w) => ({
    kind: w.kind, state: w.state ?? {}, rect: w.rect, rolled: !!w.rolled, minimized: !!w.minimized, detached: !!w.detached,
  }));
}
