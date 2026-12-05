// iNES headers and cartridge skeletons for the common mappers. Pure functions (no DOM).
//
// iNES 1.0 header (16 bytes, written by the nes platform's .cartridge directives):
//   0-3  "NES" $1A
//   4    PRG ROM size in 16 KiB units        .cartridge_prg_roms n
//   5    CHR ROM size in 8 KiB units (0: CHR RAM)   .cartridge_chr_roms n
//   6    bits 4-7 mapper low nibble, bit 3 four-screen, bit 1 battery-backed PRG RAM at $6000,
//        bit 0 vertical mirroring            .cartridge_mapper n, .cartridge_mirroring 0/1/2,
//                                            .cartridge_battery 0/1
//   7    bits 4-7 mapper high nibble
// In the source the PRG banks come one after another (`.org $8000 $BFFF` and so on, each padded
// to its end), then the CHR banks (`.org $0000 $1FFF` each).

import { syntax } from "../core.js";

const I = "        ";
const asm = (lines) => lines.map((l) => (l === "" || /^[A-Za-z_.@][\w.@]*:/.test(l) || /^;/.test(l) || /^\w+\s*=/.test(l) ? l : I + l)).join("\n");

export const MAPPERS = [
  { id: 0, name: "NROM", prg: [1, 2], chr: [1, 0], mirroring: "header",
    layout: ["PRG: 16 KiB (mirrored at $8000 and $C000) or 32 KiB at $8000-$FFFF, no switching", "CHR: 8 KiB ROM at $0000-$1FFF", "Mirroring: soldered (header)"] },
  { id: 1, name: "MMC1 (SxROM)", prg: [2, 4, 8, 16, 32], chr: [0, 1, 2, 4, 8, 16], mirroring: "mapper", ram: true,
    layout: ["PRG: 16 KiB switchable at $8000, last 16 KiB fixed at $C000 (mode 3; also 32 KiB mode)", "CHR: two 4 KiB or one 8 KiB bank, ROM or 8 KiB RAM", "Mirroring: set by the mapper (control register)", "Registers: 5 serial writes to $8000 (control), $A000/$C000 (CHR), $E000 (PRG); $80 resets", "PRG RAM: 8 KiB at $6000 (battery-backed if set)"] },
  { id: 2, name: "UxROM", prg: [2, 4, 8, 16], chr: [0], mirroring: "header",
    layout: ["PRG: 16 KiB switchable at $8000, last 16 KiB fixed at $C000", "CHR: 8 KiB RAM", "Mirroring: soldered (header)", "Register: write the bank to $8000-$FFFF (bus conflicts on UNROM: over a byte holding the same value)"] },
  { id: 3, name: "CNROM", prg: [1, 2], chr: [1, 2, 4], mirroring: "header",
    layout: ["PRG: 16 or 32 KiB fixed", "CHR: 8 KiB switchable at $0000-$1FFF (up to 32 KiB)", "Mirroring: soldered (header)", "Register: write the CHR bank to $8000-$FFFF (bus conflicts)"] },
  { id: 4, name: "MMC3 (TxROM)", prg: [2, 4, 8, 16, 32], chr: [0, 1, 2, 4, 8, 16, 32], mirroring: "mapper", ram: true,
    layout: ["PRG: 8 KiB banks: R6 at $8000, R7 at $A000, the second-last fixed at $C000, the last at $E000", "CHR: R0/R1 2 KiB at $0000/$0800, R2-R5 1 KiB at $1000-$1C00 (or swapped)", "Mirroring: $A000 (0 vertical, 1 horizontal)", "Registers: $8000 bank select, $8001 bank data, $C000-$E001 scanline IRQ", "PRG RAM: 8 KiB at $6000"] },
  { id: 7, name: "AxROM", prg: [2, 4, 8, 16], chr: [0], mirroring: "single",
    layout: ["PRG: 32 KiB switchable at $8000-$FFFF (every bank needs its vectors and reset stub)", "CHR: 8 KiB RAM", "Mirroring: single screen, picked by bit 4 of the bank register", "Register: write to $8000-$FFFF: bits 0-2 PRG bank, bit 4 nametable (AOROM has bus conflicts)"] },
];

export const mapperById = (id) => MAPPERS.find((m) => m.id === id) || MAPPERS[0];

