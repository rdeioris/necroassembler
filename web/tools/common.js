// Tools for any target: binary to data, the memory map, the cycle counter, the table generator and
// the font builder. The work is in common/*.js (no DOM, tested under node); this module builds the
// windows.
import { register, syntax, labelFrom } from "./core.js";
import { h, field, row, section, button, select, number, slider, checkbox, text, fileButton, dropTarget, codeOutput, split, readBytes } from "./ui.js";
import { loadImage } from "./image.js";
import { TILE_FORMATS } from "./tiles.js";
import { memoryMap, atOffset } from "./common/memmap.js";
import { countCycles, frameBudget, defaultBudgetFor, cyclesCpuFor, CYCLE_CPUS } from "./common/cycles.js";
import { tableValues, tableSource, TABLE_PRESETS, NOTE_FORMULAS, noteNameOf, rangeOf } from "./common/tables.js";
import { defaultFont, defaultGlyph, blankGlyph, glyphRows, fontSource, fontTiles, glyphsFromImage, shiftGlyph, flipGlyph, invertGlyph, boldGlyph, resizeGlyph } from "./common/font.js";

const GROUP = "Any target";
const WARN = "var(--warn)";
const COLORS = { code: "#6fcf5f", data: "#4fa3e0", fill: "#9a8a5a", header: "#c07ad8", padding: "#2c2c2c", ram: "#e0a040", empty: "#555" };

const table = (...rows) => h("table", { style: { borderCollapse: "collapse", fontSize: "12px", width: "100%" } }, ...rows);
const th = (...cells) => h("tr", {}, ...cells.map((c) => h("th", { style: { textAlign: "left", color: "var(--dim)", fontWeight: "normal", padding: "2px 8px", position: "sticky", top: "0", background: "var(--bg)" } }, c)));
const td = (content, style = {}) => h("td", { style: { padding: "1px 8px", whiteSpace: "pre", ...style } }, content);
const swatch = (color) => h("span", { style: { display: "inline-block", width: "10px", height: "10px", background: color, marginRight: "4px", verticalAlign: "middle" } });
const plural = (n, w) => `${n.toLocaleString()} ${w}${n === 1 ? "" : "s"}`;

// ---------------------------------------------------------------------------- binary to data

// Any file -> a data table in the target's syntax, or a project file for .incbin.
register({
  id: "bin2data",
  name: "Binary to data",
  group: GROUP,
  description: "Any file as .db/.dw/.dd rows, or as a project file for .incbin",
  targets: "*",
  open(ctx, root) {
    const st = { bytes: new Uint8Array(0), name: "data.bin", label: "data", size: 1, perLine: 16, from: 0, length: 0 };
    const s = syntax(ctx.target);
    const values = () => {
      const b = st.bytes.subarray(st.from, st.length ? st.from + st.length : undefined);
      if (st.size === 1) return Array.from(b);
      const out = [];
      for (let i = 0; i + st.size <= b.length; i += st.size) {
        let v = 0;
        for (let k = 0; k < st.size; k++) v |= b[i + k] << (8 * (s.bigEndian ? st.size - 1 - k : k));
        out.push(v >>> 0);
      }
      return out;
    };
    const out = codeOutput(ctx, () => s.table(st.label, values(), { size: st.size, perLine: st.perLine, title: `${st.name}: ${st.bytes.length} bytes` }));
    const info = h("div", { class: "t-dim" }, "Drop a file here or choose one.");
    const load = async (f) => {
      st.bytes = await readBytes(f); st.name = f.name; st.label = labelFrom(f.name);
      label.value = st.label;
      info.textContent = `${f.name}: ${st.bytes.length} bytes`;
      out.refresh();
    };
    const label = text(st.label, (v) => { st.label = v; out.refresh(); });
    const asFile = button("Add as project file + .incbin", () => {
      if (!st.bytes.length) { ctx.toast("Choose a file first"); return; }
      ctx.addFile(st.name, st.bytes);
      ctx.insert(syntax(ctx.target).incbin(st.label, st.name));
      ctx.toast(`${st.name} added to the project`);
    });
    const left = h("div", {},
      row(fileButton("Choose a file…", "*/*", load), asFile),
      info,
      field("Label", label),
      field("Values", select([[1, "bytes"], [2, "16-bit"], [4, "32-bit"]], 1, (v) => { st.size = Number(v); out.refresh(); })),
      field("Per line", number(16, { min: 1, max: 64, oninput: (v) => { st.perLine = v; out.refresh(); } })),
      field("From offset", number(0, { min: 0, oninput: (v) => { st.from = v; out.refresh(); } })),
      field("Length (0: all)", number(0, { min: 0, oninput: (v) => { st.length = v; out.refresh(); } })),
    );
    root.append(dropTarget(split(left, out), load));
  },
});

// ------------------------------------------------------------------------------- memory map

// The last map that assembled, kept so the window still shows something while the source is broken.
let lastMap = null;

