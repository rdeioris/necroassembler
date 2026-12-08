// The PlayStation debugger in the playground (layout B): the source on the left with the line
// of each pipeline stage tinted (WB the strongest), the machine's state on the right, and a
// timeline of every lane at the bottom. It asks the WASM Debugger (crates/necro-wasm/src/
// debugger.rs) for everything it shows and keeps no copy of the machine.
//
// Keys while it is open: ←/→ step by instruction, Shift+←/→ by cycle, F5 runs or stops, F9
// sets or clears a breakpoint on the caret's line. While it runs, the pad's keys (web/pad.js)
// press port 1's pad instead, and so does a gamepad; each change is recorded at the cycle it
// reaches the machine, so going back and running again replays it.

import { mountGpuView } from "./gpu-view.js";
import { mountSpuView, drawPeaks, playSamples } from "./spu-view.js";
import { padHtml, drawPad, padInput, heldNames, bit } from "./pad.js";

export const STAGES = ["IF", "RD", "ALU", "MEM", "WB"];
/** Cycles per animation frame while running (about 15 ms of PlayStation time). */
export const RUN_CHUNK = 500_000;
/** The widest view the timeline draws (necro_vm::session::EVENTS_MAX). */
export const EVENTS_MAX = 500_000;
const LANE_H = 12, LABEL_W = 64, RULER_H = 18;
const laneH = (l) => (l === "Audio" ? 2 * LANE_H : LANE_H);
const PALETTE = ["#6fc3ff", "#f2c14e", "#b9a3ff", "#ffb86c", "#c3e88d", "#ff9fd8"];

export const hex8 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(8, "0");
const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/** line -> first address of code on it, for one source file of assemble()'s listing. */
export function lineAddresses(listing, file = "main.s") {
  const m = new Map();
  for (const e of listing || []) if (e.file === file && e.length > 0 && !m.has(e.line)) m.set(e.line, e.address >>> 0);
  return m;
}

/** The cycle range [a, b] zoomed by `factor` around cycle `at`, within [0, max]. */
export function zoom([a, b], at, factor, max) {
  const w = Math.max(16, Math.round((b - a) * factor));
  let na = Math.round(at - (at - a) * (w / (b - a)));
  na = Math.max(0, Math.min(na, Math.max(0, max - w)));
  return [na, na + w];
}

/** Hex dump lines: address, bytes, ASCII. */
export function dumpLines(base, bytes) {
  const out = [];
  for (let i = 0; i < bytes.length; i += 16) {
    const row = Array.from(bytes.subarray(i, i + 16));
    const hex = row.map((b) => b.toString(16).padStart(2, "0")).join(" ");
    const text = row.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("");
    out.push(`${hex8(base + i)}  ${hex}  ${text}`);
  }
  return out;
}

/** A run's colour on the timeline, by its kind. */
export function colourOf(kind) {
  if (kind === "stall") return "#ff6b5b";
  if (kind === "many") return "#8a8f86";
  if (kind === "instr") return "#7dff4f";
  let h = 0;
  for (const ch of kind) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return PALETTE[h % PALETTE.length];
}

/** The GTE panel, from the state's `gte` object: whether it is busy and with
 * what, FLAG with its set bits by name, then the 64 registers by name, four to a line. */
export function gteLines(g) {
  const names = Object.keys(g.regs);
  const flag = g.flag.length ? ` (${g.flag.join(" ")})` : "";
  const lines = [`GTE ${g.busy ? `busy ${g.busy}: ${g.op}` : "idle"}  FLAG ${g.regs.flag}${flag}`];
  for (let i = 0; i < names.length; i += 4) {
    lines.push(names.slice(i, i + 4).map((n) => `${n.padEnd(9)}${g.regs[n]}`).join("  "));
  }
  return lines;
}

/** Where a search starts: where the last one stopped short, when it is the same search from
 * the same cursor (the user asked again to go on), otherwise at the cursor. */
export function searchStart(last, search) {
  const same = last && ["kind", "query", "forward", "cursor"].every((k) => last[k] === search[k]);
  return same ? last.resume : search.cursor;
}

