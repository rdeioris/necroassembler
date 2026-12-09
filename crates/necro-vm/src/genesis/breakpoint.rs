//! Breakpoints, checked after every cycle, in the PlayStation's string forms: `pc:000200` breaks
//! when the instruction there retires; `read:FF0000-FF0003` and `write:...` when a bus cycle reads
//! or writes a byte in the range; `irq:N` when the 68000 takes a level N interrupt; `vdpreg:NN`
//! when VDP register NN is written; `dma` when a VDP DMA starts; `unmapped` on an access nothing
//! answers and `tmss` on the VDP touched while TMSS is locked (both always on).
//!
//! The 68000's PC has 32 bits but only A23-A1 go out, and Mega Drive code often runs at $FFxxxx
//! with a PC of $00FFxxxx or $FFFFxxxx: every address here is 24 bits.
//!
//! Work RAM's 64 KB answers all over $E00000-$FFFFFF. `read:` and `write:` compare its addresses
//! as $FF0000-$FFFFFF: an access through a mirror is taken at $FFxxxx (the stop names the address
//! as issued), and a range inside one mirror's 64 KB is read as the same range at $FFxxxx.

use super::Genesis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u32),
    /// Inclusive range.
    Read(u32, u32),
    Write(u32, u32),
    /// An interrupt level, 1-7.
    Irq(u8),
    VdpReg(u8),
    Dma,
    Unmapped,
    Tmss,
}

const MASK: u32 = 0xFF_FFFF;
/// Where work RAM's mirrors start; `| RAM` moves an address in them onto $FF0000-$FFFFFF.
const RAM: u32 = 0xFF_0000;
const RAM_MIRRORS: u32 = 0xE0_0000;

/// An inclusive range of addresses in work RAM's mirrors as the same range at $FF0000-$FFFFFF;
/// any other range as it is. The end moves with the start, so a range across a mirror's end goes
/// on past $FFFFFF.
fn in_ram((a, b): (u32, u32)) -> (u32, u32) {
    if a >= RAM_MIRRORS {
        (a | RAM, (a | RAM) + (b - a))
    } else {
        (a, b)
    }
}
/// The first autovector: a level N interrupt takes vector 24 + N.
const AUTOVECTOR: u8 = 24;

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s.trim_start_matches("0x").trim_start_matches('$'), 16)
        .map_err(|_| format!("'{s}' is not a hex number"))
}

