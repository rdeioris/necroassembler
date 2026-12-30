// The Neo Geo's video (web/neogeo-view.js decodes it): the picture with the beam, cropped to what shows or
// whole; the sprites, outlined with their chains joined and as a table, a click choosing one; the fix map;
// the sprite tiles, a page at a time, and the fix tiles, in a palette chosen; both palette banks; and the
// video chip's registers under them. Hovering says what is under the pointer. The memories are read only on
// a full refresh and only those the open tab draws; while the program runs, only the picture follows it. "break on" offers the video breakpoints, this window's, kept in its layout.

import {
  NEOGEO, PIXELS, LINES, WIDTH, HEIGHT, LEFT, TOP, PALETTES, SPRITE_TILE, FIX_TILE, PALETTE_BANK,
  framePixel, frameRgba, paletteOf, rgb, spriteOf, spriteList, spriteHeight, chainsOf, onPicture, tileOf, spriteAt, spriteLine,
  spriteNibble, fixNibble, tilesRgba, fixCell, fixMapRgba, bankBase, lspcLines,
} from "../neogeo-view.js";
import { hex, breakMenuHtml, bindBreakMenu } from "../md-view.js";
import { esc } from "../m68k-view.js";

const OWNER = "neogeo-lspc";
const TABS = [["picture", "Picture"], ["sprites", "Sprites"], ["fixmap", "Fix map"], ["tiles", "Sprite tiles"], ["fix", "Fix tiles"], ["palettes", "Palettes"]];
/** Sprite tiles a page, and tiles a row of both kinds. */
const PAGE = 256, SPRITE_ROW = 32, FIX_ROW = 64;
/** The palettes: 8 a row, each 16 swatches; a bank is 32 rows, and the second is under the first. */
const SW = 6, SH = 6, GAP = 6, ROWS = PALETTES / 8;

