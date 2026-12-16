//! Apple II / II+ programs, as DOS 3.3 binary files ("B" files, what `BLOAD` reads).
//!
//! The file is the load address (16 bits, little-endian), the length (likewise), then the bytes.
//! The load address is the first `.org` that places code, or $0803 without one (just past the
//! start of the BASIC program area, $0801). The header is not part of the address space: the
//! code is assembled for the load address. Everything must fit the 48 KiB of RAM below $C000.
//!
//! The soft switches of the Apple II Reference Manual are predefined: reading or writing one
//! flips the video mode, clicks the speaker or clears the keyboard strobe. Reading KBD gives the
//! last key with bit 7 set until KBDSTRB is accessed.

use crate::asm::Ctx;
use crate::cpu::{mos6502::Mos6502, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Apple2;

const SYMBOLS: &[(&str, i64)] = &[
    ("KBD", 0xC000),
    ("KBDSTRB", 0xC010),
    ("TAPEOUT", 0xC020),
    ("SPKR", 0xC030),
    ("STROBE", 0xC040),
    ("TXTCLR", 0xC050),
    ("TXTSET", 0xC051),
    ("MIXCLR", 0xC052),
    ("MIXSET", 0xC053),
    ("LOWSCR", 0xC054),
    ("HISCR", 0xC055),
    ("LORES", 0xC056),
    ("HIRES", 0xC057),
    ("CLRAN0", 0xC058),
    ("SETAN0", 0xC059),
    ("CLRAN1", 0xC05A),
    ("SETAN1", 0xC05B),
    ("CLRAN2", 0xC05C),
    ("SETAN2", 0xC05D),
    ("CLRAN3", 0xC05E),
    ("SETAN3", 0xC05F),
    ("TAPEIN", 0xC060),
    ("BUTN0", 0xC061),
    ("BUTN1", 0xC062),
    ("BUTN2", 0xC063),
    ("PADDL0", 0xC064),
    ("PADDL1", 0xC065),
    ("PADDL2", 0xC066),
    ("PADDL3", 0xC067),
    ("PTRIG", 0xC070),
];

/// Where a program without `.org` is loaded.
const DEFAULT_LOAD: i64 = 0x0803;
const HEADER: usize = 4;
const RAM_END: i64 = 0xC000;

impl Platform for Apple2 {
    fn name(&self) -> &'static str {
        "apple2"
    }

    fn description(&self) -> &'static str {
        "Apple II+ DOS 3.3 binary file (load address and length header), soft switch symbols"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &Mos6502
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(DEFAULT_LOAD, None, Span::default()).expect("no region is open yet");
        // the header, filled in by `finish`; it is not in the address space
        ctx.emit(&[0; HEADER]);
        ctx.skip(-(HEADER as i64));
    }

    fn directive(&self, name: &str, args: &[Operand], _span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        // the `.org` before the first byte of code is the load address; the core does the rest
        if name == "org" && ctx.bytes.len() == HEADER && !args.is_empty() {
            match ctx.value(&args[0]) {
                Ok(v) if v.known => {
                    ctx.flags.insert("a2_load", v.v);
                }
                Ok(_) => {}
                Err(e) => return Some(Err(e)),
            }
        }
        None
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        let load = ctx.flags.get("a2_load").copied().unwrap_or(DEFAULT_LOAD);
        let len = ctx.bytes.len() - HEADER;
        if !(0..RAM_END).contains(&load) || load + len as i64 > RAM_END {
            return Err(ctx.error(
                Span::default(),
                format!("the program is loaded at ${:04X} and is {} bytes: it must fit in the RAM, $0000-$BFFF", load, len),
            ));
        }
        ctx.bytes[0..2].copy_from_slice(&(load as u16).to_le_bytes());
        ctx.bytes[2..4].copy_from_slice(&(len as u16).to_le_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn bin(src: &str) -> Vec<u8> {
        match assemble_str(src, "apple2", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn header_and_load_address() {
        let out = bin(".org $6000\nstart: LDA KBD\nBPL start\nSTA KBDSTRB\nJMP start");
        assert_eq!(&out[..4], &[0x00, 0x60, 11, 0]);
        assert_eq!(&out[4..], &[0xAD, 0x00, 0xC0, 0x10, 0xFB, 0x8D, 0x10, 0xC0, 0x4C, 0x00, 0x60]);
    }

    #[test]
    fn default_load_address() {
        let out = assemble_str("start: BIT SPKR\nJMP start", "appleii", &NoFs).unwrap();
        assert_eq!(out.bytes, [0x03, 0x08, 6, 0, 0x2C, 0x30, 0xC0, 0x4C, 0x03, 0x08]);
        assert!(out.symbols.contains(&("start".to_string(), 0x0803)));
    }

    #[test]
    fn zero_page_names_before_the_code() {
        // an .org and reserved bytes before any code do not move the load address...
        let out = bin(".org $06\nptr: .rs 2\n.org $0C00\nLDA (ptr),Y");
        assert_eq!(out, [0x00, 0x0C, 2, 0, 0xB1, 0x06]);
        // ...and an empty program is just the header
        assert_eq!(bin(""), [0x03, 0x08, 0, 0]);
    }

    #[test]
    fn must_fit_in_ram() {
        let e = assemble_str(".org $BFFE\nNOP\nNOP\nNOP", "apple2plus", &NoFs).unwrap_err().render();
        assert!(e.contains("must fit in the RAM"), "{}", e);
        assert!(assemble_str(".org $BFFE\nNOP\nNOP", "apple2", &NoFs).is_ok());
    }

    /// The examples in examples/apple2 assemble without a warning, load at $0803 and end below
    /// hi-res page 1 ($2000), which hires.s draws in.
    #[test]
    fn examples() {
        let examples = [
            ("text.s", include_str!("../../../../examples/apple2/text.s")),
            ("lores.s", include_str!("../../../../examples/apple2/lores.s")),
            ("hires.s", include_str!("../../../../examples/apple2/hires.s")),
            ("speaker.s", include_str!("../../../../examples/apple2/speaker.s")),
            ("keyboard.s", include_str!("../../../../examples/apple2/keyboard.s")),
        ];
        for (name, src) in examples {
            let out = match assemble_str(src, "apple2", &NoFs) {
                Ok(o) => o,
                Err(f) => panic!("{}: {}", name, f.render()),
            };
            assert!(out.warnings.is_empty(), "{}: {:?}", name, out.warnings);
            assert_eq!(&out.bytes[..2], &[0x03, 0x08], "{}", name);
            let len = u16::from_le_bytes([out.bytes[2], out.bytes[3]]) as usize;
            assert_eq!(len, out.bytes.len() - 4, "{}", name);
            assert!(0x0803 + len <= 0x2000, "{}: {} bytes run into hi-res page 1", name, len);
        }
    }

    #[test]
    fn soft_switches() {
        let out = bin("STA TXTCLR\nSTA MIXSET\nSTA LOWSCR\nSTA HIRES\nLDA SETAN3");
        assert_eq!(&out[4..], &[0x8D, 0x50, 0xC0, 0x8D, 0x53, 0xC0, 0x8D, 0x54, 0xC0, 0x8D, 0x57, 0xC0, 0xAD, 0x5F, 0xC0]);
    }
}
