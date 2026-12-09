// The PlayStation's panels in the debugger (web/debugger.js keeps what every machine shares): the
// pipeline with the line of each stage tinted in the editor (WB the strongest), the registers,
// the system registers, the GPU view, the GTE and SPU tabs, and the OpenBIOS checkbox.

import { mountGpuView } from "./gpu-view.js";
import { mountSpuView } from "./spu-view.js";

export const STAGES = ["IF", "RD", "ALU", "MEM", "WB"];

/** The search's event kinds: [kind, label], the empty kind meaning any. */
export const KINDS = [
  ["", "any event"], ["irq", "IRQ raised"], ["interrupt", "interrupt taken"], ["exception", "exception"],
  ["kcall", "BIOS call"], ["gp0", "GP0"], ["gp1", "GP1"], ["start", "DMA start"], ["stall", "stall"],
  ["draw", "GPU drawing"], ["lost", "GP0 write lost"], ["unmapped", "unmapped access"], ["instr", "instruction"],
  ["gte", "GTE command"], ["keyon", "key on"], ["endx", "voice loop end"], ["spuirq", "SPU IRQ"],
  ["transfer", "sound RAM transfer"],
];

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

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

/** The system's lines: interrupts, GPUSTAT, the timers, DMA, and whether OpenBIOS booted. */
export function systemLines(s) {
  const busy = s.dma.ch.map((c, n) => (parseInt(c.chcr, 16) & 0x01000000 ? `DMA${n} busy at ${c.madr}` : null)).filter(Boolean);
  return [
    `I_STAT ${s.irq.stat}  I_MASK ${s.irq.mask}  GPUSTAT ${s.gpustat}`,
    s.timers.map((t, n) => `T${n} ${t.value.slice(4)}/${t.target.slice(4)} mode ${t.mode.slice(4)}`).join("  "),
    `DPCR ${s.dma.dpcr}  DICR ${s.dma.dicr}` + (busy.length ? "  " + busy.join(", ") : ""),
    s.bios ? (s.sideloaded ? "OpenBIOS: program side-loaded" : "OpenBIOS: booting") : "no BIOS",
  ];
}

/** OpenBIOS from web/bios (tools/build-web.sh copies it there), or null. */
export async function loadBios() {
  try {
    const [rom, sym] = await Promise.all([fetch("bios/openbios.bin"), fetch("bios/openbios.sym")]);
    if (!rom.ok) return null;
    return { rom: new Uint8Array(await rom.arrayBuffer()), symbols: sym.ok ? await sym.text() : "" };
  } catch {
    return null;
  }
}

/** Mounts the PlayStation's panels. `ctx` gives the page's $, the session's abort signal and what
 * the panels call back into the shared page: refresh, applyBreakpoints, play(which), restart and
 * showMemory(space, addr). Resolves once the BIOS has been looked for. */
