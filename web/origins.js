// Programs generated from another source (Ghoul, with `.srcline`): from the listing to the lines
// they were generated from. No DOM and no imports: the playground's debugger (web/debugger.js) and
// VS Code's (editors/vscode/dap/session.mjs) share it.

/** Whether a line of assembly is data, or something for the assembler, and not an instruction. */
const isData = (text) => /^\s*(?:[\w.$@]+:+\s*)?(?:\.\w|(?:d[cs]|dcb)\.|incbin\b)/i.test(text);

/** For a program generated from another source (`.srcline`): line of `file` -> where each separate run
 * of its code starts, as the listing's entries. `asm` is the generated source, whose lines the entries give;
 * a line that gave only data has no code. */
export function originRuns(listing, file, asm) {
  const text = asm.split("\n"), m = new Map();
  let last = null; // the entry before, when it is code of `file`
  for (const e of listing || []) {
    if (!(e.length > 0)) continue;
    const code = e.originFile === file && !isData(text[e.line - 1] ?? "");
    const goesOn = code && last?.originLine === e.originLine && last.section === e.section && last.address + last.length === e.address;
    if (code && !goesOn) m.set(e.originLine, [...(m.get(e.originLine) ?? []), e]);
    last = code ? e : null;
  }
  return m;
}

/** The origin `{ file, line }` of line `line` of the generated assembly, `asmFile`, in a state, or null. */
export function originAt(s, line, asmFile = "main.s") {
  const o = s?.origins?.find((x) => x.file === asmFile && x.line === line);
  return o ? { file: o.originFile, line: o.originLine } : null;
}
