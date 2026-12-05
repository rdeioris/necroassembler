// VDP1 command tables. No DOM: tested under node.
//
// A command is 32 bytes (16 big-endian words) in VDP1 VRAM (VDP1_VRAM = 0x25C00000); the VDP1
// starts at address 0 and follows the list until a command with END set:
//   0x00 CMDCTRL  END (15), JP jump mode (14-12: 0 next, 1 assign, 2 call, 3 return; +4 skip),
//                 ZP zoom point (11-8), Dir character flip (5: vertical, 4: horizontal),
//                 Comm (3-0): 0 normal sprite, 1 scaled sprite, 2 distorted sprite, 4 polygon,
//                 5 polyline, 6 line, 8 user clipping, 9 system clipping, 10 local coordinates
//   0x02 CMDLINK  jump address / 8
//   0x04 CMDPMOD  MON (15), HSS (12), pre-clipping off (11), user clipping on (10), clipping
//                 mode (9: draw outside), mesh (8), end codes off (7), transparent dots shown (6),
//                 colour mode (5-3: 0 bank 16 colours, 1 LUT 16, 2 bank 64, 3 bank 128, 4 bank
//                 256, 5 RGB), colour calculation (2-0: 0 replace, 1 shadow, 2 half luminance,
//                 3 half transparent, 4 gouraud, 6 gouraud + half luminance, 7 gouraud + half
//                 transparent)
//   0x06 CMDCOLR  colour bank, LUT address / 8, or the RGB colour of a polygon or line
//   0x08 CMDSRCA  character address / 8
//   0x0A CMDSIZE  width / 8 (13-8), height (7-0)
//   0x0C..0x1A    CMDXA, CMDYA, CMDXB, CMDYB, CMDXC, CMDYC, CMDXD, CMDYD (signed)
//   0x1C CMDGRDA  gouraud table address / 8: four RGB 5:5:5 words, one a vertex, 16 per
//                 channel leaving the colour as it is
// Scaled sprites: with ZP 0, A is the top left and C the bottom right corner; otherwise A is
// the zoom point and (XB, YB) the size drawn. ZP: 5 top left, 6 top centre, 7 top right,
// 9 centre left, 10 centre, 11 centre right, 13 bottom left, 14 bottom centre, 15 bottom right.
// User clipping: A top left, C bottom right. System clipping: C bottom right. Local
// coordinates: A is the new origin.

export const VDP1_COMMANDS = {
  normal:    { comm: 0x0, name: "Normal sprite", points: ["A"] },
  scaled:    { comm: 0x1, name: "Scaled sprite", points: ["A", "C"] },
  distorted: { comm: 0x2, name: "Distorted sprite", points: ["A", "B", "C", "D"] },
  polygon:   { comm: 0x4, name: "Polygon", points: ["A", "B", "C", "D"] },
  polyline:  { comm: 0x5, name: "Polyline", points: ["A", "B", "C", "D"] },
  line:      { comm: 0x6, name: "Line", points: ["A", "B"] },
  userclip:  { comm: 0x8, name: "User clipping", points: ["A", "C"] },
  sysclip:   { comm: 0x9, name: "System clipping", points: ["C"] },
  local:     { comm: 0xA, name: "Local coordinates", points: ["A"] },
  end:       { comm: 0x0, name: "End", points: [] },
};
export const COLOR_MODES = ["bank, 16 colours", "LUT, 16 colours", "bank, 64 colours", "bank, 128 colours", "bank, 256 colours", "RGB"];
export const COLOR_CALC = ["replace", "shadow", "half luminance", "half transparent", "gouraud", "(5: not used)", "gouraud + half luminance", "gouraud + half transparent"];
export const SPRITE_KINDS = ["normal", "scaled", "distorted"];

/** RGB 5:5:5 with bit 15 set (an RGB colour code for the VDP1). */
export const rgb15 = ([r, g, b]) => 0x8000 | (Math.round(b * 31 / 255) << 10) | (Math.round(g * 31 / 255) << 5) | Math.round(r * 31 / 255);

/** A new command of a kind, with sensible defaults. */
export function newCommand(kind) {
  const c = {
    kind, colorMode: 5, ccalc: 0, color: [255, 255, 255], bank: 0, srcAddr: 0x1000, width: 16, height: 16,
    flipH: false, flipV: false, zp: 0, mesh: false, ecd: true, spd: false, msb: false, hss: false, preclipOff: false, userClip: false, clipOutside: false,
    pts: { A: [40, 40], B: [120, 40], C: [120, 120], D: [40, 120] }, gouraud: [[16, 16, 16], [16, 16, 16], [16, 16, 16], [16, 16, 16]],
  };
  if (kind === "sysclip") c.pts.C = [319, 223];
  if (kind === "userclip") { c.pts.A = [0, 0]; c.pts.C = [319, 223]; }
  if (kind === "local") c.pts.A = [0, 0];
  if (kind === "line") c.pts.B = [200, 100];
  return c;
}

const s16 = (v) => v & 0xFFFF;

