//! Atari 2600 (VCS) cartridges: a raw 2 KiB or 4 KiB ROM image.
//!
//! The 6507 has 13 address lines: the cartridge is seen at $1000-$1FFF, and at its mirrors such
//! as $F000-$FFFF, where programs are usually assembled. A 2 KiB cartridge is seen twice in it.
//!
//! The first `.org` that places code picks the size: one in the last 2 KiB of the cartridge area
//! ($F800-$FFFF, or $1800-$1FFF) makes a 2 KiB ROM, any other one in it ($F000-$F7FF) a 4 KiB ROM.
//! Without an `.org` the program starts at $F000 (4 KiB). An `.org` before any code, to name the
//! RAM at $80-$FF with `.rs` (which reserves without emitting), does not count. The image is
//! padded with $FF (`.goto` and `.org` regions too): from the start of the ROM up to a first
//! `.org` that is not at it, and after the code up to the ROM's end.
//!
//! The vectors are the program's to write, in the last 6 bytes: `.goto $FFFA` and
//! `.dw reset, reset, reset` (NMI, RESET, IRQ/BRK; the 6507 has no NMI or IRQ pins).
//!
//! The TIA's and the RIOT's register names of the Stella Programmer's Guide are predefined. The
//! TIA decodes its write registers with A0-A5 and its read registers with A0-A3, so a name of each
//! kind shares an address: VSYNC and CXM0P are both $00.