export default {
  kind: "neogeo-lspc",
  title: "Video",
  multi: false,
  modes: ["neogeo"],
  mount(root, ctx) {
    root.classList.add("dbg-panel");
    root.innerHTML = `<div class="neo-view"><h3 class="tabs">${TABS.map(([id, name]) => `<button data-tab="${id}">${name}</button>`).join("")}</h3>`
      + `<div class="dbg-row neo-controls"><label class="t-check neo-whole" title="Every pixel of every line, the borders and the blanking too"><input type="checkbox" class="neo-all"> whole frame</label>`
      + `<label class="neo-pal">palette <input class="neo-palette" type="text" size="3" value="0" aria-label="Palette (hex)"></label>`
      + `<label class="neo-pages">from tile <input class="neo-first" type="text" size="6" value="0" aria-label="First tile (hex)"> <button class="neo-prev" title="The page before">◀</button><button class="neo-next" title="The next page">▶</button></label></div>`
      + `<canvas width="${WIDTH}" height="${HEIGHT}"></canvas><div class="neo-info t-dim"></div><ul class="neo-sprites"></ul><pre class="neo-lines"></pre>`
      + `<div class="dbg-row neo-break"><span class="t-dim">break on</span> ${breakMenuHtml(NEOGEO.videoBreakMenu)}</div></div>`;
    const $ = (sel) => root.querySelector(sel);
    const canvas = $("canvas"), g = canvas.getContext("2d"), info = $(".neo-info"), list = $(".neo-sprites");
    const all = $(".neo-all"), palInput = $(".neo-palette"), firstInput = $(".neo-first");
    const ImageDataOf = root.ownerDocument.defaultView.ImageData;
    const signal = ctx.signal, S = () => ctx.session();
    const apply = () => S()?.setExtraBreakpoints(menu.list(), OWNER);
    const menu = bindBreakMenu($(".neo-break"), NEOGEO.videoBreakMenu, ctx.state.breaks, apply, signal);

    let tab = TABS.some(([id]) => id === ctx.state.tab) ? ctx.state.tab : "picture";
    let chosen = ctx.state.sprite ?? null; // the sprite picked in the table
    all.checked = !!ctx.state.all;
    if (ctx.state.pal !== undefined) palInput.value = ctx.state.pal;
    if (ctx.state.first !== undefined) firstInput.value = ctx.state.first;
    const paletteNumber = () => Math.min((parseInt(palInput.value, 16) || 0) & 0xFFFF, tab === "fix" ? 15 : PALETTES - 1);
    const first = () => Math.max(0, parseInt(firstInput.value, 16) || 0);

    // the last full draw: its picture, what draws over it, and what hovering says
    let pic = null, image = null;
    const imageOf = (w, h) => (image?.width === w && image.height === h ? image : (image = new ImageDataOf(w, h)));
    function show(img, overlay, hover) {
      if (canvas.width !== img.width) canvas.width = img.width;
      if (canvas.height !== img.height) canvas.height = img.height;
      pic = { img, overlay, hover };
    }
    function paint(s) {
      if (!pic) return;
      g.putImageData(pic.img, 0, 0);
      pic.overlay?.(s);
    }

    function applyTab(name) {
      tab = name;
      for (const b of root.querySelectorAll("[data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
      $(".neo-whole").hidden = name !== "picture";
      $(".neo-pal").hidden = name !== "tiles" && name !== "fix";
      $(".neo-pages").hidden = name !== "tiles";
      list.hidden = name !== "sprites";
      info.textContent = "";
    }
    for (const b of root.querySelectorAll("[data-tab]")) b.addEventListener("click", () => { applyTab(b.dataset.tab); redraw(); }, { signal });
    for (const el of [all, palInput, firstInput]) el.addEventListener("change", () => redraw(), { signal });
    const turn = (by) => () => {
      firstInput.value = hex(Math.max(0, first() + by * PAGE), 1);
      redraw();
    };
    $(".neo-prev").addEventListener("click", turn(-1), { signal });
    $(".neo-next").addEventListener("click", turn(1), { signal });
    list.addEventListener("click", (e) => {
      const n = Number(e.target.closest("[data-sprite]")?.dataset.sprite);
      if (!n) return;
      chosen = chosen === n ? null : n;
      redraw();
    }, { signal });

    // canvas pixel under the pointer: the canvas keeps its aspect (object-fit: contain)
    canvas.addEventListener("mousemove", (e) => {
      if (!pic?.hover) return;
      const r = canvas.getBoundingClientRect(), k = Math.min(r.width / canvas.width, r.height / canvas.height);
      const x = Math.floor((e.clientX - r.left - (r.width - canvas.width * k) / 2) / k);
      const y = Math.floor((e.clientY - r.top - (r.height - canvas.height * k) / 2) / k);
      info.textContent = x >= 0 && y >= 0 && x < canvas.width && y < canvas.height ? pic.hover(x, y) : "";
    }, { signal });
    canvas.addEventListener("mouseleave", () => { info.textContent = ""; }, { signal });

    /** The colour's place in palette `n`: its index there, read back from the colour shown. */
    const colourIn = (palette, base, n, colour) => {
      const i = [...Array(15).keys()].map((k) => k + 1).filter((k) => ((palette[base + (n * 16 + k) * 2] << 8) | palette[base + (n * 16 + k) * 2 + 1]) === colour);
      return i.length ? ` colour ${i.join(" or ")}` : "";
    };

    function drawPicture(s, dbg, table) {
      const frame = dbg.memory(0, PIXELS * LINES * 4, "frame"), vram = dbg.memory(0, 0x11000, "vram");
      const palette = dbg.memory(0, PALETTE_BANK * 2, "palette"), lo = dbg.memory(0, 0x10000, "lo"), base = bankBase(s);
      const whole = !table && all.checked, [left, top, w, h] = whole ? [0, 0, PIXELS, LINES] : [LEFT, TOP, WIDTH, HEIGHT];
      const img = imageOf(w, h);
      frameRgba(frame, left, top, w, h, img.data);
      const sprites = table ? spriteList(vram) : [], chains = chainsOf(sprites.filter(onPicture));
      const pick = sprites.find((sp) => sp.n === chosen);
      const box = (o, colour) => {
        g.strokeStyle = colour;
        // a sprite past the bottom shows at the top again: the lines wrap at 512
        for (const y of [o.y, o.y - 512, o.y + 512]) g.strokeRect(o.x + 0.5, y + 0.5, o.w - 1, o.h - 1);
      };
      const overlay = (now) => {
        for (const c of chains) box(c, "#ff4fd8");
        if (pick) box({ ...pick, h: spriteHeight(pick) }, "#ffffff");
        const y = now.scanline - top, x = now.pixel - left;
        if (y < 0 || y >= h) return;
        g.fillStyle = "#7dff4f80";
        g.fillRect(0, y, w, 1);
        if (x >= 0 && x < w) { g.fillStyle = "#ffffff"; g.fillRect(x - 1, y - 1, 3, 3); }
      };
      show(img, overlay, (x, y) => {
        const p = framePixel(frame, left + x, top + y), px = left + x - LEFT, py = top + y - TOP;
        if (p.layer === "blank") return `(${px},${py}) blanked: line ${top + y}, pixel ${left + x}`;
        let from = "backdrop";
        if (p.layer === "sprite") {
          let sp = null;
          for (let n = 1; n <= p.n; n++) sp = spriteOf(vram, n, sp);
          const t = sp && spriteAt(vram, lo, sp, py);
          from = `sprite ${p.n}` + (t ? `${sp.chained ? ` (chained to ${sp.head})` : ""} tile ${t.k} = $${hex(t.tile, 5)} row ${t.row} palette $${hex(t.palette, 2)}${colourIn(palette, base, t.palette, p.colour)}` : " (VRAM has moved it since)");
        } else if (p.layer === "fix") {
          const c = fixCell(vram, p.n, (py + 16) >> 3);
          from = `fix column ${p.n} row ${(py + 16) >> 3} tile $${hex(c.tile, 3)} palette ${c.palette}${colourIn(palette, base, c.palette, p.colour)}`;
        }
        return `(${px},${py}) $${hex(p.colour, 4)}${p.shadow ? " darkened" : ""} · ${from}`;
      });
      if (!table) return;
      list.innerHTML = sprites.map((sp) => `<li data-sprite="${sp.n}" class="${[sp.n === chosen ? "on" : "", onPicture(sp) ? "" : "off"].join(" ").trim()}">${esc(spriteLine(sp, tileOf(vram, sp.n, 0)))}`
        + (sp.n === chosen ? Array.from({ length: Math.min(sp.tiles, 32) }, (_, k) => {
          const t = tileOf(vram, sp.n, k);
          return `\n  tile ${String(k).padStart(2)}: $${hex(t.tile, 5)} palette $${hex(t.palette, 2)}${t.hflip ? " H" : ""}${t.vflip ? " V" : ""}${t.animation ? ` animated ${t.animation}` : ""}`;
        }).join("") : "") + "</li>").join("") || `<li class="t-dim">no sprites with a height</li>`;
    }

    function drawFixMap(s, dbg) {
      const vram = dbg.memory(0, 0x11000, "vram"), palette = dbg.memory(0, PALETTE_BANK * 2, "palette"), srom = dbg.memory(0, 0x20000, "srom");
      const img = imageOf(WIDTH, 256);
      fixMapRgba(vram, srom, palette, bankBase(s), img.data);
      show(img, () => {
        // rows 0, 1, 30 and 31 are outside the picture
        g.fillStyle = "#00000090";
        g.fillRect(0, 0, WIDTH, 16);
        g.fillRect(0, 240, WIDTH, 16);
      }, (x, y) => {
        const e = fixCell(vram, x >> 3, y >> 3);
        return `column ${x >> 3} row ${y >> 3} at $${hex(e.at, 4)}: tile $${hex(e.tile, 3)} palette ${e.palette} colour ${fixNibble(srom, e.tile * FIX_TILE, x & 7, y & 7)}`;
      });
    }

    function drawTiles(s, dbg) {
      const fix = tab === "fix", size = fix ? 8 : 16, row = fix ? FIX_ROW : SPRITE_ROW, count = fix ? 4096 : PAGE, bytes = fix ? FIX_TILE : SPRITE_TILE;
      const from = fix ? 0 : first(), data = dbg.memory(from * bytes, count * bytes, fix ? "srom" : "crom");
      const pal = paletteOf(dbg.memory(0, PALETTE_BANK * 2, "palette"), bankBase(s), paletteNumber());
      const nibble = fix ? (n, x, y) => fixNibble(data, n * bytes, x, y) : (n, x, y) => spriteNibble(data, n * bytes, x, y);
      const img = imageOf(size * row, size * (count / row));
      tilesRgba(nibble, count, size, row, pal, img.data);
      const total = Math.floor((fix ? s.cart.s : s.cart.c) / bytes);
      show(img, null, (x, y) => {
        const n = Math.floor(y / size) * row + Math.floor(x / size);
        return `tile $${hex(from + n, fix ? 3 : 5)} of ${total.toLocaleString()} at $${hex((from + n) * bytes, 6)} · (${x % size},${y % size}) colour ${nibble(n, x % size, y % size)}`;
      });
    }

    function drawPalettes(s, dbg) {
      const m = dbg.memory(0, PALETTE_BANK * 2, "palette"), W = 8 * 16 * SW + 7 * GAP, bankH = ROWS * SH;
      const img = imageOf(W, bankH * 2 + GAP), d = img.data;
      d.fill(0);
      /** The colour at (x, y): its bank and its index there, or null between them. */
      const at = (x, y) => {
        const col = Math.floor(x / (16 * SW + GAP)), cx = Math.floor((x - col * (16 * SW + GAP)) / SW), bank = y >= bankH + GAP ? 1 : 0, yy = y - bank * (bankH + GAP);
        return cx > 15 || yy >= bankH ? null : { bank, i: (Math.floor(yy / SH) * 8 + col) * 16 + cx };
      };
      const word = (c) => (m[c.bank * PALETTE_BANK + c.i * 2] << 8) | m[c.bank * PALETTE_BANK + c.i * 2 + 1];
      for (let y = 0, o = 0; y < img.height; y++) {
        for (let x = 0; x < W; x++, o += 4) {
          const c = at(x, y);
          if (!c) continue;
          const v = rgb(word(c));
          d[o] = v[0]; d[o + 1] = v[1]; d[o + 2] = v[2]; d[o + 3] = 255;
        }
      }
      show(img, null, (x, y) => {
        const c = at(x, y);
        if (!c) return "";
        const v = word(c), what = c.i === 0xFFF ? " (the backdrop)" : c.i & 15 ? "" : " (transparent)";
        return `bank ${c.bank}${c.bank === (bankBase(s) ? 1 : 0) ? " (shown)" : ""} palette $${hex(c.i >> 4, 2)} colour ${c.i & 15}${what} at $${hex(0x400000 + c.i * 2, 6)}: $${hex(v, 4)} = ${rgb(v).join(", ")}`;
      });
    }

    let last = null;
    function draw(s, light) {
      const dbg = S()?.dbg;
      if (!s?.lspc || !dbg) return;
      last = s;
      if (root.offsetParent === null) return;
      if (!light || !pic || tab === "picture") {
        if (tab === "picture" || tab === "sprites") drawPicture(s, dbg, tab === "sprites");
        else if (tab === "fixmap") drawFixMap(s, dbg);
        else if (tab === "palettes") drawPalettes(s, dbg);
        else drawTiles(s, dbg);
      }
      paint(s);
      $(".neo-lines").textContent = lspcLines(s).join("\n");
    }
    const redraw = () => draw(S()?.state ?? last, false);
    ctx.on("refresh", ({ s, light }) => draw(s, light));
    applyTab(tab);
    apply();
    redraw();
    return {
      unmount() { S()?.setExtraBreakpoints([], OWNER); },
      resized: redraw,
      state: () => ({ tab, all: all.checked, pal: palInput.value, first: firstInput.value, sprite: chosen, breaks: menu.breaks() }),
    };
  },
};
