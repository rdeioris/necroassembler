//! Commodore 64 programs, as PRG files: the load address (16 bits, little-endian), then the bytes.
//!
//! The load address is the first `.org` that places code, or $0801 without one: the start of the
//! BASIC program area, where `LOAD "X",8` puts a program and `RUN` runs it. `.basic_sys` there
//! writes the one-line BASIC program `10 SYS nnnn`, whose number is the address right after it,
//! so the machine code that follows starts when the program is run:
//!
//! ```text
//! .org $0801
//! .basic_sys          ; 10 SYS 2061
//! start: INC EXTCOL
//! ```
//!
//! A BASIC line in memory is the address of the next line, the line number, the tokenised text
//! (`SYS` is the token $9E, the number stays in PETSCII digits) and a 0; a next-line address of 0
//! ends the program. `.basic_sys addr` points the SYS at another address.
//!
//! The register names of "Mapping the Commodore 64" are predefined for the VIC-II ($D000), the
//! SID ($D400) and the two CIAs ($DC00, $DD00), with the 6510's port and the KERNAL's RAM
//! interrupt vectors (CINV, the IRQ vector at $0314, is where a program hooks the raster IRQ).

use crate::asm::Ctx;
use crate::cpu::{mos6502::Mos6502, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct C64;

const SYMBOLS: &[(&str, i64)] = &[
    // the 6510's I/O port
    ("D6510", 0x00),
    ("R6510", 0x01),
    // the KERNAL's RAM vectors
    ("CINV", 0x0314),
    ("CBINV", 0x0316),
    ("NMINV", 0x0318),
    // VIC-II
    ("SP0X", 0xD000),
    ("SP0Y", 0xD001),
    ("SP1X", 0xD002),
    ("SP1Y", 0xD003),
    ("SP2X", 0xD004),
    ("SP2Y", 0xD005),
    ("SP3X", 0xD006),
    ("SP3Y", 0xD007),
    ("SP4X", 0xD008),
    ("SP4Y", 0xD009),
    ("SP5X", 0xD00A),
    ("SP5Y", 0xD00B),
    ("SP6X", 0xD00C),
    ("SP6Y", 0xD00D),
    ("SP7X", 0xD00E),
    ("SP7Y", 0xD00F),
    ("MSIGX", 0xD010),
    ("SCROLY", 0xD011),
    ("RASTER", 0xD012),
    ("LPENX", 0xD013),
    ("LPENY", 0xD014),
    ("SPENA", 0xD015),
    ("SCROLX", 0xD016),
    ("YXPAND", 0xD017),
    ("VMCSB", 0xD018),
    ("VICIRQ", 0xD019),
    ("IRQMSK", 0xD01A),
    ("SPBGPR", 0xD01B),
    ("SPMC", 0xD01C),
    ("XXPAND", 0xD01D),
    ("SPSPCL", 0xD01E),
    ("SPBGCL", 0xD01F),
    ("EXTCOL", 0xD020),
    ("BGCOL0", 0xD021),
    ("BGCOL1", 0xD022),
    ("BGCOL2", 0xD023),
    ("BGCOL3", 0xD024),
    ("SPMC0", 0xD025),
    ("SPMC1", 0xD026),
    ("SP0COL", 0xD027),
    ("SP1COL", 0xD028),
    ("SP2COL", 0xD029),
    ("SP3COL", 0xD02A),
    ("SP4COL", 0xD02B),
    ("SP5COL", 0xD02C),
    ("SP6COL", 0xD02D),
    ("SP7COL", 0xD02E),
    // SID
    ("FRELO1", 0xD400),
    ("FREHI1", 0xD401),
    ("PWLO1", 0xD402),
    ("PWHI1", 0xD403),
    ("VCREG1", 0xD404),
    ("ATDCY1", 0xD405),
    ("SUREL1", 0xD406),
    ("FRELO2", 0xD407),
    ("FREHI2", 0xD408),
    ("PWLO2", 0xD409),
    ("PWHI2", 0xD40A),
    ("VCREG2", 0xD40B),
    ("ATDCY2", 0xD40C),
    ("SUREL2", 0xD40D),
    ("FRELO3", 0xD40E),
    ("FREHI3", 0xD40F),
    ("PWLO3", 0xD410),
    ("PWHI3", 0xD411),
    ("VCREG3", 0xD412),
    ("ATDCY3", 0xD413),
    ("SUREL3", 0xD414),
    ("CUTLO", 0xD415),
    ("CUTHI", 0xD416),
    ("RESON", 0xD417),
    ("SIGVOL", 0xD418),
    ("POTX", 0xD419),
    ("POTY", 0xD41A),
    ("RANDOM", 0xD41B),
    ("ENV3", 0xD41C),
    // CIA 1: keyboard, joysticks, IRQ
    ("CIAPRA", 0xDC00),
    ("CIAPRB", 0xDC01),
    ("CIDDRA", 0xDC02),
    ("CIDDRB", 0xDC03),
    ("TIMALO", 0xDC04),
    ("TIMAHI", 0xDC05),
    ("TIMBLO", 0xDC06),
    ("TIMBHI", 0xDC07),
    ("TODTEN", 0xDC08),
    ("TODSEC", 0xDC09),
    ("TODMIN", 0xDC0A),
    ("TODHRS", 0xDC0B),
    ("CIASDR", 0xDC0C),
    ("CIAICR", 0xDC0D),
    ("CIACRA", 0xDC0E),
    ("CIACRB", 0xDC0F),
    // CIA 2: the VIC bank, the serial bus, NMI
    ("CI2PRA", 0xDD00),
    ("CI2PRB", 0xDD01),
    ("C2DDRA", 0xDD02),
    ("C2DDRB", 0xDD03),
    ("TI2ALO", 0xDD04),
    ("TI2AHI", 0xDD05),
    ("TI2BLO", 0xDD06),
    ("TI2BHI", 0xDD07),
    ("TO2TEN", 0xDD08),
    ("TO2SEC", 0xDD09),
    ("TO2MIN", 0xDD0A),
    ("TO2HRS", 0xDD0B),
    ("CI2SDR", 0xDD0C),
    ("CI2ICR", 0xDD0D),
    ("CI2CRA", 0xDD0E),
    ("CI2CRB", 0xDD0F),
];

/// Where a program without `.org` is loaded: the start of BASIC.
const BASIC_START: i64 = 0x0801;
const HEADER: usize = 2;
/// The BASIC token of SYS.
const SYS: u8 = 0x9E;
const LINE_NUMBER: u16 = 10;

/// The bytes of `10 SYS target` at `at`, then the end of the program; with no target, it is the
/// address right after those bytes.
fn basic_sys(at: i64, target: Option<i64>) -> Vec<u8> {
    let digits = match target {
        Some(t) => t.to_string(),
        None => {
            // the line is 8 bytes plus the digits, which depend on where it ends
            let mut n = 1;
            loop {
                let end = at + 8 + n as i64;
                if end.to_string().len() == n {
                    break end.to_string();
                }
                n += 1;
            }
        }
    };
    let next = (at + 6 + digits.len() as i64) as u16;
    let mut b = next.to_le_bytes().to_vec();
    b.extend_from_slice(&LINE_NUMBER.to_le_bytes());
    b.push(SYS);
    b.extend_from_slice(digits.as_bytes());
    b.push(0);
    b.extend_from_slice(&[0, 0]);
    b
}

impl Platform for C64 {
    fn name(&self) -> &'static str {
        "c64"
    }

    fn description(&self) -> &'static str {
        "Commodore 64 PRG (load address header, `.basic_sys` for a BASIC SYS line), VIC-II, SID and CIA symbols"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &Mos6502
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(BASIC_START, None, Span::default()).expect("no region is open yet");
        // the load address, filled in by `finish`; it is not in the address space
        ctx.emit(&[0; HEADER]);
        ctx.skip(-(HEADER as i64));
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        match name {
            // the `.org` before the first byte of code is the load address; the core does the rest
            "org" if ctx.bytes.len() == HEADER && !args.is_empty() => {
                match ctx.value(&args[0]) {
                    Ok(v) if v.known => {
                        ctx.flags.insert("c64_load", v.v);
                    }
                    Ok(_) => {}
                    Err(e) => return Some(Err(e)),
                }
                None
            }
            "basic_sys" => Some(self.basic_sys(args, span, ctx)),
            _ => None,
        }
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        let load = ctx.flags.get("c64_load").copied().unwrap_or(BASIC_START);
        let len = (ctx.bytes.len() - HEADER) as i64;
        if !(0..=0xFFFF).contains(&load) || load + len > 0x10000 {
            return Err(ctx.error(
                Span::default(),
                format!("the program is loaded at ${:04X} and is {} bytes: it goes past $FFFF", load, len),
            ));
        }
        ctx.bytes[0..2].copy_from_slice(&(load as u16).to_le_bytes());
        Ok(())
    }
}