/** What to say when a search stopped after its budget; `resume` is Debugger.resume(). */
export function stoppedText(forward, resume) {
  return forward
    ? `not found up to cycle ${resume} — search again to continue`
    : `not found back to cycle ${resume - 1} — search again to continue`;
}

/** OpenBIOS from web/bios (tools/build-web.sh copies it there), or null. */
async function loadBios() {
  try {
    const [rom, sym] = await Promise.all([fetch("bios/openbios.bin"), fetch("bios/openbios.sym")]);
    if (!rom.ok) return null;
    return { rom: new Uint8Array(await rom.arrayBuffer()), symbols: sym.ok ? await sym.text() : "" };
  } catch {
    return null;
  }
}

let current = null;
/** True while an open is waiting for the BIOS, so a double click doesn't open twice. */
let opening = false;

export function closeDebugger() {
  current?.close();
}

export async function openDebugger({ Debugger, $, exe, listing }) {
  if (opening) return current;
  opening = true;
  closeDebugger();
  const ta = $("src"), canvas = $("dbgcanvas");
  const ac = new AbortController();
  const on = (el, ev, fn, opts = {}) => el.addEventListener(ev, fn, { ...opts, signal: ac.signal });
  const gpuView = mountGpuView($, ac.signal);
  on($("dbggpumode"), "change", () => refresh({ light: true }));
  let playing = null;
  const spuView = mountSpuView($, ac.signal, {
    onBreakpoints: applyBreakpoints,
    onPlay: play,
    onMemory: (a) => { $("dbgspace").value = "spu"; $("dbgaddr").value = a.toString(16).toUpperCase().padStart(8, "0"); drawMemory(); },
  });
  const tab = (name) => {
    $("dbgtabgte").classList.toggle("on", name === "gte");
    $("dbgtabspu").classList.toggle("on", name === "spu");
    $("dbggte").hidden = name !== "gte";
    $("dbgspu").hidden = name !== "spu";
  };
  on($("dbgtabgte"), "click", () => tab("gte"));
  on($("dbgtabspu"), "click", () => { tab("spu"); refresh({ light: true }); });
  const lineAddr = lineAddresses(listing);
  const breakpoints = new Map(); // line -> address
  const lanes = Debugger.lanes("psx");
  let dbg = null, running = false, prev = null, tempLine = null, hits = [], drag = null;
  let view = [0, 20_000];
  let lastSearch = null; // a search that stopped short, to go on with
  const queued = []; // steps waiting for the next frame (held arrow keys)
  let framePending = false;

  let bios;
  try {
    bios = await loadBios();
  } finally {
    opening = false;
  }
  const biosBox = $("dbgbios");
  biosBox.disabled = !bios;
  $("dbgbioslabel").title = bios
    ? "Restart through OpenBIOS: the kernel boots, then the program is side-loaded at its shell"
    : "web/bios/openbios.bin is missing: build it with tools/bios/build-openbios.sh, then run tools/build-web.sh";
  biosBox.checked = !!bios && localStorage.getItem("necro.openbios") === "1";

  function message(text, cls = "") {
    $("dbgstop").textContent = text;
    $("dbgstop").className = cls;
  }
  function showStop(stop) {
    if (!stop) return message("");
    message((stop.kind === "error" ? "Stopped: " : "Breakpoint: ") + stop.text, stop.kind === "error" ? "error" : "");
    if (/^(SPU IRQ|key on|voice \d+ reached)/.test(stop.text)) tab("spu");
    else if (/^GTE/.test(stop.text)) tab("gte");
  }

  function start() {
    running = false;
    $("dbgrun").textContent = "Run";
    tempLine = null;
    queued.length = 0;
    dbg?.free();
    dbg = null;
    dbg = Debugger.load("psx", exe, listing, biosBox.checked ? { bios } : {});
    prev = null;
    lastSearch = null;
    view = [0, 20_000];
    applyBreakpoints();
    message(biosBox.checked ? "Booting OpenBIOS: run (F5) to reach the program" : "");
    refresh();
  }

  function applyBreakpoints() {
    if (!dbg) return;
    const list = ["unmapped", "gpufull", ...spuView.breakpoints(), ...[...breakpoints.values()].map((a) => "pc:" + hex8(a))];
    if (tempLine !== null && lineAddr.has(tempLine)) list.push("pc:" + hex8(lineAddr.get(tempLine)));
    dbg.set_breakpoints(list);
  }

  function refresh({ light = false } = {}) {
    if (!dbg) return;
    const s = JSON.parse(dbg.state());
    $("dbgpos").textContent = `cycle ${s.cycle.toLocaleString()} · frame ${s.frame} · line ${s.scanline}`;
    drawPipeline(s);
    drawRegs(s);
    drawSystem(s);
    if (s.gpu) gpuView.draw(s, dbg);
    if (s.spu && !$("dbgspu").hidden) spuView.draw(s, dbg); // the strip copies all of sound RAM
    drawPad($("dbgpad"), padAt?.cycle === s.cycle ? padAt.held : s.pad);
    drawMemory();
    drawLines(s, !running);
    if (!light) {
      drawHere(s);
      if (s.cycle < view[0] || s.cycle > view[1]) {
        const w = view[1] - view[0];
        const a = Math.max(0, s.cycle - Math.round(w * 0.8));
        view = [a, a + w];
      }
      drawTimeline(s);
    }
    prev = s;
  }

  function play(which) {
    playing?.stop();
    if (!dbg || !prev) return;
    const [a, b] = which === "view" ? view : [prev.cycle, prev.frontier];
    playing = playSamples(dbg.audio(a, Math.min(b, prev.frontier)));
  }

  function drawPipeline(s) {
    const rows = s.stages.map((st) => {
      const where = st.file ? `${st.file}:${st.line}` : st.label || "";
      const delay = st.delay ? ` <span class="t-dim">(delay slot)</span>` : "";
      return `<tr><td class="stage">${st.stage}</td><td>${st.pc ?? ""}</td><td>${esc(st.text ?? "—")}${delay}</td><td class="t-dim">${esc(where)}</td></tr>`;
    });
    rows.push(`<tr><td class="stage">stall</td><td colspan="3">${esc(s.stall ?? "none")}</td></tr>`);
    const wb = s.wbuf.length ? ` · write buffer: ${s.wbuf.map((w) => `${w.addr}=${w.value}`).join(", ")}` : "";
    rows.push(`<tr><td class="stage">bus</td><td colspan="3">${esc(s.bus + wb)}</td></tr>`);
    $("dbgpipe").innerHTML = rows.join("");
  }

  function drawRegs(s) {
    const p = prev;
    const cell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(5)}${v}</span>`;
    const items = Object.entries(s.named).map(([n, v]) => cell(n, v, p?.named[n]));
    items.push(cell("hi", s.hi, p?.hi), cell("lo", s.lo, p?.lo), cell("pc", s.pc, p?.pc));
    items.push(cell("sr", s.cop0.sr, p?.cop0.sr), cell("cause", s.cop0.cause, p?.cop0.cause), cell("epc", s.cop0.epc, p?.cop0.epc));
    $("dbgregs").innerHTML = items.join("");
  }

  function drawSystem(s) {
    const busy = s.dma.ch.map((c, n) => (parseInt(c.chcr, 16) & 0x01000000 ? `DMA${n} busy at ${c.madr}` : null)).filter(Boolean);
    $("dbgsys").textContent = [
      `I_STAT ${s.irq.stat}  I_MASK ${s.irq.mask}  GPUSTAT ${s.gpustat}`,
      s.timers.map((t, n) => `T${n} ${t.value.slice(4)}/${t.target.slice(4)} mode ${t.mode.slice(4)}`).join("  "),
      `DPCR ${s.dma.dpcr}  DICR ${s.dma.dicr}` + (busy.length ? "  " + busy.join(", ") : ""),
      s.bios ? (s.sideloaded ? "OpenBIOS: program side-loaded" : "OpenBIOS: booting") : "no BIOS",
    ].join("\n");
    $("dbggte").textContent = gteLines(s.gte).join("\n");
  }

  function drawMemory() {
    const addr = (parseInt($("dbgaddr").value, 16) || 0) >>> 0;
    $("dbgmem").textContent = dumpLines(addr, dbg.memory(addr, 256, $("dbgspace").value)).join("\n");
  }

  function drawHere(s) {
    const items = [];
    if (s.cycle > 0) {
      const ev = JSON.parse(dbg.events(s.cycle - 1, s.cycle, lanes, 1));
      for (const p of ev.points) items.push(`<li><span class="t-dim">${p.lane}</span> ${esc(p.text)}</li>`);
      for (const r of ev.runs) if (!STAGES.includes(r.lane)) items.push(`<li><span class="t-dim">${r.lane}</span> ${esc(r.text)}</li>`);
    }
    $("dbgevents").innerHTML = items.join("") || `<li class="t-dim">nothing else this cycle</li>`;
  }

  // the tint behind each stage's line, and the breakpoints'
  function drawLines(s, reveal) {
    const cs = getComputedStyle(ta);
    const lh = parseFloat(cs.lineHeight) || 20, top = parseFloat(cs.paddingTop) || 0;
    const bars = [...breakpoints.keys()].map((line) => [line, "dbg-bp"]);
    s.stages.forEach((st, k) => { if (st.file === "main.s") bars.push([st.line, "dbg-s" + k]); });
    $("dbglines").innerHTML = bars
      .map(([line, cls]) => `<div class="${cls}" style="top:${top + (line - 1) * lh - ta.scrollTop}px;height:${lh}px"></div>`)
      .join("");
    const focus = (s.stages[4]?.file === "main.s" ? s.stages[4] : s.stages.find((st) => st.file === "main.s"))?.line;
    if (reveal && focus) {
      const y = top + (focus - 1) * lh;
      if (y < ta.scrollTop || y + lh > ta.scrollTop + ta.clientHeight) {
        ta.scrollTop = Math.max(0, y - ta.clientHeight / 3);
        $("srchl").scrollTop = ta.scrollTop;
        drawLines(s, false);
      }
    }
  }

  function drawTimeline(s) {
    const dpr = window.devicePixelRatio || 1;
    const W = canvas.clientWidth, H = canvas.clientHeight;
    canvas.width = W * dpr;
    canvas.height = H * dpr;
    const g = canvas.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = "#10140f";
    g.fillRect(0, 0, W, H);
    g.font = "11px ui-monospace, Consolas, monospace";
    g.textBaseline = "middle";
    const [a, b] = view;
    const x = (c) => LABEL_W + ((c - a) / (b - a)) * (W - LABEL_W);
    g.fillStyle = "#8a8f86";
    for (let k = 0; k <= 4; k++) {
      const c = Math.round(a + ((b - a) * k) / 4);
      g.fillText(c.toLocaleString(), Math.min(x(c), W - 80), RULER_H / 2);
    }
    const row = new Map();
    let ly = RULER_H;
    lanes.forEach((l, i) => {
      const y = ly, lh = laneH(l);
      ly += lh;
      row.set(l, y);
      g.fillStyle = i % 2 ? "#181d16" : "#141913";
      g.fillRect(0, y, W, lh);
      g.fillStyle = "#8a8f86";
      g.fillText(l, 4, y + LANE_H / 2);
    });
    const ay = row.get("Audio");
    if (ay !== undefined) {
      const w = Math.max(1, Math.round(W - LABEL_W));
      drawPeaks(g, dbg.audio_peaks(a, b, w), LABEL_W, ay, w, 2 * LANE_H);
    }
    hits = [];
    const ev = JSON.parse(dbg.events(a, Math.min(b, s.frontier), lanes, Math.max(1, Math.round(W - LABEL_W))));
    if (ev.too_wide) {
      g.fillStyle = "#f2c14e";
      g.fillText(`zoom in to see events (${EVENTS_MAX.toLocaleString("en-US")} cycles at most)`, LABEL_W + 8, RULER_H + LANE_H / 2);
    }
    for (const r of ev.runs) {
      const y = row.get(r.lane);
      if (y === undefined) continue;
      const x0 = Math.max(LABEL_W, x(r.from)), x1 = Math.min(W, x(r.to + 1));
      g.fillStyle = colourOf(r.kind);
      g.fillRect(x0, y + 2, Math.max(1, x1 - x0 - 1), LANE_H - 4);
      if (x1 - x0 > 30) {
        g.save();
        g.beginPath();
        g.rect(x0, y, x1 - x0 - 2, LANE_H);
        g.clip();
        g.fillStyle = "#10140f";
        g.fillText(r.text, x0 + 3, y + LANE_H / 2);
        g.restore();
      }
      hits.push({ x0, x1, y, text: `${r.lane} ${r.from === r.to ? r.from : `${r.from}–${r.to}`}: ${r.text}` });
    }
    for (const p of ev.points) {
      const y = row.get(p.lane);
      if (y === undefined) continue;
      const px = x(p.cycle);
      g.fillStyle = "#ff9fd8";
      g.fillRect(px, y + 1, 2, LANE_H - 2);
      hits.push({ x0: px - 2, x1: px + 4, y, text: `${p.lane} ${p.cycle}: ${p.text}` });
    }
    if (s.frontier < b) {
      g.fillStyle = "#00000099";
      g.fillRect(x(s.frontier), RULER_H, W - x(s.frontier), H);
    }
    g.fillStyle = "#7dff4f";
    g.fillRect(x(s.cycle) - 1, RULER_H, 2, H);
  }
  const redrawTimeline = () => dbg && prev && drawTimeline(prev);
  const cycleAt = (px) => view[0] + ((px - LABEL_W) / (canvas.clientWidth - LABEL_W)) * (view[1] - view[0]);

  // Steps are applied together on the next animation frame, one refresh for all of them, so a held
  // key (many repeats a second) can't pile up more redraws of the timeline than the page can do.
  function step(f) {
    if (running || !dbg) return;
    queued.push(f);
    if (framePending) return;
    framePending = true;
    requestAnimationFrame(() => {
      framePending = false;
      if (!dbg || running) return void (queued.length = 0);
      const fs = queued.splice(0);
      try {
        for (const g of fs) g();
      } finally {
        refresh();
      }
    });
  }

  function runLoop() {
    lastHeld = pad.held(gamepads());
    running = true;
    $("dbgrun").textContent = "Stop";
    message("");
    const tick = () => {
      if (!running) return;
      sendPad();
      const r = JSON.parse(dbg.run(RUN_CHUNK));
      if (r.stop) {
        stop();
        showStop(r.stop);
        refresh();
        return;
      }
      refresh({ light: true });
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  // While running, port 1's buttons follow the keys, the on-screen pad and any gamepad: a change
  // in what they hold is sent, so a run from an earlier cycle replays what was recorded until
  // something is pressed or let go. Paused, a click on the on-screen pad toggles that button
  // from the cursor on, and what was recorded after the cursor is gone.
  const pad = padInput();
  const gamepads = () => (navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : []);
  let lastHeld = 0;
  function sendPad() {
    const held = pad.held(gamepads());
    if (held === lastHeld) return;
    lastHeld = held;
    dbg.set_buttons(held);
  }
  // The buttons set at the cursor: the machine only takes them on its next cycle.
  let padAt = null;
  function togglePad(name) {
    const c = dbg.cycle();
    const held = (padAt?.cycle === c ? padAt.held : JSON.parse(dbg.state()).pad) ^ bit(name);
    dbg.set_buttons(held);
    padAt = { cycle: c, held };
    message(`Pad 1 from cycle ${c.toLocaleString()} on: ${heldNames(held)} held. What was recorded after it is gone.`);
    refresh();
  }

  function stop() {
    pad.release();
    running = false;
    $("dbgrun").textContent = "Run";
    if (tempLine !== null) {
      tempLine = null;
      applyBreakpoints();
    }
  }

  const caretLine = () => ta.value.slice(0, ta.selectionStart).split("\n").length;

  function toggleBreakpoint(line) {
    let l = line;
    while (!lineAddr.has(l) && l < line + 20) l++; // the next line with code
    if (!lineAddr.has(l)) return;
    if (breakpoints.has(l)) breakpoints.delete(l);
    else breakpoints.set(l, lineAddr.get(l));
    applyBreakpoints();
    drawBreakpoints();
    if (prev) drawLines(prev, false);
  }

  function drawBreakpoints() {
    const ul = $("dbgbps");
    ul.innerHTML = "";
    if (!breakpoints.size) {
      ul.innerHTML = `<li class="t-dim">F9 on a line sets one</li>`;
      return;
    }
    for (const [l, a] of [...breakpoints].sort((p, q) => p[0] - q[0])) {
      const li = document.createElement("li");
      li.textContent = `line ${l} (${hex8(a)}) `;
      const rm = document.createElement("button");
      rm.textContent = "×";
      rm.title = "Remove";
      rm.onclick = () => toggleBreakpoint(l);
      li.append(rm);
      ul.append(li);
    }
  }

  function find(forward) {
    if (running || !dbg) return;
    const search = { kind: $("dbgkind").value, query: $("dbgquery").value, forward, cursor: dbg.cycle() };
    const c = dbg.find(search.kind, search.query, searchStart(lastSearch, search), forward);
    lastSearch = null;
    if (c === undefined || c === null) {
      const resume = dbg.resume();
      if (resume === undefined || resume === null) return message("no match", "");
      lastSearch = { ...search, resume };
      return message(stoppedText(forward, resume), "");
    }
    dbg.seek(c);
    message("");
    refresh();
  }

  function close() {
    running = false;
    queued.length = 0;
    $("dbgrun").textContent = "Run";
    tempLine = null;
    ac.abort();
    gpuView.clear();
    playing?.stop();
    dbg?.free();
    dbg = null;
    document.body.classList.remove("debugging");
    $("dbg").hidden = true;
    $("dbgtl").hidden = true;
    $("dbglines").innerHTML = "";
    ta.readOnly = false;
    current = null;
  }

  function safeStart() {
    try {
      start();
    } catch (e) {
      message(String(e), "error");
    }
  }

  document.body.classList.add("debugging");
  $("dbg").hidden = false;
  $("dbgtl").hidden = false;
  ta.readOnly = true;

  $("dbgbacki").onclick = () => step(() => dbg.step_instr(-1));
  $("dbgbackc").onclick = () => step(() => dbg.step_cycle(-1));
  $("dbgfwdc").onclick = () => step(() => dbg.step_cycle(1));
  $("dbgfwdi").onclick = () => step(() => dbg.step_instr(1));
  $("dbgrun").onclick = () => (running ? (stop(), refresh()) : runLoop());
  $("dbgcursor").onclick = () => {
    if (running) return;
    tempLine = caretLine();
    applyBreakpoints();
    runLoop();
  };
  $("dbgprev").onclick = () => find(false);
  $("dbgnext").onclick = () => find(true);
  $("dbgclose").onclick = close;
  on($("dbgquery"), "keydown", (e) => { if (e.key === "Enter") find(!e.shiftKey); });
  on(biosBox, "change", () => {
    localStorage.setItem("necro.openbios", biosBox.checked ? "1" : "0");
    safeStart();
  });
  on($("dbgaddr"), "change", drawMemory);
  on($("dbgspace"), "change", () => {
    $("dbgaddr").value = $("dbgspace").value === "cpu" ? "80010000" : "00000000";
    drawMemory();
  });
  on(ta, "scroll", () => prev && drawLines(prev, false));
  on(window, "resize", redrawTimeline);
  $("dbgpad").innerHTML = padHtml();
  on($("dbgpad"), "pointerdown", (e) => {
    const b = e.target.closest("button[data-button]");
    if (!b || !dbg) return;
    e.preventDefault();
    if (!running) return togglePad(b.dataset.button);
    b.setPointerCapture(e.pointerId);
    pad.mouse(b.dataset.button, true);
  });
  const padUp = (e) => {
    const b = e.target.closest?.("button[data-button]");
    if (b) pad.mouse(b.dataset.button, false);
  };
  on($("dbgpad"), "pointerup", padUp);
  on($("dbgpad"), "pointercancel", padUp);
  on(document, "keyup", (e) => { if (running) pad.key(e.code, false); });
  on(window, "blur", () => pad.release());
  on(document, "keydown", (e) => {
    if (e.ctrlKey || e.altKey || e.metaKey) return; // the browser's own shortcuts
    if (e.target !== ta && e.target.closest?.("input, select, textarea, [contenteditable]")) return;
    if (running && e.key !== "F5" && pad.key(e.code, true)) {
      e.preventDefault();
      return;
    }
    if (e.key === "F5") {
      e.preventDefault();
      running ? (stop(), refresh()) : runLoop();
    } else if (e.key === "F9") {
      e.preventDefault();
      toggleBreakpoint(caretLine());
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const n = e.key === "ArrowLeft" ? -1 : 1;
      step(() => (e.shiftKey ? dbg.step_cycle(n) : dbg.step_instr(n)));
    }
  });
  on(canvas, "wheel", (e) => {
    e.preventDefault();
    if (!dbg) return;
    const r = canvas.getBoundingClientRect();
    view = zoom(view, cycleAt(e.clientX - r.left), e.deltaY > 0 ? 1.25 : 0.8, Math.max(dbg.frontier(), view[1]));
    if (!running) redrawTimeline();
  }, { passive: false });
  // dragging the ruler scrubs: the cursor follows the mouse and every panel with it, one seek a
  // frame at most; dragging the lanes scrolls the view, and a click anywhere seeks
  const onRuler = (e) => e.clientY - canvas.getBoundingClientRect().top < RULER_H;
  let scrubTo = null;
  const scrub = (clientX) => {
    const r = canvas.getBoundingClientRect();
    const c = Math.round(cycleAt(clientX - r.left));
    const first = scrubTo === null;
    scrubTo = Math.max(0, Math.max(view[0], Math.min(c, view[1], dbg.frontier())));
    if (first) requestAnimationFrame(() => {
      if (scrubTo === null || !dbg) return;
      if (scrubTo !== dbg.cycle()) dbg.seek(scrubTo);
      scrubTo = null;
      refresh();
    });
  };
  on(canvas, "mousedown", (e) => {
    const ruler = onRuler(e) && dbg && !running;
    drag = { x: e.clientX, view: [...view], moved: false, ruler };
    if (ruler) {
      e.preventDefault();
      scrub(e.clientX);
    }
  });
  on(window, "mousemove", (e) => {
    if (drag?.ruler) {
      drag.moved = true;
      scrub(e.clientX);
    } else if (drag) {
      const dx = e.clientX - drag.x;
      if (Math.abs(dx) > 3) drag.moved = true;
      if (!drag.moved) return;
      const per = (drag.view[1] - drag.view[0]) / (canvas.clientWidth - LABEL_W);
      const a = Math.max(0, Math.round(drag.view[0] - dx * per));
      view = [a, a + drag.view[1] - drag.view[0]];
      if (!running) redrawTimeline();
    } else if (e.target === canvas) {
      const r = canvas.getBoundingClientRect();
      const px = e.clientX - r.left, py = e.clientY - r.top;
      const h = hits.find((t) => px >= t.x0 && px <= t.x1 && py >= t.y && py < t.y + LANE_H);
      canvas.title = h ? h.text : onRuler(e) ? "Drag to scrub through time" : "";
      canvas.style.cursor = onRuler(e) ? "ew-resize" : "";
    }
  });
  on(window, "mouseup", (e) => {
    if (dbg && drag && !drag.ruler && !drag.moved && e.target === canvas && !running) {
      const r = canvas.getBoundingClientRect();
      const c = Math.round(cycleAt(e.clientX - r.left));
      if (c >= 0 && c <= dbg.frontier()) {
        dbg.seek(c);
        refresh();
      }
    }
    drag = null;
  });
  on($("dbgresize"), "mousedown", (e) => {
    e.preventDefault();
    const y0 = e.clientY, h0 = $("dbgtl").offsetHeight;
    const move = (ev) => { $("dbgtl").style.height = Math.max(80, h0 - (ev.clientY - y0)) + "px"; };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      if (dbg) redrawTimeline();
    };
    window.addEventListener("mousemove", move, { signal: ac.signal });
    window.addEventListener("mouseup", up, { signal: ac.signal });
  });

  drawBreakpoints();
  safeStart();
  current = { close };
  return current;
}