use crate::asm::Ctx;
use crate::cpu::{mos6502::Mos6502, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Atari2600;

const SYMBOLS: &[(&str, i64)] = &[
    // TIA, write
    ("VSYNC", 0x00),
    ("VBLANK", 0x01),
    ("WSYNC", 0x02),
    ("RSYNC", 0x03),
    ("NUSIZ0", 0x04),
    ("NUSIZ1", 0x05),
    ("COLUP0", 0x06),
    ("COLUP1", 0x07),
    ("COLUPF", 0x08),
    ("COLUBK", 0x09),
    ("CTRLPF", 0x0A),
    ("REFP0", 0x0B),
    ("REFP1", 0x0C),
    ("PF0", 0x0D),
    ("PF1", 0x0E),
    ("PF2", 0x0F),
    ("RESP0", 0x10),
    ("RESP1", 0x11),
    ("RESM0", 0x12),
    ("RESM1", 0x13),
    ("RESBL", 0x14),
    ("AUDC0", 0x15),
    ("AUDC1", 0x16),
    ("AUDF0", 0x17),
    ("AUDF1", 0x18),
    ("AUDV0", 0x19),
    ("AUDV1", 0x1A),
    ("GRP0", 0x1B),
    ("GRP1", 0x1C),
    ("ENAM0", 0x1D),
    ("ENAM1", 0x1E),
    ("ENABL", 0x1F),
    ("HMP0", 0x20),
    ("HMP1", 0x21),
    ("HMM0", 0x22),
    ("HMM1", 0x23),
    ("HMBL", 0x24),
    ("VDELP0", 0x25),
    ("VDELP1", 0x26),
    ("VDELBL", 0x27),
    ("RESMP0", 0x28),
    ("RESMP1", 0x29),
    ("HMOVE", 0x2A),
    ("HMCLR", 0x2B),
    ("CXCLR", 0x2C),
    // TIA, read: the collision latches (bits 7 and 6) and the input ports (bit 7)
    ("CXM0P", 0x00),
    ("CXM1P", 0x01),
    ("CXP0FB", 0x02),
    ("CXP1FB", 0x03),
    ("CXM0FB", 0x04),
    ("CXM1FB", 0x05),
    ("CXBLPF", 0x06),
    ("CXPPMM", 0x07),
    ("INPT0", 0x08),
    ("INPT1", 0x09),
    ("INPT2", 0x0A),
    ("INPT3", 0x0B),
    ("INPT4", 0x0C),
    ("INPT5", 0x0D),
    // RIOT (6532): the ports and the interval timer
    ("SWCHA", 0x280),
    ("SWACNT", 0x281),
    ("SWCHB", 0x282),
    ("SWBCNT", 0x283),
    ("INTIM", 0x284),
    ("TIMINT", 0x285),
    ("TIM1T", 0x294),
    ("TIM8T", 0x295),
    ("TIM64T", 0x296),
    ("T1024T", 0x297),
];

/// Where a program without `.org` starts.
const DEFAULT_ORG: i64 = 0xF000;

/// The ROM size an `.org` at `addr` (in the cartridge area) makes.
fn size_for(addr: i64) -> i64 {
    if addr & 0x1FFF >= 0x1800 {
        0x800
    } else {
        0x1000
    }
}

fn in_cartridge(addr: i64) -> bool {
    (0..=0xFFFF).contains(&addr) && addr & 0x1000 != 0
}

impl Platform for Atari2600 {
    fn name(&self) -> &'static str {
        "atari2600"
    }

    fn description(&self) -> &'static str {
        "Atari 2600 (VCS) cartridge (2K or 4K raw ROM), TIA and RIOT register symbols"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &Mos6502
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.flags.insert("fill", 0xFF);
        ctx.set_org(DEFAULT_ORG, None, Span::default()).expect("no region is open yet");
    }

    fn directive(&self, name: &str, args: &[Operand], _span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        // Watch the `.org`s until the first byte of code: the one that places it starts the ROM.
        // The core directive then does the `.org` itself.
        if name != "org" || !ctx.bytes.is_empty() || args.is_empty() {
            return None;
        }
        let v = match ctx.value(&args[0]) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        if !v.known {
            return None;
        }
        ctx.flags.insert("a26_start", v.v);
        if in_cartridge(v.v) {
            // an .org past the start of the ROM: pad from the start up to it
            let start = v.v & !(size_for(v.v) - 1);
            if start != v.v {
                if let Err(e) = ctx.set_org(start, None, Span::default()) {
                    return Some(Err(e));
                }
                ctx.emit(&vec![0xFF; (v.v - start) as usize]);
            }
        }
        None
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if ctx.bytes.is_empty() {
            return Ok(());
        }
        let first = ctx.flags.get("a26_start").copied().unwrap_or(DEFAULT_ORG);
        if !in_cartridge(first) {
            return Err(ctx.error(
                Span::default(),
                format!(
                    "the program's first byte is at ${:X}, outside the cartridge: start the code with .org $F000 (4K) or .org $F800 (2K)",
                    first
                ),
            ));
        }
        let size = size_for(first) as usize;
        if ctx.bytes.len() > size {
            let hint = if size == 0x800 { ": start it at $F000 for a 4K cartridge" } else { "" };
            return Err(ctx.error(
                Span::default(),
                format!("the program is {} bytes, more than the {}K cartridge it starts{}", ctx.bytes.len(), size / 1024, hint),
            ));
        }
        if ctx.final_pass && ctx.bytes.len() < size - 2 {
            let end = (first & !(size as i64 - 1)) + size as i64;
            ctx.warn(
                Span::default(),
                format!("the ROM ends before its RESET vector at ${:X}: write the vectors with '.goto ${:X}' and '.dw reset, reset, reset'", end - 4, end - 6),
            );
        }
        ctx.bytes.resize(size, 0xFF);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn rom(src: &str) -> Vec<u8> {
        match assemble_str(src, "atari2600", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn four_k() {
        let out = rom(".org $F000\nreset: STA WSYNC\nJMP reset\n.goto $FFFC\n.dw reset, reset");
        assert_eq!(out.len(), 4096);
        assert_eq!(&out[..5], &[0x85, 0x02, 0x4C, 0x00, 0xF0]);
        assert!(out[5..0xFFC].iter().all(|b| *b == 0xFF));
        assert_eq!(&out[0xFFC..], &[0x00, 0xF0, 0x00, 0xF0]);
    }

    #[test]
    fn two_k() {
        let out = rom(".org $F800\nreset: LDA INTIM\nBNE reset\n.goto $FFFC\n.dw reset, reset");
        assert_eq!(out.len(), 2048);
        assert_eq!(&out[..4], &[0xAD, 0x84, 0x02, 0xD0]);
        assert_eq!(&out[0x7FC..], &[0x00, 0xF8, 0x00, 0xF8]);
        // the 13-bit cartridge address works as well
        assert_eq!(rom(".org $1800\nNOP\n.goto $2000").len(), 2048);
    }

    #[test]
    fn default_org_and_padding() {
        // no .org: $F000 and 4K; the end is padded (with a warning about the vectors)
        let out = assemble_str("start: JMP start", "vcs", &NoFs).unwrap();
        assert_eq!(&out.bytes[..3], &[0x4C, 0x00, 0xF0]);
        assert_eq!(out.bytes.len(), 4096);
        assert!(out.bytes[3..].iter().all(|b| *b == 0xFF));
        assert!(out.warnings.iter().any(|w| w.message.contains("RESET vector")), "{:?}", out.warnings);
        // an .org inside the ROM pads from its start
        let out = rom(".org $F900\nNOP\n.goto $FFFA\n.dw 0, $F900, 0");
        assert_eq!(out.len(), 2048);
        assert!(out[..0x100].iter().all(|b| *b == 0xFF));
        assert_eq!(out[0x100], 0xEA);
        assert_eq!(&out[0x7FC..0x7FE], &[0x00, 0xF9]);
    }

    #[test]
    fn ram_org_before_code() {
        let src = ".org $80\nframe: .rs 1\nscore: .rs 2\n.org $F800\nreset: INC frame\nLDA score+1\n.goto $FFFC\n.dw reset, reset";
        let out = rom(src);
        assert_eq!(out.len(), 2048);
        assert_eq!(&out[..4], &[0xE6, 0x80, 0xA5, 0x82]);
    }

    #[test]
    fn too_big_or_outside() {
        let e = assemble_str(".org $F800\n.goto $FFFF\n.dw 1", "a26", &NoFs).unwrap_err().render();
        assert!(e.contains("more than the 2K cartridge"), "{}", e);
        let e = assemble_str(".org $0200\nNOP", "2600", &NoFs).unwrap_err().render();
        assert!(e.contains("outside the cartridge"), "{}", e);
    }

    /// The examples in examples/atari2600 assemble without a warning, with their vectors.
    #[test]
    fn examples() {
        let examples = [
            ("playfield.s", include_str!("../../../../examples/atari2600/playfield.s"), 4096),
            ("players.s", include_str!("../../../../examples/atari2600/players.s"), 4096),
            ("sound.s", include_str!("../../../../examples/atari2600/sound.s"), 2048),
            ("collisions.s", include_str!("../../../../examples/atari2600/collisions.s"), 4096),
        ];
        for (name, src, size) in examples {
            let out = match assemble_str(src, "atari2600", &NoFs) {
                Ok(o) => o,
                Err(f) => panic!("{}: {}", name, f.render()),
            };
            assert!(out.warnings.is_empty(), "{}: {:?}", name, out.warnings);
            assert_eq!(out.bytes.len(), size, "{}", name);
            let reset = u16::from_le_bytes([out.bytes[size - 4], out.bytes[size - 3]]) as usize;
            assert_eq!(reset & 0xF000, 0xF000, "{}: RESET at ${:X}", name, reset);
            assert_eq!(out.bytes[reset & (size - 1)], 0x78, "{}: RESET starts with SEI", name);
        }
    }

    #[test]
    fn registers() {
        let out = rom(".org $F000\nSTA VSYNC\nSTA HMOVE\nBIT CXM0P\nLDA INPT4\nSTA TIM64T\nSTA T1024T\nLDA SWCHA\n.goto $FFFC\n.dw $F000, $F000");
        assert_eq!(
            &out[..18],
            &[0x85, 0x00, 0x85, 0x2A, 0x24, 0x00, 0xA5, 0x0C, 0x8D, 0x96, 0x02, 0x8D, 0x97, 0x02, 0xAD, 0x80, 0x02, 0xFF]
        );
    }
}