register({
  id: "memmap",
  name: "Memory map",
  group: GROUP,
  description: "Where code and data landed in the output file and the address space, label sizes and free space",
  targets: "*",
  open(ctx, root) {
    const s = syntax(ctx.target);
    const st = { sort: "address", filter: "", selected: null, locals: true };
    const status = h("div");
    const body = h("div");
    const detail = h("div");
    const hex = (n, d = 4) => (n < 0 ? "-" : s.hex(n, n > 0xFFFFFF ? 8 : n > 0xFFFF ? 6 : d));
    let current = null;

    const addr = (map, space, a) => (map.spaces ? `${space}:` : "") + hex(a);

    const showDetail = (map, l) => {
      st.selected = l ? l.name : null;
      if (!l) { detail.replaceChildren(); return; }
      const lines = (l.file === "main.s" ? ctx.source() : typeof ctx.files.get?.(l.file) === "string" ? ctx.files.get(l.file) : "").split("\n");
      // the source of the label's region: from the label's line through the last line inside it
      let last = l.line || 0;
      for (const e of map.entries) if (e.file === l.file && e.space === l.space && e.address >= l.address && e.address < l.address + l.size) last = Math.max(last, e.line);
      const from = Math.max(1, (l.line || 1) - 1), to = Math.min(lines.length, Math.max(from, last), from + 40);
      const code = lines.slice(from - 1, to).map((t, i) => `${String(from + i).padStart(5)}  ${t}`).join("\n");
      detail.replaceChildren(section(`${l.name}`,
        h("div", {}, `${map.spaces ? map.spaces[l.space].name + ", " : ""}address ${hex(l.address)}, ${l.offset >= 0 ? `file offset ${hex(l.offset, 6)}, ` : "no bytes in the file, "}${plural(l.size, "byte")} (${l.kind})`),
        l.size ? h("div", { class: "t-dim" }, `code ${l.code}, data ${l.data}, fill ${l.fill}`) : null,
        l.line ? h("pre", { class: "t-code" }, `${l.file}:\n${code}${to - from >= 40 ? "\n…" : ""}`) : null));
      draw();
    };

    const fileBar = (map) => {
      const W = 1000, H = 26;
      const c = h("canvas", { width: W, height: H, style: { width: "100%", height: `${H}px`, cursor: "pointer", border: "1px solid var(--line)" } });
      const g = c.getContext("2d");
      g.fillStyle = COLORS.padding; g.fillRect(0, 0, W, H);
      const size = Math.max(1, map.size);
      for (const e of map.entries) {
        g.fillStyle = COLORS[e.kind] || COLORS.data;
        const x = Math.floor(e.foff / size * W), w = Math.max(1, Math.ceil(e.length / size * W));
        g.fillRect(x, 0, w, H);
      }
      const sel = map.labels.find((l) => l.name === st.selected);
      if (sel && sel.offset >= 0) {
        g.strokeStyle = "#fff"; g.lineWidth = 2;
        g.strokeRect(Math.floor(sel.offset / size * W) + 1, 1, Math.max(2, Math.ceil(sel.size / size * W)) - 2, H - 2);
      }
      c.addEventListener("click", (ev) => {
        const r = c.getBoundingClientRect();
        const off = Math.floor((ev.clientX - r.left) / r.width * map.size);
        const hit = atOffset(map, off);
        if (hit && hit.label) showDetail(map, hit.label);
        else if (hit && hit.padding) ctx.toast(`Padding: offset ${hex(hit.padding.from, 6)}-${hex(hit.padding.to - 1, 6)}, ${plural(hit.padding.to - hit.padding.from, "byte")}${hit.padding.fill !== null ? ` of ${hex(hit.padding.fill, 2)}` : ""}`);
        else if (hit && hit.entry) ctx.toast(`${hit.entry.file}:${hit.entry.line}  ${hit.entry.text.trim()}`);
      });
      return c;
    };

    const kindBar = (parts, total, width = 160) => h("span", { style: { display: "inline-flex", width: `${width}px`, height: "9px", background: COLORS.padding, verticalAlign: "middle" } },
      ...parts.filter(([, n]) => n > 0).map(([k, n]) => h("span", { title: `${k}: ${n}`, style: { width: `${(n / Math.max(1, total)) * 100}%`, background: COLORS[k] } })));

    function draw() {
      const map = current;
      if (!map) { body.replaceChildren(); return; }
      const t = map.totals;
      const summary = h("div", { class: "t-row" },
        h("span", {}, `Output: ${plural(map.size, "byte")}`),
        ...[["code", t.code], ["data", t.data], ["fill", t.fill], ["header", t.header], ["padding", t.padding], ["ram", t.reserved]]
          .filter(([k, n]) => n || k === "code" || k === "data")
          .map(([k, n]) => h("span", { style: { marginLeft: "12px" } }, swatch(COLORS[k]), `${k === "ram" ? "reserved RAM" : k} ${n.toLocaleString()} (${map.size && k !== "ram" ? ((n / map.size) * 100).toFixed(1) : "-"}%)`)));

      // address space: segments and the gaps between them
      const segRows = [];
      map.segments.forEach((sg, i) => {
        const gap = map.gaps.find((g) => g.after === sg);
        if (gap) segRows.push(h("tr", {}, td(""), td(`free: ${hex(gap.from)}-${hex(gap.to - 1)}`, { color: "var(--dim)" }), td(plural(gap.to - gap.from, "byte"), { color: "var(--dim)" }), td(""), td("")));
        segRows.push(h("tr", {},
          td(map.spaces ? map.spaces[sg.space].name : String(i + 1)),
          td(`${hex(sg.start)}-${hex(sg.end - 1)}`),
          td(plural(sg.size, "byte")),
          td(sg.reserved ? "reserved (no bytes in the file)" : `file ${hex(sg.offStart, 6)}-${hex(sg.offEnd - 1, 6)}`),
          td(sg.reserved ? kindBar([["ram", sg.size]], sg.size) : kindBar([["code", sg.code], ["data", sg.data], ["fill", sg.fill], ["header", sg.header]], sg.size))));
      });

      // labels
      const f = st.filter.toLowerCase();
      let labels = map.labels.filter((l) => (st.locals || !l.local) && (!f || l.name.toLowerCase().includes(f)));
      if (st.sort === "size") labels = labels.slice().sort((a, b) => b.size - a.size);
      if (st.sort === "name") labels = labels.slice().sort((a, b) => a.name.localeCompare(b.name));
      const biggest = Math.max(1, ...labels.map((l) => l.size));
      const labelRows = labels.slice(0, 2000).map((l) => {
        const tr = h("tr", { style: { cursor: "pointer", background: l.name === st.selected ? "#1d2a19" : "" }, onclick: () => showDetail(map, l) },
          td((l.local ? "  " : "") + l.name),
          td(addr(map, l.space, l.address)),
          td(l.offset >= 0 ? hex(l.offset, 6) : "-"),
          td(l.size.toLocaleString(), { textAlign: "right" }),
          td(h("span", {}, swatch(COLORS[l.kind] || COLORS.data), l.kind)),
          td(h("span", { style: { display: "inline-block", height: "8px", width: `${Math.max(1, (l.size / biggest) * 160)}px`, background: COLORS[l.kind] || COLORS.data } })));
        return tr;
      });

      const pads = map.padding.slice().sort((a, b) => (b.to - b.from) - (a.to - a.from)).slice(0, 12);
      body.replaceChildren(
        summary,
        h("div", { class: "t-dim" }, "The output file, offset 0 on the left. Click to find what is there."),
        fileBar(map),
        section("Address space",
          h("div", { class: "t-scroll", style: { maxHeight: "28vh" } }, table(th(map.spaces ? (map.spaces[0].type === "rom" ? "ROM" : "Hunk") : "#", "Addresses", "Size", "In the file", "Code / data / fill"), ...segRows))),
        section(`Labels (${labels.length})`,
          row(field("Sort by", select([["address", "address"], ["size", "size (largest first)"], ["name", "name"]], st.sort, (v) => { st.sort = v; draw(); })),
            text(st.filter, (v) => { st.filter = v; drawSoon(); }, { placeholder: "filter" }),
            checkbox(st.locals, (v) => { st.locals = v; draw(); }, "local labels")),
          h("div", { class: "t-dim" }, "A label's size runs to the next label (local labels to the next label of any kind; global ones to the next global label) or the end of its segment."),
          h("div", { class: "t-scroll", style: { maxHeight: "40vh" } }, table(th("Label", "Address", "File offset", "Bytes", "Holds", ""), ...labelRows))),
        pads.length ? section("Padding and other bytes no source line wrote",
          table(th("File offsets", "Size", "Filled with"), ...pads.map((p) => h("tr", {}, td(`${hex(p.from, 6)}-${hex(p.to - 1, 6)}`), td(plural(p.to - p.from, "byte")), td(p.fill === null ? "mixed (header, checksum…)" : hex(p.fill, 2)))))) : null,
      );
    }
    let timer = 0;
    const drawSoon = () => { clearTimeout(timer); timer = setTimeout(draw, 150); };

    const refresh = () => {
      let r = null;
      try { r = ctx.assemble(); } catch (e) { r = { ok: false, diagnostics: [{ text: String(e.message || e) }] }; }
      if (r && r.ok) {
        const sources = { "main.s": ctx.source() };
        for (const [k, v] of ctx.files || []) if (typeof v === "string") sources[k] = v;
        current = memoryMap(r, sources, ctx.target);
        lastMap = { target: ctx.target, map: current };
        status.replaceChildren();
      } else {
        const diags = (r && r.diagnostics) || [];
        current = lastMap && lastMap.target === ctx.target ? lastMap.map : null;
        status.replaceChildren(h("div", { style: { color: WARN } },
          `The source does not assemble (${plural(diags.length, "error")}).${current ? " Showing the last map that did." : " Fix it to see the map."}`),
        ...diags.slice(0, 6).map((d) => h("div", { class: "t-dim" }, d.text)));
      }
      draw();
      if (st.selected && current) { const l = current.labels.find((x) => x.name === st.selected); if (l) showDetail(current, l); else showDetail(current, null); }
    };
    root.append(
      row(button("Reassemble", refresh, true), h("span", { class: "t-dim" }, "Colours:"),
        ...["code", "data", "fill", "header", "padding", "ram"].map((k) => h("span", { class: "t-dim" }, swatch(COLORS[k]), k === "ram" ? "reserved" : k))),
      status, split(body, detail));
    // split() puts the first column narrow: the map wants the room, so widen it
    root.lastChild.style.gridTemplateColumns = "minmax(0, 3fr) minmax(260px, 2fr)";
    refresh();
    return () => clearTimeout(timer);
  },
});