impl C64 {
    fn basic_sys(&self, args: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
        if args.len() > 1 {
            return Err(ctx.error(span, "'.basic_sys' takes at most one argument (the address to SYS to)"));
        }
        let at = ctx.cursor();
        if at != BASIC_START {
            return Err(ctx.error(
                span,
                format!("'.basic_sys' must be at ${:04X}, where BASIC programs start (it is at ${:04X}): put '.org $0801' before it", BASIC_START, at),
            ));
        }
        let target = match args.first() {
            Some(a) => {
                let v = ctx.value(a)?;
                Some(ctx.check_range(v, 0, 0xFFFF, a.span)?)
            }
            None => None,
        };
        let b = basic_sys(at, target);
        ctx.emit(&b);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::basic_sys;
    use crate::{assemble_str, source::NoFs};

    fn prg(src: &str) -> Vec<u8> {
        match assemble_str(src, "c64", &NoFs) {
            Ok(o) => o.bytes,
            Err(f) => panic!("{}", f.render()),
        }
    }

    #[test]
    fn basic_line() {
        // $0801: next line at $080B, line 10, SYS, "2061", 0; $080B: 0, 0; code at $080D = 2061
        assert_eq!(
            basic_sys(0x0801, None),
            [0x0B, 0x08, 0x0A, 0x00, 0x9E, b'2', b'0', b'6', b'1', 0x00, 0x00, 0x00]
        );
        assert_eq!(basic_sys(0x0801, Some(49152))[4..10], [0x9E, b'4', b'9', b'1', b'5', b'2']);
        // where the address after the line has fewer digits than the first guess
        assert_eq!(&basic_sys(990, None)[5..9], b"1002");
        assert_eq!(&basic_sys(80, None)[5..7], b"90");
    }

    #[test]
    fn prg_with_basic_sys() {
        let out = prg(".org $0801\n.basic_sys\nstart: INC EXTCOL\nJMP start");
        assert_eq!(&out[..2], &[0x01, 0x08]);
        assert_eq!(&out[2..14], &[0x0B, 0x08, 0x0A, 0x00, 0x9E, b'2', b'0', b'6', b'1', 0x00, 0x00, 0x00]);
        assert_eq!(&out[14..], &[0xEE, 0x20, 0xD0, 0x4C, 0x0D, 0x08]);
        // the same without the .org: $0801 is the default
        assert_eq!(prg(".basic_sys\nstart: INC EXTCOL\nJMP start"), out);
    }

    #[test]
    fn basic_sys_to_a_label() {
        let out = prg(".org $0801\n.basic_sys main\n.goto $0900\nmain: RTS");
        assert_eq!(&out[6..12], &[0x9E, b'2', b'3', b'0', b'4', 0x00]);
        assert_eq!(out.len(), 2 + 0x100 - 1 + 1);
        assert_eq!(*out.last().unwrap(), 0x60);
    }

    #[test]
    fn plain_prg() {
        let out = prg(".org $C000\nLDA #$7F\nSTA CIAICR\nLAX $FB\nRTS");
        assert_eq!(out, [0x00, 0xC0, 0xA9, 0x7F, 0x8D, 0x0D, 0xDC, 0xA7, 0xFB, 0x60]);
        let e = assemble_str(".org $C000\n.basic_sys", "commodore64", &NoFs).unwrap_err().render();
        assert!(e.contains("must be at $0801"), "{}", e);
        let e = assemble_str(".org $FFFF\nNOP\nNOP", "c64", &NoFs).unwrap_err().render();
        assert!(e.contains("past $FFFF"), "{}", e);
    }

    /// The examples in examples/c64 assemble without a warning into PRGs that start with the
    /// `10 SYS 2061` line, and end below $2000 (bitmap.s draws there).
    #[test]
    fn examples() {
        let examples = [
            ("text.s", include_str!("../../../../examples/c64/text.s")),
            ("raster.s", include_str!("../../../../examples/c64/raster.s")),
            ("sprites.s", include_str!("../../../../examples/c64/sprites.s")),
            ("bitmap.s", include_str!("../../../../examples/c64/bitmap.s")),
            ("sid.s", include_str!("../../../../examples/c64/sid.s")),
            ("input.s", include_str!("../../../../examples/c64/input.s")),
            ("badlines.s", include_str!("../../../../examples/c64/badlines.s")),
        ];
        for (name, src) in examples {
            let out = match assemble_str(src, "c64", &NoFs) {
                Ok(o) => o,
                Err(f) => panic!("{}: {}", name, f.render()),
            };
            assert!(out.warnings.is_empty(), "{}: {:?}", name, out.warnings);
            assert_eq!(&out.bytes[..2], &[0x01, 0x08], "{}", name);
            assert_eq!(&out.bytes[2..14], &basic_sys(0x0801, None)[..], "{}", name);
            assert!(0x0801 + out.bytes.len() - 2 <= 0x2000, "{}: runs into $2000", name);
        }
        // sprites.s uses LAX zp,Y
        assert!(include_str!("../../../../examples/c64/sprites.s").contains("LAX phases,Y"));
    }

    #[test]
    fn registers() {
        let out = prg(".org $1000\nSTA SP7COL\nLDA RASTER\nSTA CUTHI\nLDA CI2PRA\nLDA #<CINV");
        assert_eq!(&out[2..], &[0x8D, 0x2E, 0xD0, 0xAD, 0x12, 0xD0, 0x8D, 0x16, 0xD4, 0xAD, 0x00, 0xDD, 0xA9, 0x14]);
    }
}
