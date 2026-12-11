//! Breakpoints, checked after every tick. An instruction address breaks on the tick the
//! instruction there retires (its effects are done), as on the Mega Drive and the PlayStation; a
//! memory range when the 68000 reads or writes in it;
//! the others on what the system reports for the tick (`bus::Happened`). Unmapped accesses only
//! break when asked: Amiga programs read open bus on purpose often enough.

use super::paula::int::NAMES;
use super::timing::{CHIP_MASK, CHIP_RAM};
use super::Amiga;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    /// The instruction here retires (24 bits).
    Pc(u32),
    /// The 68000 reads in this inclusive range.
    Read(u32, u32),
    /// The 68000, or the blitter's D channel, writes in this inclusive range. The 68000's address
    /// is matched as it gives it; the blitter writes chip RAM, which the 68000 sees four times
    /// over in $000000-$1FFFFF, so its write is caught in a range at any of those addresses.
    Write(u32, u32),
    /// The 68000 takes an interrupt of this level (1-7).
    Irq(u8),
    /// Paula's source is requested, already pending or not: its INTREQ bit, as a mask.
    Int(u16),
    /// A custom register (its offset) is written, by the 68000 or the copper.
    Custom(u16),
    /// The copper fetches the first word of an instruction here (chip RAM, 19 bits).
    Copper(u32),
    /// A blit starts.
    Blit,
    /// The beam reaches this line.
    Line(u16),
    /// An access hits nothing, or a custom register is used the wrong way.
    Unmapped,
}

fn hex(s: &str) -> Result<u32, String> {
    let digits = s.trim_start_matches("0x").trim_start_matches('$');
    u32::from_str_radix(digits, 16).map_err(|_| format!("'{s}' is not a hex number"))
}

