// The playground's docked areas, with no DOM: four areas (left, center, right, bottom) of tabs, where
// each area is, how the sizes are kept sane, the default arrangement of each mode, the layouts the
// user made (version 2, kept per mode in localStorage) and the tab-list operations the desktop uses.
// A rectangle is { x, y, w, h } in CSS pixels, the desktop { w, h }.

export const AREAS = ["left", "center", "right", "bottom"];

/** The area a kind opens in when the current layout doesn't place it. */
export const HOME = {
  editor: "left", output: "left", assembly: "bottom",
  "psx-gpu": "center", "md-vdp": "center", "amiga-chipset": "center", "sms-vdp": "center", "neogeo-lspc": "center", "nes-ppu": "center", "a26-tia": "center", "apple2-video": "center", "c64-vic": "center",
  registers: "right", "psx-gte": "right", "psx-spu": "right", "md-z80": "right", "md-sound": "right",
  "amiga-paula": "right",
  "sms-z80": "right", "sms-sound": "right",
  "neogeo-z80": "right", "neogeo-sound": "right", "neogeo-system": "right",
  "nes-apu": "right", "a26-audio": "right", "apple2-speaker": "right", keyboard: "right",
  "c64-sid": "right", "c64-cia": "right",
  pad: "right", tool: "right", reference: "right",
  timeline: "bottom", memory: "bottom", stop: "bottom", find: "bottom",
};
/** The colour family of a kind's tab. */
export const CATEGORY = {
  editor: "code", output: "code", assembly: "code",
  "psx-gpu": "machine", "psx-gte": "machine", "psx-spu": "machine", "md-vdp": "machine", "md-z80": "machine",
  "md-sound": "machine", "amiga-chipset": "machine", "amiga-paula": "machine", "sms-vdp": "machine", "sms-z80": "machine", "sms-sound": "machine",
  "neogeo-lspc": "machine", "neogeo-z80": "machine", "neogeo-sound": "machine", "neogeo-system": "machine", "nes-ppu": "machine", "nes-apu": "machine", "a26-tia": "machine", "a26-audio": "machine",
  "apple2-video": "machine", "apple2-speaker": "machine", keyboard: "machine", "c64-vic": "machine",
  "c64-sid": "machine", "c64-cia": "machine", pad: "machine",
  registers: "inspect", memory: "inspect", stop: "inspect", find: "inspect", timeline: "inspect",
  tool: "inspect", reference: "inspect",
};
export const homeOf = (kind) => HOME[kind] ?? "right";
export const categoryOf = (kind) => CATEGORY[kind] ?? "inspect";

/** Every shown area keeps at least this much width / height. */
export const MIN_AREA_W = 160, MIN_AREA_H = 120;
/** The thickness of a splitter. */
export const SPLITTER = 6;

export const LAYOUT_VERSION = 2;

/** The mode the debugger of each target uses. */
export const MODE_OF = { psx: "psx", genesis: "md", amiga: "amiga", sms: "sms", neogeo: "neogeo", nes: "nes", atari2600: "a26", apple2: "apple2", c64: "c64" };

const tab = (kind) => ({ kind, state: {}, detached: false });
const area = (...kinds) => ({ tabs: kinds.map(tab), selected: 0 });
const layout = (sizes, left, center, right, bottom) => ({
  version: LAYOUT_VERSION, sizes, areas: { left, center, right, bottom }, floating: [],
});