// ---------------------------------------------------------------------------- cycle counter

register({
  id: "cycles",
  name: "Cycle counter",
  group: GROUP,
  description: "Cycles of the selected lines (6502, 65C816, Z80, Game Boy, SPC700, 68000, 8086) against the frame budget",
  targets: "*",
  open(ctx, root) {
    const cpu0 = cyclesCpuFor(ctx.cpu);
    const st = {
      cpu: cpu0 || "6502", m16: false, x16: false, dpAligned: true, emulation: false, cpu8088: false,
      budget: defaultBudgetFor(cpu0 || "6502", ctx.console), speed: 8, mhz: 4.77, repeat: 1,
    };
    const area = h("textarea", { class: "t-code", rows: 14, spellcheck: false, wrap: "off", style: { width: "100%", boxSizing: "border-box", color: "var(--bone)", font: "inherit", fontSize: "12px", resize: "vertical" } });
    area.value = ctx.selection();
    area.placeholder = "Select lines in the editor and press \"Use the selection\", or paste code here.";
    area.addEventListener("input", () => compute());
    const opts = h("div");
    const out = h("div");
    const budgetBox = h("div");
    let result = null;           // the assembler result, for lengths and symbols

    const reassemble = () => { try { result = ctx.assemble(); } catch { result = null; } };

    // the assembled length of each line of the text, when the text is part of the source
    const listingFor = (txt) => {
      const info = { lengths: [], symbols: {}, base: 0, note: "" };
      if (!result || !result.ok) { info.note = "The source does not assemble: operand sizes are worked out from the text, and labels' values are unknown."; return info; }
      info.symbols = result.symbols;
      const src = ctx.source();
      const at = txt.trim() ? src.indexOf(txt) : -1;
      if (at < 0) { info.note = "This text is not in the source as it is: sizes are worked out from the operands."; return info; }
      const base = src.slice(0, at).split("\n").length;        // 1-based line of the text's first line
      info.base = base;
      const n = txt.split("\n").length;
      const per = new Map();
      for (const e of result.listing) {
        if (e.file !== "main.s" || e.line < base || e.line >= base + n) continue;
        const k = e.line - base;
        per.set(k, per.has(k) ? -1 : e.length);                  // a line assembled more than once (macros, .repeat): unknown
      }
      for (const [k, v] of per) if (v > 0) info.lengths[k] = v;
      return info;
    };

    const drawOpts = () => {
      const items = [field("CPU", select(Object.entries(CYCLE_CPUS).map(([k, v]) => [k, v.name]), st.cpu, (v) => { st.cpu = v; st.budget = defaultBudgetFor(v, ctx.console && cyclesCpuFor(ctx.cpu) === v ? ctx.console : null); drawOpts(); compute(); }))];
      if (st.cpu === "65816") {
        items.push(
          field("Accumulator (m)", select([["8", "8-bit (m=1)"], ["16", "16-bit (m=0)"]], st.m16 ? "16" : "8", (v) => { st.m16 = v === "16"; compute(); })),
          field("Index X/Y (x)", select([["8", "8-bit (x=1)"], ["16", "16-bit (x=0)"]], st.x16 ? "16" : "8", (v) => { st.x16 = v === "16"; compute(); })),
          field("Direct page", checkbox(st.dpAligned, (v) => { st.dpAligned = v; compute(); }, "low byte of D is 0")),
          field("Mode", checkbox(st.emulation, (v) => { st.emulation = v; compute(); }, "emulation mode (e=1)")),
          h("div", { class: "t-dim" }, "These are the widths at the first line; rep / sep with a constant and .a8 / .a16 / .i8 / .i16 change them from there, and an immediate's assembled size wins."));
      }
      if (st.cpu === "8086") items.push(field("Bus", checkbox(st.cpu8088, (v) => { st.cpu8088 = v; compute(); }, "8088 (8-bit bus: +4 a word transfer)")));
      if (st.cpu === "68000") items.push(h("div", { class: "t-dim" }, "Motorola's figures with no wait states. MULU/MULS/DIVU/DIVS and shifts by a register are ranges."));
      items.push(field("Repeat", number(st.repeat, { min: 1, max: 100000, oninput: (v) => { st.repeat = Math.max(1, v | 0); compute(); } }), h("span", { class: "t-dim" }, "times (a loop body)")));
      opts.replaceChildren(...items);
    };

    const fmtRange = (a, b) => (a === b ? a.toLocaleString() : `${a.toLocaleString()}-${b.toLocaleString()}`);

    function compute() {
      const txt = area.value;
      const info = listingFor(txt);
      let r;
      try {
        r = countCycles(txt, st.cpu, { m16: st.m16, x16: st.x16, dpAligned: st.dpAligned, emulation: st.emulation, cpu8088: st.cpu8088, lengths: info.lengths, symbols: info.symbols });
      } catch (e) { out.replaceChildren(h("div", { style: { color: WARN } }, String(e.message || e))); return; }
      const unit = r.unit;
      const rows = r.rows.filter((x) => x.kind !== "blank").map((x) => h("tr", { style: { color: x.kind === "unknown" ? WARN : x.kind === "skip" ? "var(--dim)" : "" } },
        td(String(info.base ? info.base + x.n - 1 : x.n), { color: "var(--dim)", textAlign: "right" }),
        td(x.text.replace(/\t/g, "    ").slice(0, 70)),
        td(x.kind === "ins" ? fmtRange(x.min, x.max) : x.kind === "unknown" ? "?" : "", { textAlign: "right" }),
        td(x.kind === "ins" && r.scale > 1 ? fmtRange(x.min * r.scale, x.max * r.scale) : "", { textAlign: "right", color: "var(--dim)" }),
        td(x.note, { color: x.kind === "unknown" ? WARN : "var(--dim)", whiteSpace: "normal" })));
      const k = st.repeat;
      const min = r.min * k, max = r.max * k;
      const total = h("div", { style: { margin: "6px 0", fontSize: "14px" } },
        `Total: ${fmtRange(min, max)} ${unit}`,
        r.scale > 1 ? ` = ${fmtRange(min * r.scale, max * r.scale)} ${r.scaleUnit}` : "",
        k > 1 ? h("span", { class: "t-dim" }, `  (${fmtRange(r.min, r.max)} × ${k})`) : "",
        h("span", { class: "t-dim" }, `  ${plural(r.count, "instruction")}`),
        ...r.extra.map((e) => h("div", { class: "t-dim" }, e)),
        r.unknown ? h("div", { style: { color: WARN } }, `${plural(r.unknown, "line")} not counted: no timing known (macros, other CPUs' instructions, typos).`) : null);
      out.replaceChildren(
        info.note ? h("div", { class: "t-dim", style: { color: WARN } }, info.note) : null,
        total,
        h("div", { class: "t-scroll", style: { maxHeight: "46vh" } },
          table(th("Line", "Source", unit, r.scale > 1 ? r.scaleUnit : "", "Notes"), ...rows)));
      drawBudget(min, max);
    }

    function drawBudget(min, max) {
      const keys = ["nes", "snes", "sms", "gameboy", "genesis", "neogeo", "amiga", "dos", "spc700"];
      const names = { nes: "NES", snes: "Super Nintendo", sms: "Master System", gameboy: "Game Boy", genesis: "Mega Drive", neogeo: "Neo Geo", amiga: "Amiga", dos: "MS-DOS PC", spc700: "SPC700 sound CPU" };
      const b = st.budget ? frameBudget(st.budget, { speed: st.speed, mhz: st.mhz }) : null;
      const controls = [field("Budget for", select([["", "(none)"], ...keys.map((k2) => [k2, names[k2]])], st.budget || "", (v) => { st.budget = v || null; drawBudget(min, max); }))];
      if (st.budget === "snes") controls.push(field("Memory speed", select([[6, "6 master clocks (FastROM, registers)"], [8, "8 (SlowROM, WRAM)"], [12, "12 (joypad registers)"]], st.speed, (v) => { st.speed = Number(v); drawBudget(min, max); })));
      if (st.budget === "dos") controls.push(field("CPU clock (MHz)", number(st.mhz, { min: 1, max: 100, step: 0.01, oninput: (v) => { st.mhz = v || 4.77; drawBudget(min, max); } })));
      if (!b) { budgetBox.replaceChildren(section("Frame budget", ...controls)); return; }
      const mismatch = b.unit !== CYCLE_CPUS[st.cpu].unit ? h("div", { style: { color: WARN } }, `This budget is in ${b.unit}, the counts in ${CYCLE_CPUS[st.cpu].unit}: pick the budget of this CPU's console.`) : null;
      const pct = (x, of) => `${((x / of) * 100).toFixed(x / of < 0.1 ? 2 : 1)}%`;
      budgetBox.replaceChildren(section(`Frame budget: ${b.name}`, ...controls, mismatch,
        table(th("", `${b.unit}`, "Used", "Fits"), ...b.rows.map((x) => h("tr", {},
          td(x.label), td(Math.round(x.cycles).toLocaleString(), { textAlign: "right" }),
          td(max ? (min === max ? pct(max, x.cycles) : `${pct(min, x.cycles)}-${pct(max, x.cycles)}`) : "-", { textAlign: "right", color: max > x.cycles ? WARN : "" }),
          td(max ? `${Math.floor(x.cycles / max).toLocaleString()}×` : "-", { textAlign: "right" })))),
        b.notes ? h("div", { class: "t-dim" }, b.notes) : null));
    }

    const useSel = () => { const t = ctx.selection(); if (!t) { ctx.toast("Nothing is selected in the editor"); return; } area.value = t; reassemble(); compute(); };
    const left = h("div", {},
      row(button("Use the selection", useSel, true), button("Whole source", () => { area.value = ctx.source(); reassemble(); compute(); }), button("Reassemble", () => { reassemble(); compute(); })),
      area, opts, budgetBox,
      cpu0 ? null : h("div", { class: "t-dim" }, `There is no cycle table for this target's CPU (${ctx.cpu || "none"}); pick one of the CPUs above.`));
    root.append(split(left, out));
    root.lastChild.style.gridTemplateColumns = "minmax(320px, 2fr) minmax(0, 3fr)";
    reassemble();
    drawOpts();
    compute();
  },
});