fn range(s: &str) -> Result<(u32, u32), String> {
    match s.split_once('-') {
        Some((a, b)) => Ok((hex(a)?, hex(b)?)),
        None => hex(s).map(|a| (a, a)),
    }
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        Ok(match kind {
            "pc" => Breakpoint::Pc(hex(arg)?),
            "read" => range(arg).map(|(a, b)| Breakpoint::Read(a, b))?,
            "write" => range(arg).map(|(a, b)| Breakpoint::Write(a, b))?,
            "irq" => Breakpoint::Irq(
                arg.parse::<u8>()
                    .ok()
                    .filter(|n| (1..=7).contains(n))
                    .ok_or_else(|| format!("'{s}': expected a level 1-7"))?,
            ),
            "int" => Breakpoint::Int(
                NAMES
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(arg))
                    .map(|i| 1 << i)
                    .ok_or_else(|| format!("'{s}': expected one of {}", NAMES.join(", ")))?,
            ),
            "custom" => {
                let off = hex(arg)?;
                if off > 0x1FE || off & 1 != 0 {
                    return Err(format!("'{s}': a custom register is at an even offset up to 1FE"));
                }
                Breakpoint::Custom(off as u16)
            }
            "copper" => Breakpoint::Copper(hex(arg)?),
            "blit" if arg.is_empty() => Breakpoint::Blit,
            "line" => Breakpoint::Line(
                arg.parse::<u16>().ok().filter(|n| *n < 313).ok_or_else(|| format!("'{s}': expected a line 0-312"))?,
            ),
            "unmapped" if arg.is_empty() => Breakpoint::Unmapped,
            _ => return Err(format!("unknown breakpoint '{s}'")),
        })
    }

    /// Why it stops at this tick, if it does.
    // kept out of line: it is only called while breakpoints are set, and inlined it slows the tick
    #[inline(never)]
    pub fn hit(&self, m: &Amiga) -> Option<String> {
        let h = &m.sys.happened;
        let inside = |a: u32, lo: u32, hi: u32| ((lo & 0xFF_FFFF)..=(hi & 0xFF_FFFF)).contains(&a);
        match *self {
            Breakpoint::Pc(a) => {
                let a = a & 0xFF_FFFF;
                (m.cpu.retired.map(|pc| pc & 0xFF_FFFF) == Some(a)).then(|| format!("breakpoint at {a:06X}"))
            }
            Breakpoint::Read(lo, hi) => match h.read {
                Some((a, _)) if inside(a, lo, hi) => Some(format!("read at {a:06X}")),
                _ => None,
            },
            Breakpoint::Write(lo, hi) => match (h.write, h.dma_write) {
                (Some((a, _)), _) if inside(a, lo, hi) => Some(format!("write at {a:06X}")),
                (_, Some((a, _))) if (0..4).any(|k| inside(a + k * CHIP_RAM as u32, lo, hi)) => {
                    Some(format!("blitter write at {a:06X}"))
                }
                _ => None,
            },
            Breakpoint::Custom(off) => (h.custom_write.map(|w| w.offset) == Some(off)).then(|| {
                let name = super::custom::reg(off).map_or("?", |r| r.name);
                format!("{name} ({off:03X}) written")
            }),
            Breakpoint::Unmapped => h.unmapped.clone(),
            Breakpoint::Irq(n) => match m.cpu.last_exception {
                Some((v, at)) if v == 24 + n => Some(format!("level {n} interrupt taken at {at:06X}")),
                _ => None,
            },
            Breakpoint::Int(bits) => {
                let hit = h.int_requested & bits;
                (hit != 0).then(|| {
                    let name = NAMES[hit.trailing_zeros() as usize];
                    format!("{name} requested")
                })
            }
            Breakpoint::Line(n) => (h.new_line && m.sys.agnus.v == n).then(|| format!("line {n}")),
            Breakpoint::Copper(a) => {
                (h.copper_fetch == Some(a & CHIP_MASK)).then(|| format!("copper instruction at {:06X}", a & CHIP_MASK))
            }
            Breakpoint::Blit => h.blit.map(|size| {
                let (w, rows) = (size & 63, size >> 6);
                format!(
                    "blit started: BLTSIZE {size:04X} ({} x {} words)",
                    if w == 0 { 64 } else { w },
                    if rows == 0 { 1024 } else { rows }
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::be16;
    use crate::{Machine, Stop, Timeline};

    #[test]
    fn parses_every_form() {
        assert_eq!(Breakpoint::parse("pc:FC0010"), Ok(Breakpoint::Pc(0xFC_0010)));
        assert_eq!(Breakpoint::parse("read:00DFF006-00DFF007"), Ok(Breakpoint::Read(0xDF_F006, 0xDF_F007)));
        assert_eq!(Breakpoint::parse("write:10000-1000F"), Ok(Breakpoint::Write(0x1_0000, 0x1_000F)));
        assert_eq!(Breakpoint::parse("irq:3"), Ok(Breakpoint::Irq(3)));
        assert_eq!(Breakpoint::parse("int:VERTB"), Ok(Breakpoint::Int(1 << 5)));
        assert_eq!(Breakpoint::parse("int:EXTER"), Ok(Breakpoint::Int(1 << 13)));
        assert_eq!(Breakpoint::parse("custom:096"), Ok(Breakpoint::Custom(0x096)));
        assert_eq!(Breakpoint::parse("copper:012340"), Ok(Breakpoint::Copper(0x01_2340)));
        assert_eq!(Breakpoint::parse("blit"), Ok(Breakpoint::Blit));
        assert_eq!(Breakpoint::parse("line:44"), Ok(Breakpoint::Line(44)));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
        assert!(Breakpoint::parse("irq:0").is_err());
        assert!(Breakpoint::parse("irq:8").is_err());
        assert!(Breakpoint::parse("int:NOPE").is_err());
        assert!(Breakpoint::parse("custom:097").is_err());
        assert!(Breakpoint::parse("line:313").is_err());
        assert_eq!(Breakpoint::parse("frob:1"), Err("unknown breakpoint 'frob:1'".into()));
    }

    /// SSP 80000h, PC FC0010h, then `code`.
    fn machine(code: &[u8]) -> Amiga {
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        rom[0x10..0x10 + code.len()].copy_from_slice(code);
        Amiga::new(&rom).unwrap()
    }

    #[test]
    fn stops_where_an_instruction_retires_and_on_writes() {
        // moveq #5,d0 ; move.w d0,$100.w ; move.w d0,$DFF180 ; bra.s *
        let code = [0x70, 0x05, 0x31, 0xC0, 0x01, 0x00, 0x33, 0xC0, 0x00, 0xDF, 0xF1, 0x80, 0x60, 0xFE];
        let mut t = Timeline::new(machine(&code));
        t.m.breakpoints = vec![Breakpoint::Pc(0xFC_0012)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert_eq!(why, "breakpoint at FC0012");
        assert_eq!(t.m.cpu.retired.map(|pc| pc & 0xFF_FFFF), Some(0xFC_0012));
        assert_eq!(be16(&t.m.sys.chip, 0x100), 5, "the move.w has written");
        // a fresh run for the write breakpoint: the move.w's write is already done above
        let mut t = Timeline::new(machine(&code));
        t.m.breakpoints = vec![Breakpoint::Write(0x100, 0x101)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("000100"), "{why}");
        assert_eq!(t.m.sys.chip.read8(0x101), 5);
        t.m.breakpoints = vec![Breakpoint::Custom(0x180)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert_eq!(why, "COLOR00 (180) written");
        assert_eq!(t.m.sys.custom[0x180 / 2], 5);
    }

    #[test]
    fn a_pc_breakpoint_stops_each_time_a_loop_comes_round() {
        // bra.s *: the same opcode at the same address, again and again
        let mut t = Timeline::new(machine(&[0x60, 0xFE]));
        t.m.breakpoints = vec![Breakpoint::Pc(0xFC_0010)];
        let Some(Stop::Breakpoint(_)) = t.run(1000) else { panic!() };
        assert_eq!(t.m.cpu.retired.map(|pc| pc & 0xFF_FFFF), Some(0xFC_0010));
        let first = t.m.cycle();
        let Some(Stop::Breakpoint(_)) = t.run(1000) else { panic!() };
        assert_eq!(t.m.cpu.retired.map(|pc| pc & 0xFF_FFFF), Some(0xFC_0010));
        assert_eq!(t.m.cycle() - first, 10, "bra.s takes 10 clocks");
    }

    #[test]
    fn a_line_breakpoint_stops_where_the_beam_starts_the_line() {
        let mut t = Timeline::new(machine(&[0x60, 0xFE]));
        t.m.breakpoints = vec![Breakpoint::Line(44)];
        let Some(Stop::Breakpoint(why)) = t.run(100_000) else { panic!("no line 44") };
        assert_eq!(why, "line 44");
        assert_eq!((t.m.sys.agnus.v, t.m.sys.agnus.h), (44, 0));
        let Some(Stop::Breakpoint(_)) = t.run(200_000) else { panic!("no line 44 in the next frame") };
        assert_eq!((t.m.sys.agnus.v, t.m.sys.agnus.h), (44, 0));
    }

    #[test]
    fn a_copper_breakpoint_stops_where_the_copper_fetches_an_instruction() {
        // clear OVL, then bra.s *; a list at $1000: MOVE COLOR00,$0F00; WAIT forever
        let code = [
            0x13, 0xFC, 0x00, 0x03, 0x00, 0xBF, 0xE2, 0x01, // move.b #3,$BFE201
            0x13, 0xFC, 0x00, 0x02, 0x00, 0xBF, 0xE0, 0x01, // move.b #2,$BFE001
            0x60, 0xFE,
        ];
        let mut t = Timeline::new(machine(&code));
        for (i, w) in [0x0180, 0x0F00, 0xFFFF, 0xFFFE].into_iter().enumerate() {
            crate::mem::set_be16(&mut t.m.sys.chip, 0x1000 + 2 * i, w);
        }
        t.m.sys.agnus.copper.lc1 = 0x1000;
        t.m.sys.agnus.write_dmacon(0x8280);
        t.m.breakpoints = vec![Breakpoint::Copper(0x1004)];
        let Some(Stop::Breakpoint(why)) = t.run(200_000) else { panic!("no copper fetch at $1004") };
        assert_eq!(why, "copper instruction at 001004");
        assert_eq!(t.m.sys.custom[0x180 / 2], 0x0F00, "the MOVE before it ran");
        assert_eq!(t.m.sys.agnus.v, 0, "the copper started at the frame's start");
    }

    #[test]
    fn a_blit_breakpoint_stops_where_bltsize_is_written() {
        // move.w #$00C2,$DFF058 ; bra.s *
        let code = [0x33, 0xFC, 0x00, 0xC2, 0x00, 0xDF, 0xF0, 0x58, 0x60, 0xFE];
        let mut t = Timeline::new(machine(&code));
        t.m.breakpoints = vec![Breakpoint::Blit];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no blit") };
        assert_eq!(why, "blit started: BLTSIZE 00C2 (2 x 3 words)");
        assert!(t.m.sys.agnus.blitter.busy);
        // the blit clears 2 x 3 words at $1000 (D only): a write breakpoint sees its D writes
        t.m.sys.agnus.blitter.con0 = 0x0100;
        t.m.sys.agnus.blitter.pt[3] = 0x1000;
        t.m.sys.agnus.blitter.start(0x00C2);
        t.m.sys.agnus.write_dmacon(0x8240);
        t.m.breakpoints = vec![Breakpoint::Write(0x1004, 0x1005)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no blitter write") };
        assert_eq!(why, "blitter write at 001004");
        // and at a mirror of chip RAM: the next D write, at $1006, seen at $181006
        t.m.breakpoints = vec![Breakpoint::Write(0x18_1006, 0x18_1007)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no blitter write at the mirror") };
        assert_eq!(why, "blitter write at 001006");
    }

    #[test]
    fn unmapped_accesses_stop_only_when_asked() {
        // move.w $400000,d0 ; bra.s *
        let code = [0x30, 0x39, 0x00, 0x40, 0x00, 0x00, 0x60, 0xFE];
        let mut t = Timeline::new(machine(&code));
        assert_eq!(t.run(200), None);
        let mut t = Timeline::new(machine(&code));
        t.m.breakpoints = vec![Breakpoint::Unmapped];
        let Some(Stop::Breakpoint(why)) = t.run(200) else { panic!() };
        assert!(why.contains("nothing at 400000"), "{why}");
    }
}