export async function mountView({ $, signal, refresh, applyBreakpoints, play, restart, showMemory }) {
  const on = (el, ev, fn) => el.addEventListener(ev, fn, { signal });
  for (const el of document.querySelectorAll(".dbg-psx")) el.hidden = false;
  for (const el of document.querySelectorAll(".dbg-md")) el.hidden = true;

  const gpuView = mountGpuView($, signal);
  on($("dbggpumode"), "change", () => refresh({ light: true }));
  const spuView = mountSpuView($, signal, {
    onBreakpoints: applyBreakpoints,
    onPlay: play,
    onMemory: (a) => showMemory("spu", a),
  });
  const tab = (name) => {
    $("dbgtabgte").classList.toggle("on", name === "gte");
    $("dbgtabspu").classList.toggle("on", name === "spu");
    $("dbggte").hidden = name !== "gte";
    $("dbgspu").hidden = name !== "spu";
  };
  on($("dbgtabgte"), "click", () => tab("gte"));
  on($("dbgtabspu"), "click", () => { tab("spu"); refresh({ light: true }); });

  const bios = await loadBios();
  const biosBox = $("dbgbios");
  biosBox.disabled = !bios;
  $("dbgbioslabel").title = bios
    ? "Restart through OpenBIOS: the kernel boots, then the program is side-loaded at its shell"
    : "web/bios/openbios.bin is missing: build it with tools/bios/build-openbios.sh, then run tools/build-web.sh";
  biosBox.checked = !!bios && localStorage.getItem("necro.openbios") === "1";
  on(biosBox, "change", () => {
    localStorage.setItem("necro.openbios", biosBox.checked ? "1" : "0");
    restart();
  });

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

  function drawRegs(s, p) {
    const cell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(5)}${v}</span>`;
    const items = Object.entries(s.named).map(([n, v]) => cell(n, v, p?.named[n]));
    items.push(cell("hi", s.hi, p?.hi), cell("lo", s.lo, p?.lo), cell("pc", s.pc, p?.pc));
    items.push(cell("sr", s.cop0.sr, p?.cop0.sr), cell("cause", s.cop0.cause, p?.cop0.cause), cell("epc", s.cop0.epc, p?.cop0.epc));
    $("dbgregs").innerHTML = items.join("");
  }

  function drawSystem(s) {
    $("dbgsys").textContent = systemLines(s).join("\n");
    $("dbggte").textContent = gteLines(s.gte).join("\n");
  }

  return {
    target: "psx",
    spaces: ["cpu", "vram", "spu"],
    kinds: KINDS,
    /** The memory view's name for each space. */
    labels: { cpu: "CPU (RAM, scratchpad, BIOS)", vram: "VRAM", spu: "sound RAM" },
    /** Where the memory view starts when its space is chosen. */
    spaceAddress: (space) => (space === "cpu" ? "80010000" : "00000000"),
    /** Always on, with the SPU tab's checked ones. */
    get breakpoints() {
      return ["unmapped", "gpufull", ...spuView.breakpoints()];
    },
    options: () => (biosBox.checked ? { bios } : {}),
    startMessage: () => (biosBox.checked ? "Booting OpenBIOS: run (F5) to reach the program" : ""),
    draw(s, prev, dbg) {
      drawPipeline(s);
      drawRegs(s, prev);
      drawSystem(s);
      if (s.gpu) gpuView.draw(s, dbg);
      if (s.spu && !$("dbgspu").hidden) spuView.draw(s, dbg); // the strip copies all of sound RAM
    },
    /** The line of each stage in main.s, IF the faintest and WB the strongest. */
    sourceLines(s) {
      const bars = [];
      s.stages.forEach((st, k) => { if (st.file === "main.s") bars.push([st.line, "dbg-s" + k]); });
      return bars;
    },
    focusLine: (s) => (s.stages[4]?.file === "main.s" ? s.stages[4] : s.stages.find((st) => st.file === "main.s"))?.line,
    position: (s) => `frame ${s.frame} · line ${s.scanline}`,
    hereSkip: STAGES,
    /** Shows the tab a stop is about. */
    stopped(stop) {
      if (/^(SPU IRQ|key on|voice \d+ reached)/.test(stop.text)) tab("spu");
      else if (/^GTE/.test(stop.text)) tab("gte");
    },
    close() {
      gpuView.clear();
    },
  };
}

const changed = (name, v, old, width) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(width)}${v}</span>`;

// PSX.cpuSections and the other functions here replace the old view's drawPipeline, drawRegs and
// drawSystem, which Task 6 removes with mountView.
/** The PlayStation as the debugger's session and windows see it. No DOM. */
export const PSX = {
  target: "psx",
  cpu: "R3000A",
  spaces: ["cpu", "vram", "spu"],
  /** The memory window's name for each space. */
  labels: { cpu: "CPU (RAM, scratchpad, BIOS)", vram: "VRAM", spu: "sound RAM" },
  /** Where the memory window starts when its space is chosen. */
  spaceAddress: (space) => (space === "cpu" ? "80010000" : "00000000"),
  kinds: KINDS,
  /** Always on; the SPU window adds the ones its boxes check. */
  alwaysBreak: ["unmapped", "gpufull"],
  /** `{ bios, useBios }`: OpenBIOS (loadBios()'s) and whether to boot through it. */
  options: ({ bios = null, useBios = false } = {}) => (useBios && bios ? { bios } : {}),
  startMessage: ({ bios = null, useBios = false } = {}) => (useBios && bios ? "Booting OpenBIOS: run (F5) to reach the program" : ""),
  /** The CPU window: the pipeline, the registers (changed ones lit) and the system. */
  cpuSections(s, p) {
    const rows = s.stages.map((st) => {
      const where = st.file ? `${st.file}:${st.line}` : st.label || "";
      const delay = st.delay ? ` <span class="t-dim">(delay slot)</span>` : "";
      return `<tr><td class="stage">${st.stage}</td><td>${st.pc ?? ""}</td><td>${esc(st.text ?? "—")}${delay}</td><td class="t-dim">${esc(where)}</td></tr>`;
    });
    rows.push(`<tr><td class="stage">stall</td><td colspan="3">${esc(s.stall ?? "none")}</td></tr>`);
    const wb = s.wbuf.length ? ` · write buffer: ${s.wbuf.map((w) => `${w.addr}=${w.value}`).join(", ")}` : "";
    rows.push(`<tr><td class="stage">bus</td><td colspan="3">${esc(s.bus + wb)}</td></tr>`);
    const regs = Object.entries(s.named).map(([n, v]) => changed(n, v, p?.named[n], 5));
    regs.push(changed("hi", s.hi, p?.hi, 5), changed("lo", s.lo, p?.lo, 5), changed("pc", s.pc, p?.pc, 5));
    regs.push(changed("sr", s.cop0.sr, p?.cop0.sr, 5), changed("cause", s.cop0.cause, p?.cop0.cause, 5), changed("epc", s.cop0.epc, p?.cop0.epc, 5));
    return [
      { title: "Pipeline", html: `<table class="dbg-table">${rows.join("")}</table>` },
      { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
      { title: "System", html: `<pre class="dbg-pre">${esc(systemLines(s).join("\n"))}</pre>` },
    ];
  },
  /** The line of each stage in main.s, IF the faintest and WB the strongest. */
  sourceLines(s) {
    const bars = [];
    s.stages.forEach((st, k) => { if (st.file === "main.s") bars.push([st.line, "dbg-s" + k]); });
    return bars;
  },
  focusLine: (s) => (s.stages[4]?.file === "main.s" ? s.stages[4] : s.stages.find((st) => st.file === "main.s"))?.line,
  position: (s) => `frame ${s.frame} · line ${s.scanline}`,
  hereSkip: STAGES,
  /** The window a stop is about, brought to the front. */
  stopWindow(stop) {
    if (/^(SPU IRQ|key on|voice \d+ reached)/.test(stop.text)) return "psx-spu";
    if (/^GTE/.test(stop.text)) return "psx-gte";
    return null;
  },
};
