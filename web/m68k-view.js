// The 68000 as the debugger shows it, for every machine built on it (the Mega Drive's MD in
// web/md-view.js, the Amiga's AMIGA in web/amiga-view.js): the instruction, its prefetch, the bus
// cycle and the wait, the registers with the changed ones lit, and the lines tinted in the editor.
// `c` is the state's `cpu` object, the shape crate::m68k::state gives every machine. No DOM.

export const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/** A source position's line when it is in main.s, the file the editor shows. */
export const main = (x) => (x?.file === "main.s" ? x.line : undefined);

/** A register's cell, lit when it changed since `old` (undefined: nothing to compare with). */
export const changedCell = (name, v, old) => `<span class="${old !== undefined && old !== v ? "chg" : ""}">${name.padEnd(4)}${v}</span>`;

/** The 68000's sections of the CPU tab: "68000" (exception, instruction, next, bus, wait, SR) and
 *  "Registers" (d0-d7, a0-a7, usp, ssp, pc, sr, ird, irc, changed ones lit). `c` is state.cpu,
 *  `q` the previous state's. */
export function m68kSections(c, q) {
  const where = (x) => (x?.file ? `${x.file}:${x.line}` : "");
  const row = (name, text, at = "") => `<tr><td class="stage">${name}</td><td>${esc(text)}</td><td class="t-dim">${esc(at)}</td></tr>`;
  const rows = [
    ...(c.exception ? [row("exception", c.exception)] : []),
    row("instruction", c.instr ? `${c.instr.pc}  ${c.instr.text}` : "—", where(c.instr)),
    row("next", c.next ? c.next.pc : "—", where(c.next)),
    row("bus", c.bus ?? "idle"),
    row("wait", c.wait ?? "none"),
    row("SR", `${c.sr}  ${c.flags}`),
  ];
  const regs = [];
  c.d.forEach((v, i) => regs.push(changedCell("d" + i, v, q?.d[i])));
  c.a.forEach((v, i) => regs.push(changedCell("a" + i, v, q?.a[i])));
  for (const k of ["usp", "ssp", "pc", "sr", "ird", "irc"]) regs.push(changedCell(k, c[k], q?.[k]));
  return [
    { title: "68000", html: `<table class="dbg-table">${rows.join("")}</table>` },
    { title: "Registers", html: `<div class="dbg-regs">${regs.join("")}</div>` },
  ];
}

/** The instruction's line the strongest, the prefetched one's faintly. */
export function sourceLines(s) {
  const bars = [];
  if (main(s.cpu.next) !== undefined) bars.push([s.cpu.next.line, "dbg-s1"]);
  if (main(s.cpu.instr) !== undefined) bars.push([s.cpu.instr.line, "dbg-s4"]);
  return bars;
}

/** The line the editor follows: the instruction's, else the prefetched one's. */
export const focusLine = (s) => main(s.cpu.instr) ?? main(s.cpu.next);