export const DEFAULTS = {
  edit: layout({ left: 0.5, right: 0.3, bottom: 0.3 }, area("editor"), area("output"), area(), area()),
  psx: layout({ left: 0.3, right: 0.26, bottom: 0.28 }, area("editor", "output"), area("psx-gpu"),
    area("registers", "psx-gte", "psx-spu", "pad"), area("timeline", "stop", "memory", "find")),
  md: layout({ left: 0.3, right: 0.26, bottom: 0.28 }, area("editor", "output"), area("md-vdp"),
    area("registers", "md-z80", "md-sound", "pad"), area("timeline", "stop", "memory", "find")),
  amiga: layout({ left: 0.3, right: 0.26, bottom: 0.28 }, area("editor", "output"), area("amiga-chipset"),
    area("registers", "amiga-paula", "pad"), area("timeline", "stop", "memory", "find")),
  sms: layout({ left: 0.3, right: 0.26, bottom: 0.28 }, area("editor", "output"), area("sms-vdp"),
    area("registers", "sms-z80", "sms-sound", "pad"), area("timeline", "stop", "memory", "find")),
  neogeo: layout({ left: 0.3, right: 0.3, bottom: 0.28 }, area("editor", "output"), area("neogeo-lspc"),
    area("registers", "neogeo-z80", "neogeo-sound", "neogeo-system", "pad"), area("timeline", "stop", "memory", "find")),
  nes: layout({ left: 0.3, right: 0.26, bottom: 0.28 }, area("editor", "output"), area("nes-ppu"),
    area("registers", "nes-apu", "pad"), area("timeline", "stop", "memory", "find")),
  a26: layout({ left: 0.3, right: 0.3, bottom: 0.28 }, area("editor", "output"), area("a26-tia"),
    area("registers", "a26-audio", "pad"), area("timeline", "stop", "memory", "find")),
  apple2: layout({ left: 0.3, right: 0.3, bottom: 0.28 }, area("editor", "output"), area("apple2-video"),
    area("registers", "keyboard", "apple2-speaker"), area("timeline", "stop", "memory", "find")),
  c64: layout({ left: 0.3, right: 0.3, bottom: 0.28 }, area("editor", "output"), area("c64-vic"),
    area("registers", "c64-sid", "c64-cia", "keyboard", "pad"), area("timeline", "stop", "memory", "find")),
};

/** A copy of a mode's default layout (editing's for a mode it doesn't know). */
export const defaultLayout = (mode) => structuredClone(DEFAULTS[mode] ?? DEFAULTS.edit);

const px = (f, total) => Math.round(f * total);

/**
 * Where each area is, in pixels, and the splitters between the shown ones. `sizes` are fractions
 * ({ left, right, bottom }), `occupied` says which areas have tabs ({ left, center, right, bottom }).
 * The sizes go through clampSizes first, so any sizes give areas at their minimums; no width or
 * height is negative. An area with no tabs is null and its space goes to the others; a splitter is
 * { id: "left" | "right" | "bottom", x, y, w, h, vertical }.
 */
export function areaRects(sizes, occupied, desk) {
  const out = layoutRects(clampSizes(sizes, occupied, desk), occupied, desk);
  for (const r of [out.left, out.center, out.right, out.bottom, ...out.splitters]) {
    if (r) { r.w = Math.max(0, r.w); r.h = Math.max(0, r.h); }
  }
  return out;
}

function layoutRects(sizes, occupied, desk) {
  const S = SPLITTER, out = { left: null, center: null, right: null, bottom: null, splitters: [] };
  const L = px(sizes.left, desk.w), R = px(sizes.right, desk.w), B = px(sizes.bottom, desk.h);
  const hasRest = occupied.center || occupied.right || occupied.bottom;
  let x0 = 0;
  if (occupied.left) {
    if (hasRest) {
      out.left = { x: 0, y: 0, w: L, h: desk.h };
      out.splitters.push({ id: "left", x: L, y: 0, w: S, h: desk.h, vertical: true });
      x0 = L + S;
    } else out.left = { x: 0, y: 0, w: desk.w, h: desk.h };
  }
  const restW = desk.w - x0;
  const hasTop = occupied.center || occupied.right;
  const topH = occupied.bottom ? desk.h - B - S : desk.h;
  if (occupied.center && occupied.right) {
    const cw = restW - R - S;
    out.center = { x: x0, y: 0, w: cw, h: topH };
    out.splitters.push({ id: "right", x: x0 + cw, y: 0, w: S, h: topH, vertical: true });
    out.right = { x: desk.w - R, y: 0, w: R, h: topH };
  } else if (occupied.center) out.center = { x: x0, y: 0, w: restW, h: topH };
  else if (occupied.right) out.right = { x: x0, y: 0, w: restW, h: topH };
  if (occupied.bottom) {
    if (hasTop) {
      out.splitters.push({ id: "bottom", x: x0, y: topH, w: restW, h: S, vertical: false });
      out.bottom = { x: x0, y: topH + S, w: restW, h: B };
    } else out.bottom = { x: x0, y: 0, w: restW, h: desk.h };
  }
  return out;
}