/** The 16 header bytes .cartridge writes for these settings (for checking). */
export function headerBytes({ mapper = 0, prg = 2, chr = 1, mirroring = 0, battery = false }) {
  const b = new Uint8Array(16);
  b.set([0x4E, 0x45, 0x53, 0x1A, prg, chr]);
  b[6] = ((mapper & 15) << 4) | (mirroring === 1 ? 1 : mirroring === 2 ? 8 : 0) | (battery ? 2 : 0);
  b[7] = mapper & 0xF0;
  return b;
}

/**
 * The header directives and, with skeleton, the PRG and CHR banks with startup code and vectors.
 * st: { mapper, prg, chr, mirroring (0 horizontal, 1 vertical, 2 four-screen), battery, skeleton, chrFile }
 */
export function inesSource(target, st) {
  const s = syntax(target);
  const m = mapperById(st.mapper);
  const prg = st.prg, chr = st.chr;
  const mirName = ["horizontal", "vertical", "four-screen"][st.mirroring] || "horizontal";
  const out = [
    s.comment(`iNES header: mapper ${m.id} (${m.name}), ${prg} x 16 KiB PRG ROM, ${chr ? `${chr} x 8 KiB CHR ROM` : "CHR RAM"}, ${m.mirroring === "header" || st.mirroring === 2 ? mirName + " mirroring" : "mirroring set by the mapper"}${st.battery ? ", battery-backed RAM at $6000" : ""}`),
    ".cartridge",
    `.cartridge_prg_roms ${prg}`,
    `.cartridge_chr_roms ${chr}`,
    `.cartridge_mapper ${m.id}`,
    `.cartridge_mirroring ${m.mirroring === "single" ? 0 : st.mirroring | 0}`,
    `.cartridge_battery ${st.battery ? 1 : 0}`,
  ];
  if (!st.skeleton) return out.join("\n") + "\n";
  out.push("");

  const vectors = (nmi = "nmi", reset = "reset", irq = "irq") => [".goto $FFFA", `.dw ${nmi}, ${reset}, ${irq}`];
  const startup = startupCode(m, st);
  if (m.id === 0 || m.id === 3) {
    out.push(`; PRG: ${prg * 16} KiB at $${prg === 1 ? "C000" : "8000"}-$FFFF`, `.org $${prg === 1 ? "C000" : "8000"} $FFFF`, startup, "", ...vectors());
  } else if (m.id === 1 || m.id === 2) {
    for (let i = 0; i < prg - 1; i++) out.push(`; PRG bank ${i}: switched in at $8000`, ".org $8000 $BFFF", `bank${i}:`, "");
    out.push(`; PRG bank ${prg - 1}: fixed at $C000`, ".org $C000 $FFFF", startup, "", ...vectors());
  } else if (m.id === 4) {
    const n = prg * 2;
    for (let i = 0; i < n - 2; i++) out.push(`; PRG bank ${i} (8 KiB): switched in at $8000 by R6 (assemble at $A000 for R7)`, ".org $8000 $9FFF", `bank${i}:`, "");
    out.push(`; PRG bank ${n - 2}: fixed at $C000`, ".org $C000 $DFFF", `bank${n - 2}:`, "");
    out.push(`; PRG bank ${n - 1}: fixed at $E000`, ".org $E000 $FFFF", startup, "", ...vectors());
  } else if (m.id === 7) {
    const n = prg / 2;
    for (let i = 0; i < n; i++) {
      out.push(`; PRG bank ${i} (32 KiB) at $8000-$FFFF. The bank at power-on is unknown, so every bank has the`,
        "; same stub at $FFE0 that maps bank 0 and jumps to reset.", ".org $8000 $FFFF");
      if (i === 0) out.push(startup);
      else out.push(`bank${i}:`);
      out.push("", asm([
        ".goto $FFE0",
        `ax_stub${i}:`,
        "SEI",
        "LDA #0",
        `STA ax_zero${i}           ; bank 0, nametable 0 (written over a 0: no bus conflict)`,
        "JMP reset",
        `ax_zero${i}:`,
        ".db 0",
        `ax_rti${i}:`,
        "RTI",
      ]), ...vectors(i === 0 ? "nmi" : `ax_rti${i}`, `ax_stub${i}`, i === 0 ? "irq" : `ax_rti${i}`), "");
    }
  }
  for (let k = 0; k < chr; k++) {
    out.push("", `; CHR bank ${k}: 8 KiB of pattern tables`, ".org $0000 $1FFF");
    if (k === 0 && st.chrFile) out.push(`.incbin "${st.chrFile}"`);
  }
  return out.join("\n") + "\n";
}