// --------------------------------------------------------------------------- table generator

function plot(canvas, values, size, signed, raw) {
  const W = canvas.width, H = canvas.height, g = canvas.getContext("2d");
  g.fillStyle = "#101010"; g.fillRect(0, 0, W, H);
  if (!values.length) return;
  const [lo, hi] = rangeOf(size, signed);
  let vmin = Math.min(...values), vmax = Math.max(...values);
  if (vmin === vmax) { vmin -= 1; vmax += 1; }
  const pad = (vmax - vmin) * 0.08;
  const y0 = vmin - pad, y1 = vmax + pad;
  const Y = (v) => H - ((v - y0) / (y1 - y0)) * H;
  const X = (i) => (values.length === 1 ? W / 2 : (i / (values.length - 1)) * (W - 8) + 4);
  g.strokeStyle = "#333"; g.lineWidth = 1; g.setLineDash([4, 4]);
  for (const v of [lo, hi, 0]) if (v >= y0 && v <= y1) { g.beginPath(); g.moveTo(0, Y(v) + 0.5); g.lineTo(W, Y(v) + 0.5); g.stroke(); }
  g.setLineDash([]);
  g.fillStyle = "#888"; g.font = "11px monospace";
  g.fillText(String(vmax), 4, 12); g.fillText(String(vmin), 4, H - 4);
  if (values.length <= 96) {
    const bw = Math.max(1, (W - 8) / values.length - 1);
    values.forEach((v, i) => {
      const clipped = raw && Number.isFinite(raw[i]) && Math.round(raw[i]) !== v;
      g.fillStyle = clipped ? "#e06050" : COLORS.code;
      const x = 4 + (i * (W - 8)) / values.length, ya = Y(Math.max(Math.min(0, vmax), vmin > 0 ? vmin : 0)), yb = Y(v);
      g.fillRect(x, Math.min(ya, yb), bw, Math.max(1, Math.abs(yb - ya)));
    });
  } else {
    g.strokeStyle = COLORS.code; g.lineWidth = 1.5; g.beginPath();
    values.forEach((v, i) => (i ? g.lineTo(X(i), Y(v)) : g.moveTo(X(i), Y(v))));
    g.stroke();
  }
}