/** The size of a splitter's area in pixels, kept between `min` and what is left for the others; when
 * there isn't room for both minimums, the available space is shared in proportion to them. */
function clampPx(v, avail, min, restMin) {
  if (avail < min + restMin) return Math.round((Math.max(0, avail) * min) / (min + restMin));
  return Math.min(Math.max(v, min), avail - restMin);
}

/**
 * `sizes` with each shown area kept at its minimum (MIN_AREA_W wide, MIN_AREA_H high) and enough
 * left for the areas it shares the desktop with. Sizes of folded areas, or of areas that have no
 * neighbour to share with, stay as they are. On a desktop too small for the minimums the space is
 * shared fairly. Never negative.
 */
export function clampSizes(sizes, occupied, desk) {
  const S = SPLITTER, out = { ...sizes };
  const frac = (v, total) => (total > 0 ? Math.max(0, v) / total : 0);
  let x0 = 0;
  const hasRest = occupied.center || occupied.right || occupied.bottom;
  if (occupied.left && hasRest) {
    const restMin = occupied.center && occupied.right ? 2 * MIN_AREA_W + S : MIN_AREA_W;
    const L = clampPx(sizes.left * desk.w, desk.w - S, MIN_AREA_W, restMin);
    out.left = frac(L, desk.w);
    x0 = L + S;
  }
  if (occupied.center && occupied.right) {
    const R = clampPx(sizes.right * desk.w, desk.w - x0 - S, MIN_AREA_W, MIN_AREA_W);
    out.right = frac(R, desk.w);
  }
  if (occupied.bottom && (occupied.center || occupied.right)) {
    const B = clampPx(sizes.bottom * desk.h, desk.h - S, MIN_AREA_H, MIN_AREA_H);
    out.bottom = frac(B, desk.h);
  }
  for (const k of ["left", "right", "bottom"]) if (!(out[k] >= 0)) out[k] = 0;
  return out;
}

// ---- saved layouts (version 2) ----

/** A layout as stored: { version: 2, sizes, areas: { left: { tabs, selected }, ... }, floating }.
 * A tab is { kind, state, detached }; a floating one adds rect, in fractions of the desktop, and
 * from, the area it docks back into (none: its home). Floating ones are listed bottom first. */
export const serializeLayout = (l) => JSON.stringify({
  version: LAYOUT_VERSION, sizes: l.sizes, areas: l.areas, floating: l.floating,
});

const isObject = (v) => !!v && typeof v === "object" && !Array.isArray(v);
const isNum = (n) => typeof n === "number" && Number.isFinite(n);
const toItem = (t) => ({ kind: t.kind, state: isObject(t.state) ? t.state : {}, detached: !!t.detached });

/** The layout stored as text, or null when it doesn't parse, is another version (the free windows
 * of version 1 included) or has a malformed shape. Items without a kind are dropped; an area that's
 * missing is empty; `selected` is brought into range. */