/** The 16 words of a command; gouraudAddr: the VRAM address of its gouraud table (or 0). */
export function commandWords(c, gouraudAddr = 0) {
  const w = new Array(16).fill(0);
  if (c.kind === "end") { w[0] = 0x8000; return w; }
  const k = VDP1_COMMANDS[c.kind];
  const sprite = SPRITE_KINDS.includes(c.kind);
  w[0] = k.comm | (sprite ? (c.flipV ? 0x20 : 0) | (c.flipH ? 0x10 : 0) : 0) | (c.kind === "scaled" ? (c.zp & 15) << 8 : 0);
  w[1] = 0;
  const drawing = ["normal", "scaled", "distorted", "polygon", "polyline", "line"].includes(c.kind);
  if (drawing) {
    const mode = sprite ? c.colorMode : 0;
    w[2] = (c.msb ? 0x8000 : 0) | (c.hss ? 0x1000 : 0) | (c.preclipOff ? 0x800 : 0) | (c.userClip ? 0x400 : 0) | (c.clipOutside ? 0x200 : 0) |
      (c.mesh ? 0x100 : 0) | (sprite && !c.ecd ? 0x80 : 0) | (sprite && c.spd ? 0x40 : 0) | (mode << 3) | (c.ccalc & 7);
    // sprites: the colour bank, or the LUT address / 8 (RGB sprites take their colours from the
    // character); polygons and lines: an RGB code (bit 15 set) or a colour bank code
    if (sprite) w[3] = c.colorMode === 5 ? 0 : c.colorMode === 1 ? (c.bank >> 3) & 0xFFFF : c.bank & 0xFFFF;
    else w[3] = c.useBank ? c.bank & 0x7FFF : rgb15(c.color);
    if (sprite) {
      w[4] = (c.srcAddr >> 3) & 0xFFFF;
      w[5] = (((c.width >> 3) & 63) << 8) | (c.height & 255);
    }
    if ((c.ccalc & 4) && gouraudAddr) w[14] = (gouraudAddr >> 3) & 0xFFFF;
  }
  const P = (n) => c.pts[n] || [0, 0];
  if (c.kind === "scaled" && c.zp) {
    // A: the zoom point, B: the size drawn
    w[6] = s16(P("A")[0]); w[7] = s16(P("A")[1]); w[8] = s16(P("B")[0]); w[9] = s16(P("B")[1]);
  } else {
    const slot = { A: 6, B: 8, C: 10, D: 12 };
    for (const n of k.points) { w[slot[n]] = s16(P(n)[0]); w[slot[n] + 1] = s16(P(n)[1]); }
  }
  return w;
}

/** A gouraud table entry: 4 words of 5-bit channels (16: unchanged). */
export const gouraudWords = (g) => g.map(([r, gg, b]) => ((b & 31) << 10) | ((gg & 31) << 5) | (r & 31));

/**
 * A whole table: the commands (an END is added if missing), then the gouraud tables of the
 * commands that use gouraud shading. Returns { words (all of it), commands, gouraudAt: [addr] }.
 */
export function commandTable(cmds, base = 0) {
  const list = cmds.length && cmds[cmds.length - 1].kind === "end" ? cmds : [...cmds, { kind: "end" }];
  const words = [];
  let g = base + list.length * 32;
  const gouraudAt = [];
  const tables = [];
  for (const c of list) {
    const uses = c.kind !== "end" && (c.ccalc & 4) && !["userclip", "sysclip", "local"].includes(c.kind);
    gouraudAt.push(uses ? g : 0);
    words.push(...commandWords(c, uses ? g : 0));
    if (uses) { tables.push(...gouraudWords(c.gouraud)); g += 8; }
  }
  return { words: [...words, ...tables], commands: list.length, gouraudAt, list };
}

/** Effective drawing coordinates of a command's corners (for the preview), with the local origin. */
export function commandCorners(c, origin = [0, 0]) {
  const P = (n) => [c.pts[n][0] + origin[0], c.pts[n][1] + origin[1]];
  switch (c.kind) {
    case "normal": { const [x, y] = P("A"); return [[x, y], [x + c.width - 1, y], [x + c.width - 1, y + c.height - 1], [x, y + c.height - 1]]; }
    case "scaled": {
      if (!c.zp) { const [x0, y0] = P("A"), [x1, y1] = P("C"); return [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]; }
      const [x, y] = P("A"), [w, h] = c.pts.B;
      const ox = [0, 0, 0, 0, 0, 0, 0.5, 1, 0, 0, 0.5, 1, 0, 0, 0.5, 1][c.zp] * w, oy = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0.5, 0.5, 0.5, 0, 1, 1, 1][c.zp] * h;
      return [[x - ox, y - oy], [x - ox + w, y - oy], [x - ox + w, y - oy + h], [x - ox, y - oy + h]];
    }
    case "distorted": case "polygon": case "polyline": return ["A", "B", "C", "D"].map(P);
    case "line": return ["A", "B"].map(P);
    default: return [];
  }
}
