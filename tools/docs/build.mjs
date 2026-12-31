// Builds the hardware reference documents in docs/reference from tools/docs/data:
//
//   node tools/docs/build.mjs           writes docs/reference/*.md, and a copy for the playground
//                                       in web/reference (not committed, like web/pkg)
//   node tools/docs/build.mjs --check   fails if a document is out of date or the data is wrong
//
// Every example in the CPU data is assembled with the same WebAssembly assembler the
// playground uses (build it with tools/build-web.sh), so the syntax shown is what the
// assembler accepts and the byte counts are what it emits. The check also fails when the
// assembler knows a mnemonic that the data does not document. Cycle counts and memory maps
// are data, with their sources listed in each document.

import { readFileSync, writeFileSync, readdirSync, mkdirSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const dataDir = join(root, "tools", "docs", "data");
const outDir = join(root, "docs", "reference");
const webDir = join(root, "web", "reference");
const pkg = join(root, "web", "pkg");
const wasm = await import("file://" + join(pkg, "necro_wasm.js").replace(/\\/g, "/"));
await wasm.default({ module_or_path: readFileSync(join(pkg, "necro_wasm_bg.wasm")) });

const load = (kind, name) => JSON.parse(readFileSync(join(dataDir, kind, name + ".json"), "utf8"));
const list = (kind) => readdirSync(join(dataDir, kind)).filter((f) => f.endsWith(".json")).map((f) => f.slice(0, -5)).sort();

const errors = [];
const hex = (v, digits) => "$" + (v >>> 0).toString(16).toUpperCase().padStart(digits, "0");
const cell = (s) => String(s ?? "").replace(/\|/g, "\\|").replace(/\n/g, "<br>");
const code = (s) => (s ? "`" + String(s).replace(/`/g, "") + "`" : "");

function table(columns, rows) {
  return [
    "| " + columns.join(" | ") + " |",
    "|" + columns.map(() => "---").join("|") + "|",
    ...rows.map((r) => "| " + r.map(cell).join(" | ") + " |"),
  ].join("\n");
}

const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

// ------------------------------------------------------------------ CPU sections

const cpuCache = new Map();

/** Assembles every form of a CPU's data; returns it with .bytes filled in. */
function checkCpu(name) {
  if (cpuCache.has(name)) return cpuCache.get(name);
  const cpu = load("cpu", name);
  const target = cpu.target || name;
  const setup = cpu.setup || "";
  const base = wasm.assemble(setup, target, {});
  if (!base.ok) errors.push(`${name}: the setup does not assemble: ${base.diagnostics.map((d) => d.text).join("; ")}`);
  const baseLen = base.ok ? base.bytes.length : 0;
  const documented = new Set();
  for (const g of cpu.groups) {
    for (const ins of g.instructions) {
      for (const m of ins.mnemonics || [ins.mnemonic]) documented.add(m.toUpperCase());
      for (const f of ins.forms) {
        const lines = (f.example || f.syntax).split("\n");
        const r = wasm.assemble(setup + "\n" + lines.map((l) => "    " + l).join("\n") + "\n", target, {});
        if (!r.ok) {
          errors.push(`${name}: '${f.example || f.syntax}' (${ins.mnemonic}) does not assemble: ${r.diagnostics.map((d) => d.text).join("; ")}`);
          f.bytes = "?";
        } else {
          const n = r.bytes.length - baseLen;
          if (f.size !== undefined && f.size !== n) errors.push(`${name}: '${f.example || f.syntax}' is ${n} bytes, the data says ${f.size}`);
          f.bytes = f.bytesText || String(n);
          if (lines.length === 1) f.encoding = Array.from(r.bytes.slice(baseLen), (b) => b.toString(16).padStart(2, "0")).join("");
        }
      }
    }
  }
  const ignore = new Set((cpu.ignore || []).map((m) => m.toUpperCase()));
  const missing = [...new Set(wasm.mnemonics(target))].filter((m) => !documented.has(m.toUpperCase()) && !ignore.has(m.toUpperCase()));
  if (missing.length) errors.push(`${name}: mnemonics the assembler knows but the data does not document: ${missing.join(" ")}`);
  cpuCache.set(name, cpu);
  return cpu;
}

function cpuSection(name, { level = 2, role = "", clock = "" } = {}) {
  const cpu = checkCpu(name);
  const h = "#".repeat(level);
  const out = [`${h} ${cpu.title}${role ? " — " + role : ""}`, ""];
  if (cpu.summary) out.push(cpu.summary, "");
  if (clock) out.push(`On this machine: ${clock}`, "");
  out.push(`Assembler target: ${code(cpu.target || name)}.`, "");
  if (cpu.registers) out.push(`${h}# Registers`, "", table(["Register", "Size", "Use"], cpu.registers.map((r) => [code(r.name), r.size, r.use])), "");
  if (cpu.flags) out.push(`${h}# Flags`, "", table(["Flag", "Name", "Meaning"], cpu.flags.map((f) => [code(f.name), f.title, f.meaning])), "");
  if (cpu.syntaxNotes?.length) out.push(`${h}# Syntax`, "", ...cpu.syntaxNotes.map((n) => "- " + n), "");
  out.push(`${h}# Timing`, "", ...(cpu.timing || []).map((n) => "- " + n), "");
  for (const t of cpu.tables || []) out.push(`${h}# ${t.title}`, "", ...(t.notes ? [t.notes, ""] : []), table(t.columns, t.rows), "");
  out.push(`${h}# Instructions`, "");
  const flagsCol = cpu.groups.some((g) => g.instructions.some((i) => i.flags !== undefined));
  for (const g of cpu.groups) {
    out.push(`${h}## ${g.title}`, "");
    if (g.notes) out.push(g.notes, "");
    const rows = [];
    for (const ins of g.instructions) {
      ins.forms.forEach((f, i) => {
        const r = [i === 0 ? "**" + ins.mnemonic + "**" : "", code(f.syntax), f.bytes, f.cycles];
        if (flagsCol) r.push(i === 0 ? code(ins.flags ?? "") : "");
        r.push(i === 0 ? [ins.description, f.notes].filter(Boolean).join(" — ") : f.notes || "");
        rows.push(r);
      });
    }
    const cols = ["Instruction", "Syntax", "Bytes", cpu.cycleUnit || "Cycles"];
    if (flagsCol) cols.push(cpu.flagsTitle || "Flags");
    cols.push("Description");
    out.push(table(cols, rows), "");
  }
  return { text: out.join("\n"), sources: cpu.sources || [] };
}

// ------------------------------------------------------------------ platform documents

function platformDoc(name) {
  const p = load("platform", name);
  const out = [`# ${p.title}`, "", `*Generated by tools/docs/build.mjs from tools/docs/data; do not edit by hand.*`, ""];
  if (p.summary) out.push(p.summary, "");
  out.push(`Assembler target: ${code(name)}.`, "");
  out.push("## Contents", "");
  const toc = ["Hardware", "Memory maps", "Hardware registers", ...p.cpus.map((c) => checkCpu(c.cpu).title + (c.role ? " — " + c.role : "")), "Sources"];
  if (p.notes?.length) toc.splice(3, 0, "Programming notes");
  for (const t of toc) out.push(`- [${t}](#${slug(t)})`);
  out.push("");

  out.push("## Hardware", "", table(["Part", "Details"], p.hardware.map((x) => [x.part, x.details])), "");

  out.push("## Memory maps", "");
  const digits = p.addressDigits || 4;
  for (const m of p.memoryMaps) {
    out.push(`### ${m.title}`, "");
    if (m.notes) out.push(m.notes, "");
    const d = m.addressDigits || digits;
    out.push(table(["Start", "End", "Size", "Contents"], m.regions.map((r) => {
      const s = parseInt(r.start), e = parseInt(r.end);
      return [code(hex(s, d)), code(hex(e, d)), sizeText((e - s + 1) * (m.unit || 1)), r.name + (r.notes ? " — " + r.notes : "")];
    })), "");
  }

  // the assembler's predefined names, with the data's descriptions
  const syms = wasm.symbols(name);
  out.push("## Hardware registers", "");
  if (!syms.length) out.push("The assembler predefines no register names for this target.", "");
  else {
    out.push(`The assembler predefines these ${syms.length} names for the ${code(name)} target (your own labels take precedence).`, "");
    const desc = p.registers || {};
    for (const k of Object.keys(desc)) if (!syms.some(([n]) => n === k)) errors.push(`${name}: register '${k}' is described but the assembler does not define it`);
    const groups = p.registerGroups || [{ title: "", from: 0, to: 0xffffffff }];
    const rd = p.registerDigits || digits;
    const placed = new Set();
    for (const g of groups) {
      const lo = parseInt(g.from), hi = parseInt(g.to);
      const rows = syms.filter(([n, v]) => !placed.has(n) && (v >>> 0) >= lo && (v >>> 0) <= hi).sort((a, b) => (a[1] >>> 0) - (b[1] >>> 0) || a[0].localeCompare(b[0]));
      if (!rows.length) continue;
      rows.forEach(([n]) => placed.add(n));
      if (g.title) out.push(`### ${g.title}`, "");
      if (g.notes) out.push(g.notes, "");
      out.push(table(["Name", "Value", "Description"], rows.map(([n, v]) => [code(n), code(hex(v, g.digits || rd)), desc[n] || ""])), "");
    }
    const rest = syms.filter(([n]) => !placed.has(n));
    if (rest.length) errors.push(`${name}: registers outside every register group: ${rest.map((r) => r[0]).join(" ")}`);
    if (p.requireRegisterDescriptions) {
      const undescribed = syms.filter(([n]) => !desc[n]).map((r) => r[0]);
      if (undescribed.length) errors.push(`${name}: registers without a description: ${undescribed.join(" ")}`);
    }
  }

  if (p.notes?.length) {
    out.push("## Programming notes", "");
    for (const n of p.notes) out.push(`### ${n.title}`, "", n.text, "");
  }

  const sources = [...(p.sources || [])];
  for (const c of p.cpus) {
    const s = cpuSection(c.cpu, { role: c.role, clock: c.clock });
    out.push(s.text);
    for (const x of s.sources) if (!sources.includes(x)) sources.push(x);
  }
  out.push("## Sources", "", ...sources.map((s) => "- " + s), "");
  return out.join("\n").replace(/\n{3,}/g, "\n\n");
}

function sizeText(n) {
  if (n >= 1 << 20 && n % (1 << 20) === 0) return `${n >> 20} MiB`;
  if (n >= 1024 && n % 1024 === 0) return `${n >> 10} KiB`;
  return `${n} B`;
}

// ------------------------------------------------------------------ main

const check = process.argv.includes("--check");
const only = process.argv.slice(2).filter((a) => !a.startsWith("--"));
const platforms = list("platform").filter((p) => !only.length || only.includes(p));
const docs = new Map();
for (const p of platforms) docs.set(p + ".md", platformDoc(p));
if (!only.length) {
  for (const c of list("cpu")) checkCpu(c); // CPUs no platform uses are still checked
  const idx = ["# Hardware reference", "", "*Generated by tools/docs/build.mjs; do not edit by hand.*", "",
    "One document per target: the hardware, its memory maps, the register names the assembler predefines, and every instruction of its CPUs with the syntax the assembler accepts, its size and its timing.", "",
    table(["Target", "Document", "CPUs"], platforms.map((p) => {
      const d = load("platform", p);
      return [code(p), `[${d.title}](${p}.md)`, d.cpus.map((c) => checkCpu(c.cpu).title).join(", ")];
    })), "",
    "Regenerate with `node tools/docs/build.mjs`; `node tools/docs/build.mjs --check` (also run by `node tools/web/run_tests.mjs`) assembles every example and fails if a document is stale.", ""];
  docs.set("README.md", idx.join("\n"));
}

if (errors.length) {
  console.error(errors.map((e) => "error: " + e).join("\n"));
  process.exit(1);
}
let stale = 0;
mkdirSync(outDir, { recursive: true });
for (const [f, text] of docs) {
  const path = join(outDir, f);
  const old = existsSync(path) ? readFileSync(path, "utf8").replace(/\r\n/g, "\n") : null;
  if (old === text) continue;
  if (check) { console.error(`stale: docs/reference/${f}`); stale++; }
  else { writeFileSync(path, text); console.log(`wrote docs/reference/${f}`); }
}
if (!check) {
  // The playground's Reference window reads web/reference: the documents, and for every
  // assembler target the document and section that describe it.
  mkdirSync(webDir, { recursive: true });
  for (const [f, text] of docs) writeFileSync(join(webDir, f), text);
  if (!only.length) {
    const targets = {};
    // A CPU target several platforms share opens the first one's document (alphabetically), but
    // these are pinned, so a platform added later can't move them: `6502` is the Apple II's,
    // the plain NMOS part with decimal mode (the NES's 2A03 has none).
    const PINNED = { "6502": "apple2" };
    const sectionOf = (p, c) => {
      const cpu = checkCpu(c.cpu);
      return { target: cpu.target || c.cpu, section: slug(cpu.title + (c.role ? " — " + c.role : "")) };
    };
    for (const p of platforms) {
      targets[p] = { doc: p };
      for (const c of load("platform", p).cpus) {
        const { target: t, section } = sectionOf(p, c);
        if (PINNED[t] === undefined) targets[t] ??= { doc: p, section };
      }
    }
    for (const [t, p] of Object.entries(PINNED)) {
      const c = load("platform", p).cpus.find((c) => sectionOf(p, c).target === t);
      if (!c) throw new Error(`${t} is pinned to ${p}, which has no such CPU`);
      targets[t] = { doc: p, section: sectionOf(p, c).section };
    }
    const titles = Object.fromEntries(platforms.map((p) => [p, load("platform", p).title]));
    // The cycle table behind the playground's listing: every single-line form with the bytes
    // its example assembles to, and which CPUs each target's code runs on (the first by default).
    const cycles = { cpus: {}, targets: {} };
    for (const c of list("cpu")) {
      const cpu = checkCpu(c);
      const forms = [];
      for (const g of cpu.groups) for (const ins of g.instructions) for (const f of ins.forms) {
        if (f.encoding && f.cycles) forms.push([(ins.mnemonics || [ins.mnemonic]).join(", "), f.syntax || f.example, f.encoding, String(f.cycles), f.example || f.syntax]);
      }
      // the placeholders of the examples: names the setup defines (imm, zp, label…)
      const placeholders = [...(cpu.setup || "").matchAll(/^\s*([A-Za-z_][\w]*)\s*(?:=|:)/gm)].map((m) => m[1]);
      cycles.cpus[cpu.target || c] = { title: cpu.title, unit: cpu.cycleUnit || "Cycles", placeholders, forms };
    }
    for (const p of platforms) cycles.targets[p] = load("platform", p).cpus.map((c) => checkCpu(c.cpu).target || c.cpu);
    for (const t of Object.keys(cycles.cpus)) cycles.targets[t] ??= [t];
    writeFileSync(join(webDir, "cycles.json"), JSON.stringify(cycles) + "\n");
    writeFileSync(join(webDir, "index.json"), JSON.stringify({ titles, targets }, null, 1) + "\n");
  }
  console.log(`wrote web/reference (${docs.size} documents)`);
}
if (check && stale) process.exit(1);
if (check) console.log(`docs/reference: ${docs.size} documents up to date`);