export function parseLayout(text) {
  let v;
  try { v = JSON.parse(text); } catch { return null; }
  if (!isObject(v) || v.version !== LAYOUT_VERSION || !isObject(v.sizes) || !isObject(v.areas)) return null;
  if (!["left", "right", "bottom"].every((k) => isNum(v.sizes[k]))) return null;
  if (v.floating !== undefined && !Array.isArray(v.floating)) return null;
  const areas = {};
  for (const name of AREAS) {
    const a = v.areas[name];
    if (a === undefined) { areas[name] = { tabs: [], selected: 0 }; continue; }
    if (!isObject(a) || !Array.isArray(a.tabs)) return null;
    const tabs = a.tabs.filter((t) => isObject(t) && typeof t.kind === "string").map(toItem);
    const sel = isNum(a.selected) ? Math.trunc(a.selected) : 0;
    areas[name] = { tabs, selected: Math.min(Math.max(sel, 0), Math.max(0, tabs.length - 1)) };
  }
  const isRect = (r) => isObject(r) && ["x", "y", "w", "h"].every((k) => isNum(r[k]));
  const floating = (v.floating ?? [])
    .filter((t) => isObject(t) && typeof t.kind === "string" && isRect(t.rect))
    .map((t) => ({
      ...toItem(t), rect: { x: t.rect.x, y: t.rect.y, w: t.rect.w, h: t.rect.h },
      ...(AREAS.includes(t.from) ? { from: t.from } : {}),
    }));
  return {
    version: LAYOUT_VERSION, sizes: { left: v.sizes.left, right: v.sizes.right, bottom: v.sizes.bottom }, areas, floating,
  };
}

export const layoutKey = (mode) => "necro.layout." + mode;

const tabCount = (l) => AREAS.reduce((n, a) => n + l.areas[a].tabs.length, l.floating.length);

/** The mode's stored layout, or its default when there is none, it has no tabs, it doesn't parse,
 * it is a version 1 layout or storage refuses. */
export function loadLayout(storage, mode) {
  let text = null;
  try { text = storage.getItem(layoutKey(mode)); } catch { /* storage refused */ }
  const l = text ? parseLayout(text) : null;
  return l && tabCount(l) ? l : defaultLayout(mode);
}

/** Stores the mode's layout; a full or refusing storage keeps it for this visit only. */
export function saveLayout(storage, mode, l) {
  try { storage.setItem(layoutKey(mode), serializeLayout(l)); } catch { /* storage full or refused */ }
}

// ---- tab lists (none of them changes its input) ----

/** `list` with `item` at index i (brought into range). */
export function insertAt(list, i, item) {
  const at = Math.min(Math.max(i, 0), list.length);
  return [...list.slice(0, at), item, ...list.slice(at)];
}

/** `list` without index i (unchanged when it is out of range). */
export const removeAt = (list, i) => (i >= 0 && i < list.length ? [...list.slice(0, i), ...list.slice(i + 1)] : [...list]);

/** `list` with the item at `from` moved so it ends up at index `to`. */
export function move(list, from, to) {
  if (from < 0 || from >= list.length) return [...list];
  const rest = removeAt(list, from);
  return insertAt(rest, to, list[from]);
}

/** The selected index once `removed` has left a list that is now `length` long: the tab that took
 * the selected one's place (its right neighbour), else the one to the left; a selection before the
 * removed tab shifts down with the list. 0 when nothing is left. */
export function selectAfterRemove(selected, removed, length) {
  if (length <= 0) return 0;
  if (removed < selected) return selected - 1;
  if (removed > selected) return Math.min(selected, length - 1);
  return Math.min(removed, length - 1);
}

/** Where a tab dropped at `x` goes in a strip whose other tabs' centres are `midpoints` (left to
 * right): after every tab whose centre is left of it. */
export const insertionIndex = (midpoints, x) => midpoints.filter((m) => m < x).length;

/**
 * The sizes once splitter `id` is dragged to `pointer` ({ x, y }, in the desktop's pixels), with
 * the pointer standing for the splitter's centre line, as areaRects places it: left = (x - S/2)/W,
 * right = (W - x - S/2)/W, bottom = (H - y - S/2)/H, where S is the splitter's thickness. The other
 * sizes are kept, and the whole goes through clampSizes.
 */