register({
  id: "tablegen",
  name: "Table generator",
  group: GROUP,
  description: "Sine, reciprocal, squares, curves, ramps and note-period tables from a formula",
  targets: "*",
  open(ctx, root) {
    const st = { preset: "sine", label: "sine_table", hex: true, perLine: 0, round: "round", first: 33, a4: 440, chip: "nes_pulse" };
    const applyPreset = (k) => {
      const p = TABLE_PRESETS[k];
      Object.assign(st, { preset: k, expr: p.expr, vars: { ...p.vars }, length: p.length, size: p.size, signed: p.signed, round: p.round || "round", label: k === "notes" ? "note_table" : `${k}_table` });
      if (k === "notes") applyChip(st.chip);
    };
    const applyChip = (k) => {
      const f = NOTE_FORMULAS[k];
      Object.assign(st, { chip: k, expr: f.expr, vars: { ...f.vars }, first: f.first, size: f.max > 0xFF ? 2 : 1, signed: false });
    };
    applyPreset("sine");

    const err = h("div", { style: { color: WARN, minHeight: "1.2em" } });
    const stats = h("div", { class: "t-dim" });
    const canvas = h("canvas", { width: 640, height: 200, style: { width: "100%", maxWidth: "640px", border: "1px solid var(--line)" } });
    let last = { values: [], raw: [] };
    const compute = () => {
      try {
        last = tableValues({ expr: st.expr, length: Math.max(1, Math.min(65536, st.length | 0)), vars: st.vars, size: st.size, signed: st.signed, round: st.round, note: st.preset === "notes" ? { first: st.first, a4: st.a4 } : null });
        err.textContent = "";
      } catch (e) { err.textContent = String(e.message || e); last = { values: [], raw: [], clipped: 0, bad: 0 }; }
      return last;
    };
    const title = () => {
      const p = TABLE_PRESETS[st.preset];
      const vars = Object.entries(st.vars).map(([k, v]) => `${k}=${v}`).join(", ");
      const notes = st.preset === "notes" ? `, notes ${noteNameOf(st.first)}-${noteNameOf(st.first + st.length - 1)} (A4 = ${st.a4} Hz)` : "";
      return `${p.name}: ${st.expr}${vars ? ` (${vars})` : ""}, n = 0..${st.length - 1}${notes}`;
    };
    const out = codeOutput(ctx, () => tableSource(ctx.target, { label: st.label, values: last.values, size: st.size, hex: st.hex, perLine: st.perLine, title: title() }));
    const refresh = () => {
      compute();
      plot(canvas, last.values, st.size, st.signed, last.raw);
      const v = last.values;
      stats.replaceChildren(
        v.length ? `${v.length} values, ${v.length * st.size} bytes, from ${Math.min(...v)} to ${Math.max(...v)}` : "",
        last.clipped ? h("span", { style: { color: WARN } }, `  ${last.clipped} clamped to the ${st.signed ? "signed" : "unsigned"} ${st.size * 8}-bit range (red)`) : "",
        last.bad ? h("span", { style: { color: WARN } }, `  ${last.bad} not a number (division by zero?)`) : "");
      out.refresh();
    };

    const varsBox = h("div");
    const exprIn = text(st.expr, (v) => { st.expr = v; refresh(); }, { style: { width: "100%" }, spellcheck: false });
    const labelIn = text(st.label, (v) => { st.label = v || "table"; out.refresh(); });
    const lengthIn = number(st.length, { min: 1, max: 65536, oninput: (v) => { st.length = v; drawNotes(); refresh(); } });
    const sizeIn = select([[1, "8-bit"], [2, "16-bit"], [4, "32-bit"]], st.size, (v) => { st.size = Number(v); refresh(); });
    const signedIn = h("input", { type: "checkbox", checked: st.signed });
    signedIn.addEventListener("change", () => { st.signed = signedIn.checked; refresh(); });
    const roundIn = select(["round", "floor", "ceil", "trunc"], st.round, (v) => { st.round = v; refresh(); });
    const notesBox = h("div");

    function drawVars() {
      varsBox.replaceChildren(...Object.keys(st.vars).map((k) => field(k, number(st.vars[k], { step: "any", oninput: (v) => { st.vars[k] = Number.isFinite(v) ? v : 0; refresh(); } }))));
    }
    function drawNotes() {
      if (st.preset !== "notes") { notesBox.replaceChildren(); return; }
      const name = h("span", { class: "t-dim" }, `${noteNameOf(st.first)} to ${noteNameOf(st.first + Math.max(1, st.length) - 1)}`);
      notesBox.replaceChildren(section("Notes",
        field("Sound chip", select(Object.entries(NOTE_FORMULAS).map(([k, f]) => [k, f.name]), st.chip, (v) => { applyChip(v); syncInputs(); drawVars(); drawNotes(); refresh(); })),
        field("First note (MIDI)", number(st.first, { min: 0, max: 127, oninput: (v) => { st.first = v | 0; drawNotes(); refresh(); } }), name),
        field("A4 (Hz)", number(st.a4, { min: 100, max: 1000, step: "any", oninput: (v) => { st.a4 = v || 440; refresh(); } })),
        h("div", { class: "t-dim" }, "In the formula: f is the note's frequency in Hz, note its MIDI number (A4 = 69), oct its octave, semi 0-11 within it."),
        NOTE_FORMULAS[st.chip] && NOTE_FORMULAS[st.chip].max ? h("div", { class: "t-dim" }, `The register takes values up to ${NOTE_FORMULAS[st.chip].max}: notes out of range are clamped to the table size only, so check the plot.`) : null));
    }
    const syncInputs = () => { exprIn.value = st.expr; labelIn.value = st.label; lengthIn.value = String(st.length); sizeIn.value = String(st.size); signedIn.checked = st.signed; roundIn.value = st.round; };

    const left = h("div", {},
      field("Table", select(Object.entries(TABLE_PRESETS).map(([k, p]) => [k, p.name]), st.preset, (v) => { applyPreset(v); syncInputs(); drawVars(); drawNotes(); refresh(); })),
      notesBox,
      section("Formula of n (0 … N-1)", exprIn, err, varsBox,
        h("div", { class: "t-dim" }, "+ - * / % ^, comparisons, a ? b : c, pi, e and sin cos tan asin acos atan atan2 sqrt abs floor ceil round trunc exp log log2 log10 pow min max clamp frac mod lerp. Variables: n, N and the ones above.")),
      section("Values",
        field("Length (N)", lengthIn),
        field("Size", sizeIn),
        field("Signed", signedIn),
        field("Rounding", roundIn)),
      section("Source",
        field("Label", labelIn),
        field("Numbers", select([["hex", "hexadecimal"], ["dec", "decimal"]], "hex", (v) => { st.hex = v === "hex"; out.refresh(); })),
        field("Per line (0: auto)", number(0, { min: 0, max: 64, oninput: (v) => { st.perLine = v | 0; out.refresh(); } }))),
    );
    root.append(split(left, h("div", {}, canvas, stats, out)));
    drawVars(); drawNotes(); refresh();
  },
});