fn range(s: &str) -> Result<(u32, u32), String> {
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (hex(a)? & MASK, hex(b)? & MASK),
        None => (hex(s)? & MASK, hex(s)? & MASK),
    };
    if a > b {
        return Err(format!("'{s}': the range ends before it starts"));
    }
    // inside one mirror of work RAM: the same range at $FFxxxx
    Ok(if a >= RAM_MIRRORS && a >> 16 == b >> 16 { in_ram((a, b)) } else { (a, b) })
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let level = || arg.parse::<u8>().ok().filter(|n| (1..=7).contains(n));
        let register = || hex(arg).ok().filter(|n| *n <= 0x17).map(|n| n as u8);
        Ok(match kind {
            "pc" => Breakpoint::Pc(hex(arg)? & MASK),
            "read" => range(arg).map(|(a, b)| Breakpoint::Read(a, b))?,
            "write" => range(arg).map(|(a, b)| Breakpoint::Write(a, b))?,
            "irq" => Breakpoint::Irq(level().ok_or_else(|| format!("'{s}': expected a level, 1-7"))?),
            "vdpreg" => Breakpoint::VdpReg(register().ok_or_else(|| format!("'{s}': expected a VDP register, 00-17"))?),
            "dma" if arg.is_empty() => Breakpoint::Dma,
            "unmapped" if arg.is_empty() => Breakpoint::Unmapped,
            "tmss" if arg.is_empty() => Breakpoint::Tmss,
            _ => {
                return Err(format!(
                    "unknown breakpoint '{s}': expected pc:ADDR, read:A-B, write:A-B, irq:N, vdpreg:NN, dma, unmapped or tmss"
                ))
            }
        })
    }

    /// Why it stops at this cycle, if it does.
    pub fn hit(&self, g: &Genesis) -> Option<String> {
        let h = &g.sys.happened;
        let overlaps = |r: Option<(u32, u32)>, lo: u32, hi: u32| {
            r.filter(|&r| {
                let (a, b) = in_ram(r);
                a <= hi && b >= lo
            })
        };
        match *self {
            Breakpoint::Pc(a) => {
                let pc = g.cpu.retired? & MASK;
                (pc == a).then(|| format!("breakpoint at {pc:06X}"))
            }
            Breakpoint::Read(lo, hi) => overlaps(h.read, lo, hi).map(|(a, _)| format!("read at {a:06X}")),
            Breakpoint::Write(lo, hi) => overlaps(h.write, lo, hi).map(|(a, _)| format!("write at {a:06X}")),
            Breakpoint::Irq(level) => match g.cpu.last_exception {
                Some((v, at)) if v == AUTOVECTOR + level => Some(format!("level {level} interrupt taken at {at:06X}")),
                _ => None,
            },
            Breakpoint::VdpReg(n) => (h.vdp_reg == Some(n)).then(|| format!("VDP register {n:02X}h written")),
            Breakpoint::Dma => h.dma.then(|| "VDP DMA started".to_string()),
            Breakpoint::Unmapped => h.unmapped.clone(),
            Breakpoint::Tmss => h.tmss.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Stop, Timeline};

    #[test]
    fn parses_every_form() {
        assert_eq!(Breakpoint::parse("pc:000200"), Ok(Breakpoint::Pc(0x200)));
        assert_eq!(Breakpoint::parse("pc:FFFF0100"), Ok(Breakpoint::Pc(0xFF_0100)), "24 bits");
        assert_eq!(Breakpoint::parse("read:FF0000-FF0003"), Ok(Breakpoint::Read(0xFF_0000, 0xFF_0003)));
        assert_eq!(Breakpoint::parse("write:FF0010"), Ok(Breakpoint::Write(0xFF_0010, 0xFF_0010)));
        assert_eq!(Breakpoint::parse("irq:6"), Ok(Breakpoint::Irq(6)));
        assert_eq!(Breakpoint::parse("vdpreg:01"), Ok(Breakpoint::VdpReg(1)));
        assert_eq!(Breakpoint::parse("vdpreg:17"), Ok(Breakpoint::VdpReg(0x17)));
        assert_eq!(Breakpoint::parse("dma"), Ok(Breakpoint::Dma));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
        assert_eq!(Breakpoint::parse("tmss"), Ok(Breakpoint::Tmss));
        assert!(Breakpoint::parse("irq:0").is_err());
        assert!(Breakpoint::parse("irq:8").is_err());
        assert!(Breakpoint::parse("vdpreg:18").is_err());
        assert!(Breakpoint::parse("read:FF0003-FF0000").is_err());
        assert!(Breakpoint::parse("pc:zz").is_err());
        let e = Breakpoint::parse("gp0:28").unwrap_err();
        assert!(e.contains("gp0:28") && e.contains("vdpreg"), "{e}");
    }

    /// Vectors: SSP FFFE00h, PC 200h; `code` at 200h.
    fn rom(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x200 + code.len()].copy_from_slice(code);
        rom
    }

    #[test]
    fn stops_on_a_write_then_on_a_read_then_on_a_pc() {
        // move.w #$1234,$FFFF0010 ; move.w $FF0010,d0 ; bra.s *
        let code = [0x33, 0xFC, 0x12, 0x34, 0xFF, 0xFF, 0x00, 0x10, 0x30, 0x39, 0x00, 0xFF, 0x00, 0x10, 0x60, 0xFE];
        let mut t = Timeline::new(Genesis::new(&rom(&code)).unwrap());
        t.m.breakpoints = vec![Breakpoint::Write(0xFF_0011, 0xFF_0011)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "write at FF0010", "a word's range overlaps the byte");
        t.m.breakpoints = vec![Breakpoint::Read(0xFF_0000, 0xFF_00FF)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "read at FF0010", "the move to d0 reads before it retires");
        t.m.breakpoints = vec![Breakpoint::parse("pc:208").unwrap(), Breakpoint::Pc(0x20E)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "breakpoint at 000208", "the move to d0 retired");
        t.m.breakpoints.clear();
        assert_eq!(t.run(100), None);
        assert_eq!(t.m.cpu.d[0] & 0xFFFF, 0x1234);
    }

    #[test]
    fn reads_and_writes_through_work_rams_mirrors_match_at_ff0000() {
        assert_eq!(Breakpoint::parse("write:E01234-E01235"), Ok(Breakpoint::Write(0xFF_1234, 0xFF_1235)));
        assert_eq!(Breakpoint::parse("read:E00000-FFFFFF"), Ok(Breakpoint::Read(0xE0_0000, 0xFF_FFFF)));
        assert_eq!(Breakpoint::parse("read:A00000-A0FFFF"), Ok(Breakpoint::Read(0xA0_0000, 0xA0_FFFF)));
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        g.sys.happened.write = Some((0xE0_1234, 0xE0_1235));
        assert_eq!(Breakpoint::Write(0xFF_1234, 0xFF_1234).hit(&g), Some("write at E01234".into()));
        assert_eq!(Breakpoint::parse("write:E81234").unwrap().hit(&g), Some("write at E01234".into()));
        assert_eq!(Breakpoint::Write(0xFF_1236, 0xFF_1237).hit(&g), None);
        g.sys.happened.read = Some((0xFE_FFFE, 0xFF_0001)); // a long across a mirror's end
        assert_eq!(Breakpoint::Read(0xFF_FFFE, 0xFF_FFFF).hit(&g), Some("read at FEFFFE".into()));
        g.sys.happened.read = Some((0xA0_1234, 0xA0_1235)); // the Z80's RAM is not work RAM
        assert_eq!(Breakpoint::Read(0xFF_1234, 0xFF_1235).hit(&g), None);
    }

    #[test]
    fn a_pc_in_ram_matches_on_24_bits() {
        // jmp $FFFF0000 ; in RAM: bra.s *
        let code = [0x4E, 0xF9, 0xFF, 0xFF, 0x00, 0x00];
        let mut g = Genesis::new(&rom(&code)).unwrap();
        g.sys.ram.write_slice(0, &[0x60, 0xFE]);
        let mut t = Timeline::new(g);
        t.m.breakpoints = vec![Breakpoint::Pc(0xFF_0000)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "breakpoint at FF0000");
        assert_eq!(t.m.cpu.retired, Some(0xFFFF_0000), "the PC keeps its 32 bits");
    }

    #[test]
    fn unmapped_and_tmss_stop_by_default() {
        // move.w $500000,d0
        let mut t = Timeline::new(Genesis::new(&rom(&[0x30, 0x39, 0x00, 0x50, 0x00, 0x00, 0x60, 0xFE])).unwrap());
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert!(why.contains("read at 500000"), "{why}");
        // move.w $C00004,d0
        let mut t = Timeline::new(Genesis::new(&rom(&[0x30, 0x39, 0x00, 0xC0, 0x00, 0x04, 0x60, 0xFE])).unwrap());
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert!(why.contains("TMSS"), "{why}");
    }

    #[test]
    fn irq_matches_the_level_of_the_autovector_taken() {
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        g.cpu.last_exception = Some((30, 0x200));
        assert_eq!(Breakpoint::Irq(6).hit(&g), Some("level 6 interrupt taken at 000200".into()));
        assert_eq!(Breakpoint::Irq(4).hit(&g), None);
        g.cpu.last_exception = Some((32, 0x200)); // TRAP #0
        assert_eq!(Breakpoint::Irq(6).hit(&g), None);
        g.sys.happened.vdp_reg = Some(1);
        g.sys.happened.dma = true;
        assert!(Breakpoint::VdpReg(1).hit(&g).is_some());
        assert!(Breakpoint::VdpReg(2).hit(&g).is_none());
        assert!(Breakpoint::Dma.hit(&g).is_some());
    }
}