function startupCode(m, st) {
  const L = [
    "reset:",
    "SEI",
    "CLD",
    "LDX #$40",
    "STX $4017               ; no APU frame IRQ",
    "LDX #$FF",
    "TXS",
    "INX                     ; X = 0",
    "STX $2000               ; no NMI",
    "STX $2001               ; rendering off",
    "STX $4010               ; no DMC IRQ",
  ];
  if (m.id === 1) {
    // control: mirroring (2 vertical, 3 horizontal), PRG mode 3 (fix the last bank at $C000), 8 KiB CHR
    const ctrl = (st.mirroring === 1 ? 2 : 3) | 0x0C;
    L.push("LDA #$80", "STA $8000               ; reset the MMC1 shift register",
      `LDA #$${ctrl.toString(16).toUpperCase().padStart(2, "0")}                ; control: ${st.mirroring === 1 ? "vertical" : "horizontal"} mirroring, last bank fixed at $C000, 8 KiB CHR`,
      "JSR mmc1_control", "LDA #0", "JSR mmc1_prg");
  } else if (m.id === 4) {
    L.push("STX $E000               ; no scanline IRQ",
      `LDA #${st.mirroring === 1 ? 0 : 1}`, `STA $A000               ; ${st.mirroring === 1 ? "vertical" : "horizontal"} mirroring`,
      "LDX #6", "LDA #0", "JSR mmc3_bank             ; bank 0 at $8000", "LDX #7", "LDA #1", "JSR mmc3_bank             ; bank 1 at $A000", "LDX #0");
  } else if (m.id === 2 || m.id === 3) {
    L.push("TXA", "JSR bank_switch", "LDX #0");
  }
  L.push(
    "BIT $2002",
    ".vblank1:",
    "BIT $2002               ; wait for the PPU to warm up",
    "BPL .vblank1",
    "TXA",
    ".clear:",
    "STA $0000,X             ; clear the RAM",
    "STA $0100,X",
    "STA $0300,X",
    "STA $0400,X",
    "STA $0500,X",
    "STA $0600,X",
    "STA $0700,X",
    "INX",
    "BNE .clear",
    "LDA #$FF",
    ".hide:",
    "STA $0200,X             ; the OAM buffer: every sprite off screen",
    "INX",
    "BNE .hide",
    ".vblank2:",
    "BIT $2002",
    "BPL .vblank2",
    "",
    "main:",
    "JMP main",
    "",
    "nmi:",
    "RTI",
    "",
    "irq:",
    "RTI",
  );
  if (m.id === 1) {
    L.push("", "; A -> the MMC1 control register, a bit a write ($8000-$9FFF)", "mmc1_control:",
      ...Array.from({ length: 5 }, (_, i) => (i < 4 ? ["STA $8000", "LSR A"] : ["STA $8000"])).flat(), "RTS",
      "", "; A = the 16 KiB bank for $8000 ($E000-$FFFF)", "mmc1_prg:",
      ...Array.from({ length: 5 }, (_, i) => (i < 4 ? ["STA $E000", "LSR A"] : ["STA $E000"])).flat(), "RTS");
  } else if (m.id === 4) {
    L.push("", "; X = bank register (0-7), A = bank", "mmc3_bank:", "STX $8000", "STA $8001", "RTS");
  } else if (m.id === 2 || m.id === 3) {
    const n = m.id === 2 ? st.prg : Math.max(1, st.chr);
    L.push("", `; A = the ${m.id === 2 ? "16 KiB PRG bank for $8000" : "8 KiB CHR bank"}; written over a table byte holding the`,
      "; same value, because the ROM drives the bus too (bus conflicts)", "bank_switch:", "TAY", "STA bank_values,Y", "RTS",
      "bank_values:", `.db ${Array.from({ length: n }, (_, i) => i).join(", ")}`);
  }
  return asm(L);
}