// ------------------------------------------------------------------------------ font builder

const DEFAULT_TILE_FORMAT = { nes: "nes2", gameboy: "gb2", snes: "snes2", sms: "sms4", genesis: "gen4", neogeo: "neofix", gba: "gba4", saturn: "sat4" };
const INK = "#e8e2d0", PAPER = "#141414";

register({
  id: "fontbuilder",
  name: "Font builder",
  group: GROUP,
  description: "An 8x8 / 8x16 font editor with a built-in 5x7 font and image import, as 1bpp rows or any console's tiles",
  targets: "*",
  open(ctx, root) {
    const fmt0 = DEFAULT_TILE_FORMAT[ctx.console] || DEFAULT_TILE_FORMAT[ctx.target] || null;
    const st = {
      first: 32, last: 95, h: 8, dx: 1, dy: 0, cur: 33, label: "font",
      mode: fmt0 ? "tiles" : "rows", format: fmt0 || "nes2", ink: 1, paper: 0, layout: "pairs",
      preview: "HELLO, WORLD! 0123456789", clip: null,
      img: null, cw: 8, ch: 8, ox: 0, oy: 0, gap: 0, threshold: 128, imgFirst: 32,
    };
    st.glyphs = defaultFont(st.first, st.last, st.h, st.dx, st.dy);
    const count = () => st.last - st.first + 1;
    const glyph = () => st.glyphs[st.cur - st.first];

    // ---- glyph sheet
    const COLS = 16, SC = 2;
    const sheet = h("canvas", { style: { cursor: "pointer", imageRendering: "pixelated", border: "1px solid var(--line)" } });
    const drawSheet = () => {
      const rows = Math.ceil(count() / COLS), cw = 9, ch = st.h + 1;
      sheet.width = COLS * cw + 1; sheet.height = rows * ch + 1;
      sheet.style.width = `${sheet.width * SC}px`; sheet.style.height = `${sheet.height * SC}px`;
      const g = sheet.getContext("2d");
      g.fillStyle = "#333"; g.fillRect(0, 0, sheet.width, sheet.height);
      st.glyphs.forEach((gl, i) => {
        const x0 = (i % COLS) * cw + 1, y0 = Math.floor(i / COLS) * ch + 1;
        g.fillStyle = i === st.cur - st.first ? "#1d3a19" : PAPER; g.fillRect(x0, y0, 8, st.h);
        g.fillStyle = INK;
        for (let p = 0; p < gl.length; p++) if (gl[p]) g.fillRect(x0 + (p & 7), y0 + (p >> 3), 1, 1);
      });
    };
    sheet.addEventListener("mousedown", (e) => {
      const r = sheet.getBoundingClientRect();
      const x = Math.floor((e.clientX - r.left) / r.width * sheet.width / 9), y = Math.floor((e.clientY - r.top) / r.height * sheet.height / (st.h + 1));
      const i = y * COLS + x;
      if (i >= 0 && i < count()) { st.cur = st.first + i; redraw(false); }
    });

    // ---- the editor
    const Z = 22;
    const ed = h("canvas", { style: { cursor: "crosshair", border: "1px solid var(--line)" }, oncontextmenu: (e) => e.preventDefault() });
    const charInfo = h("div", { style: { fontSize: "14px", margin: "4px 0" } });
    const drawEditor = () => {
      ed.width = 8 * Z; ed.height = st.h * Z;
      const g = ed.getContext("2d"), gl = glyph() || blankGlyph(st.h);
      for (let p = 0; p < gl.length; p++) { g.fillStyle = gl[p] ? INK : PAPER; g.fillRect((p & 7) * Z, (p >> 3) * Z, Z, Z); }
      g.strokeStyle = "#333"; g.lineWidth = 1;
      for (let x = 0; x <= 8; x++) { g.beginPath(); g.moveTo(x * Z + 0.5, 0); g.lineTo(x * Z + 0.5, ed.height); g.stroke(); }
      for (let y = 0; y <= st.h; y++) { g.beginPath(); g.moveTo(0, y * Z + 0.5); g.lineTo(ed.width, y * Z + 0.5); g.stroke(); }
      if (st.h === 16) { g.strokeStyle = "#555"; g.beginPath(); g.moveTo(0, 8 * Z + 0.5); g.lineTo(ed.width, 8 * Z + 0.5); g.stroke(); }
      const ch = String.fromCharCode(st.cur);
      charInfo.textContent = `${st.cur === 32 ? "space" : `'${ch}'`}  code ${st.cur} (${syntax(ctx.target).hex(st.cur, 2)}), glyph ${st.cur - st.first} of ${count()}`;
    };
    let painting = null;
    const paintAt = (e) => {
      const r = ed.getBoundingClientRect();
      const x = Math.floor((e.clientX - r.left) / r.width * 8), y = Math.floor((e.clientY - r.top) / r.height * st.h);
      if (x < 0 || x > 7 || y < 0 || y >= st.h) return;
      const gl = glyph(); if (!gl) return;
      if (painting === null) painting = e.button === 2 ? 0 : gl[y * 8 + x] ? 0 : 1;
      if (gl[y * 8 + x] !== painting) { gl[y * 8 + x] = painting; drawEditor(); drawSheet(); drawPreview(); outSoon(); }
    };
    ed.addEventListener("mousedown", (e) => { e.preventDefault(); painting = null; paintAt(e); });
    ed.addEventListener("mousemove", (e) => { if (painting !== null && e.buttons) paintAt(e); });
    const stopPaint = () => { painting = null; };
    window.addEventListener("mouseup", stopPaint);

    const edit = (fn) => () => { const i = st.cur - st.first; if (st.glyphs[i]) { st.glyphs[i] = fn(st.glyphs[i]); redraw(); } };
    const tools = h("div", {},
      row(button("◀", edit((g) => shiftGlyph(g, -1, 0))), button("▶", edit((g) => shiftGlyph(g, 1, 0))), button("▲", edit((g) => shiftGlyph(g, 0, -1))), button("▼", edit((g) => shiftGlyph(g, 0, 1))),
        button("Flip ↔", edit((g) => flipGlyph(g, true))), button("Flip ↕", edit((g) => flipGlyph(g, false)))),
      row(button("Clear", edit(() => blankGlyph(st.h))), button("Invert", edit(invertGlyph)), button("Bold", edit(boldGlyph)),
        button("Built-in", edit(() => defaultGlyph(st.cur, st.h, st.dx, st.dy))),
        button("Copy", () => { st.clip = Uint8Array.from(glyph()); ctx.toast("Glyph copied"); }),
        button("Paste", edit((g) => (st.clip ? resizeGlyph(st.clip, st.h) : g)))),
      row(button("Previous", () => { if (st.cur > st.first) { st.cur--; redraw(false); } }), button("Next", () => { if (st.cur < st.last) { st.cur++; redraw(false); } })),
      h("div", { class: "t-dim" }, "Click or drag to draw, right button to erase."));

    // ---- preview
    const pv = h("canvas", { style: { imageRendering: "pixelated", border: "1px solid var(--line)", maxWidth: "100%" } });
    const drawPreview = () => {
      const lines = st.preview.split("\\n");
      const wch = Math.max(1, ...lines.map((l) => l.length));
      pv.width = wch * 8; pv.height = lines.length * st.h;
      pv.style.width = `${pv.width * 2}px`; pv.style.height = `${pv.height * 2}px`;
      const g = pv.getContext("2d");
      g.fillStyle = PAPER; g.fillRect(0, 0, pv.width, pv.height);
      g.fillStyle = INK;
      lines.forEach((l, ly) => [...l].forEach((ch, cx) => {
        const gl = st.glyphs[ch.charCodeAt(0) - st.first];
        if (!gl) { g.fillStyle = "#552222"; g.fillRect(cx * 8, ly * st.h, 8, st.h); g.fillStyle = INK; return; }
        for (let p = 0; p < gl.length; p++) if (gl[p]) g.fillRect(cx * 8 + (p & 7), ly * st.h + (p >> 3), 1, 1);
      }));
    };

    // ---- output
    const s = syntax(ctx.target);
    const fileName = () => `${st.label}.${st.mode === "tiles" ? st.format : "1bpp"}.bin`;
    const binary = () => (st.mode === "tiles" ? fontTiles(st.glyphs, st.format, { ink: st.ink, paper: st.paper, layout: st.layout }) : Uint8Array.from(st.glyphs.flatMap((g) => Array.from(glyphRows(g)))));
    const out = codeOutput(ctx, () => fontSource(ctx.target, st.glyphs, { label: st.label, first: st.first, mode: st.mode, format: st.format, ink: st.ink, paper: st.paper, layout: st.layout }));
    let outTimer = 0;
    const outSoon = () => { clearTimeout(outTimer); outTimer = setTimeout(() => out.refresh(), 250); };
    const asFile = button("Add as project file + .incbin", () => {
      const name = fileName();
      ctx.addFile(name, binary());
      const up = st.label.toUpperCase();
      ctx.insert([s.constant(`${up}_FIRST`, st.first), s.constant(`${up}_COUNT`, count()), s.incbin(st.label, name)].join("\n"));
      ctx.toast(`${name} added to the project`);
    });

    const maxIndex = () => (1 << TILE_FORMATS[st.format].bpp) - 1;
    const tileOpts = h("div");
    const drawTileOpts = () => {
      if (st.mode !== "tiles") { tileOpts.replaceChildren(); return; }
      st.ink = Math.min(st.ink, maxIndex()); st.paper = Math.min(st.paper, maxIndex());
      tileOpts.replaceChildren(
        field("Tile format", select(Object.entries(TILE_FORMATS).map(([k, f]) => [k, f.name]), st.format, (v) => { st.format = v; drawTileOpts(); out.refresh(); })),
        field("Ink colour", number(st.ink, { min: 0, max: maxIndex(), oninput: (v) => { st.ink = Math.max(0, Math.min(maxIndex(), v | 0)); out.refresh(); } }), h("span", { class: "t-dim" }, `0-${maxIndex()}`)),
        field("Paper colour", number(st.paper, { min: 0, max: maxIndex(), oninput: (v) => { st.paper = Math.max(0, Math.min(maxIndex(), v | 0)); out.refresh(); } })),
        st.h === 16 ? field("8x16 tile order", select([["pairs", "top, bottom for each character"], ["rows", "all tops, then all bottoms"]], st.layout, (v) => { st.layout = v; out.refresh(); })) : null);
    };

    // ---- range and size
    const setRange = (first, last, hgt) => {
      first = Math.max(0, Math.min(255, first | 0)); last = Math.max(first, Math.min(255, last | 0));
      const old = new Map(st.glyphs.map((g, i) => [st.first + i, g]));
      const glyphs = [];
      for (let c2 = first; c2 <= last; c2++) {
        const g = old.get(c2);
        glyphs.push(g ? resizeGlyph(g, hgt) : defaultGlyph(c2, hgt, st.dx, st.dy));
      }
      if (hgt !== st.h) { st.dy = hgt === 16 ? 4 : 0; dyIn.value = String(st.dy); }
      Object.assign(st, { first, last, h: hgt, glyphs, cur: Math.max(first, Math.min(last, st.cur)) });
      drawTileOpts(); redraw();
    };
    const dyIn = number(st.dy, { min: 0, max: 9, oninput: (v) => { st.dy = v | 0; } });
    const firstIn = number(st.first, { min: 0, max: 255, oninput: (v) => setRange(v, Math.max(v, st.last), st.h) });
    const lastIn = number(st.last, { min: 0, max: 255, oninput: (v) => setRange(st.first, v, st.h) });

    // ---- image import
    const imgInfo = h("div", { class: "t-dim" }, "A picture of the characters in a grid, in order from the first character below.");
    const importImage = () => {
      if (!st.img) return;
      const n = st.last - st.imgFirst + 1;
      if (n <= 0) return;
      const got = glyphsFromImage(st.img, { cw: st.cw, ch: st.ch, h: st.h, count: n, threshold: st.threshold, ox: st.ox, oy: st.oy, gap: st.gap });
      got.forEach((g, i) => { const k = st.imgFirst + i - st.first; if (k >= 0 && k < st.glyphs.length) st.glyphs[k] = g; });
      const cols = Math.max(1, Math.floor((st.img.width - st.ox + st.gap) / (st.cw + st.gap)));
      imgInfo.textContent = `${st.img.width}x${st.img.height}: ${cols} characters a row, ${n} read from '${String.fromCharCode(st.imgFirst)}'.`;
      redraw();
    };
    const loadImg = async (f) => {
      try { st.img = await loadImage(f); importImage(); } catch (e) { ctx.toast(`Cannot read ${f.name}: ${e.message || e}`); }
    };
    const imgNum = (key, label, o = {}) => field(label, number(st[key], { ...o, oninput: (v) => { st[key] = v | 0; importImage(); } }));

    function redraw(full = true) {
      drawSheet(); drawEditor(); drawPreview();
      if (full) outSoon();
    }

    const left = h("div", {},
      section("Characters",
        field("First code", firstIn), field("Last code", lastIn),
        field("Size", select([[8, "8x8"], [16, "8x16"]], st.h, (v) => setRange(st.first, st.last, Number(v)))),
        row(button("Load the built-in 5x7 font", () => { st.glyphs = defaultFont(st.first, st.last, st.h, st.dx, st.dy); redraw(); }),
          button("Clear all", () => { st.glyphs = st.glyphs.map(() => blankGlyph(st.h)); redraw(); })),
        field("Built-in placement", h("span", { class: "t-dim" }, "x"), number(st.dx, { min: 0, max: 3, oninput: (v) => { st.dx = v | 0; } }), h("span", { class: "t-dim" }, "y"), dyIn)),
      section("Import from an image",
        row(fileButton("Choose an image…", "image/*", loadImg)),
        imgInfo,
        imgNum("cw", "Cell width", { min: 1, max: 64 }), imgNum("ch", "Cell height", { min: 1, max: 64 }),
        imgNum("ox", "Left margin", { min: 0 }), imgNum("oy", "Top margin", { min: 0 }), imgNum("gap", "Gap between cells", { min: 0 }),
        imgNum("imgFirst", "First character", { min: 0, max: 255 }),
        field("Threshold", slider(st.threshold, { min: 1, max: 254, oninput: (v) => { st.threshold = v; importImage(); } }))),
      section("Output",
        field("Format", select([["rows", "1 bit a pixel, a byte a row"], ["tiles", "console tiles"]], st.mode, (v) => { st.mode = v; drawTileOpts(); out.refresh(); })),
        tileOpts,
        field("Label", text(st.label, (v) => { st.label = labelFrom(v || "font"); out.refresh(); })),
        row(asFile)),
    );
    const right = h("div", {},
      h("div", { style: { display: "flex", gap: "16px", flexWrap: "wrap", alignItems: "flex-start" } },
        h("div", {}, sheet), h("div", {}, charInfo, ed, tools)),
      section("Preview", field("Text", text(st.preview, (v) => { st.preview = v; drawPreview(); }, { style: { width: "100%" } })), h("div", { class: "t-dim" }, "\\n for a new line; red: not in the font."), pv),
      out);
    root.append(dropTarget(split(left, right), loadImg));
    drawTileOpts(); redraw();
    return () => { window.removeEventListener("mouseup", stopPaint); clearTimeout(outTimer); };
  },
});
