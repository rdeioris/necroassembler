// Rectangles on the playground's desktop (web/desk/desktop.js): keeping a window reachable, and
// rects as fractions of the desktop. No DOM: a rectangle is { x, y, w, h } in CSS pixels, the
// desktop { w, h }.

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

/** A rectangle as fractions of the desktop, and back: a layout survives a new screen size. */
export const toFractions = (r, desk) => ({ x: r.x / desk.w, y: r.y / desk.h, w: r.w / desk.w, h: r.h / desk.h });
export const fromFractions = (f, desk) => ({
  x: Math.round(f.x * desk.w), y: Math.round(f.y * desk.h), w: Math.round(f.w * desk.w), h: Math.round(f.h * desk.h),
});