export function sizeFromDrag(id, pointer, desk, occupied, sizes) {
  const half = SPLITTER / 2, out = { ...sizes };
  const frac = (v, total) => (total > 0 ? v / total : 0);
  if (id === "left") out.left = frac(pointer.x - half, desk.w);
  else if (id === "right") out.right = frac(desk.w - pointer.x - half, desk.w);
  else if (id === "bottom") out.bottom = frac(desk.h - pointer.y - half, desk.h);
  return clampSizes(out, occupied, desk);
}

/** The thickness of the strip a folded area shows while a tab is dragged. */
export const DROP = 32;

/**
 * Where each folded area shows its drop strip while a tab is dragged, in pixels: left at the left
 * edge, right at the right edge (down to the bottom area), bottom at the bottom edge (right of the
 * left area), and center along the top of the right-hand part, where it would be. Shown areas have
 * none. The strips don't overlap.
 */
export function dropStrips(sizes, occupied, desk) {
  const s = clampSizes(sizes, occupied, desk), D = DROP, S = SPLITTER, W = desk.w, H = desk.h, out = {};
  const pos = (r) => ({ x: r.x, y: r.y, w: Math.max(0, r.w), h: Math.max(0, r.h) });
  // where the right-hand part starts, and where the top row ends
  const x0 = occupied.left ? Math.max(0, Math.min(px(s.left, W) + S, W - 2 * D)) : D;
  const top = occupied.bottom ? Math.max(D, H - px(s.bottom, H) - S) : H - D;
  if (!occupied.left) out.left = pos({ x: 0, y: 0, w: D, h: H });
  if (!occupied.bottom) out.bottom = pos({ x: x0, y: H - D, w: W - x0, h: D });
  if (!occupied.right) out.right = pos({ x: W - D, y: 0, w: D, h: top });
  if (!occupied.center) {
    const w = occupied.right ? W - x0 - px(s.right, W) - S : W - x0 - D;
    out.center = pos({ x: x0, y: 0, w: Math.max(D, w), h: D });
  }
  return out;
}

/** The area a kind opens in for a mode: where the mode's default layout has it, else its home. */
export function openArea(mode, kind) {
  // the generated assembly: beside the source, the output's neighbour while editing
  if (kind === "assembly" && mode === "edit") return "center";
  const l = DEFAULTS[mode] ?? DEFAULTS.edit;
  return AREAS.find((a) => l.areas[a].tabs.some((t) => t.kind === kind)) ?? homeOf(kind);
}

/** For each item of a layout, the open tab it should reuse, or null: a tab of the same kind (for
 * kinds opened more than once, one whose state is the item's), each tab at most once. A second pass
 * gives an item with an empty state any tab of its kind still unclaimed.
 * `open`: [{ kind }]; `multi(kind)`; `stateOf(tab)`. */
export function matchTabs(open, items, multi, stateOf) {
  const taken = new Set(), result = items.map(() => null);
  const claim = (i, ok) => {
    const t = open.find((x) => x.kind === items[i].kind && !taken.has(x) && ok(x));
    if (t) { taken.add(t); result[i] = t; }
  };
  const key = (v) => JSON.stringify(v ?? {});
  items.forEach((item, i) => claim(i, multi(item.kind) ? (x) => key(stateOf(x)) === key(item.state) : () => true));
  items.forEach((item, i) => {
    if (!result[i] && multi(item.kind) && key(item.state) === "{}") claim(i, () => true);
  });
  return result;
}

/** Every tab of a layout in the order the small screen's single strip shows them: left's, center's,
 * right's and bottom's, then the floating ones. */
export const compactOrder = (l) => [...AREAS.flatMap((a) => l.areas[a].tabs), ...l.floating];
