//! Breakpoints, checked after every cycle. An instruction address breaks when that instruction
//! retires (WB); a memory range when the CPU's MEM stage reads or writes in it; the others on
//! what the system reports for the cycle (bus::Happened, and for the SPU spu::SpuHappened). Unmapped accesses break by default,
//! so a stray pointer shows up where it happens.

use super::bus::physical;
use super::Psx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u32),
    /// Inclusive range.
    Read(u32, u32),
    Write(u32, u32),
    Irq(u8),
    DmaStart(u8),
    Gp0(u8),
    Gp1(u8),
    GpuFull,
    Unmapped,
    SideLoad,
    SpuIrq,
    /// Any voice, or one voice (0-23).
    KeyOn(Option<u8>),
    VoiceEnd(Option<u8>),
}

/// The first voice in `mask` (or voice `only`, if given and in it).
fn voice_hit(mask: u32, only: Option<u8>) -> Option<u32> {
    match only {
        Some(n) => (mask & (1 << n) != 0).then_some(n as u32),
        None => (mask != 0).then(|| mask.trailing_zeros()),
    }
}

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|_| format!("'{s}' is not a hex number"))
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
        let small = |max: u8| -> Result<u8, String> {
            arg.parse::<u8>().ok().filter(|n| *n <= max).ok_or_else(|| format!("'{s}': expected a number up to {max}"))
        };
        Ok(match kind {
            "pc" => Breakpoint::Pc(hex(arg)?),
            "read" => range(arg).map(|(a, b)| Breakpoint::Read(a, b))?,
            "write" => range(arg).map(|(a, b)| Breakpoint::Write(a, b))?,
            "irq" => Breakpoint::Irq(small(10)?),
            "dma" => Breakpoint::DmaStart(small(6)?),
            "gp0" => Breakpoint::Gp0(hex(arg)? as u8),
            "gp1" => Breakpoint::Gp1(hex(arg)? as u8),
            "gpufull" => Breakpoint::GpuFull,
            "unmapped" => Breakpoint::Unmapped,
            "sideload" => Breakpoint::SideLoad,
            "spuirq" => Breakpoint::SpuIrq,
            "keyon" if arg.is_empty() => Breakpoint::KeyOn(None),
            "keyon" => Breakpoint::KeyOn(Some(small(23)?)),
            "voiceend" if arg.is_empty() => Breakpoint::VoiceEnd(None),
            "voiceend" => Breakpoint::VoiceEnd(Some(small(23)?)),
            _ => return Err(format!("unknown breakpoint '{s}'")),
        })
    }

    /// Why it stops at this cycle, if it does.
    pub fn hit(&self, p: &Psx) -> Option<String> {
        let h = &p.sys.happened;
        let inside = |a: u32, lo: u32, hi: u32| (physical(lo)..=physical(hi)).contains(&physical(a));
        match *self {
            Breakpoint::Pc(a) => {
                let pc = p.cpu.retired?;
                (physical(pc) == physical(a)).then(|| format!("breakpoint at {pc:08X}"))
            }
            Breakpoint::Read(lo, hi) => match p.cpu.mem_access {
                Some((false, a)) if inside(a, lo, hi) => Some(format!("read at {a:08X}")),
                _ => None,
            },
            Breakpoint::Write(lo, hi) => match p.cpu.mem_access {
                Some((true, a)) if inside(a, lo, hi) => Some(format!("write at {a:08X}")),
                _ => None,
            },
            Breakpoint::Irq(n) => {
                (h.irq_raised & (1 << n) != 0).then(|| format!("IRQ {n} ({}) raised", super::irq::NAMES[n as usize]))
            }
            Breakpoint::DmaStart(n) => {
                (h.dma_started & (1 << n) != 0).then(|| format!("DMA{n} ({}) started", super::dma::NAMES[n as usize]))
            }
            Breakpoint::Gp0(c) => (h.gp0 == Some(c)).then(|| format!("GP0({c:02X}h)")),
            Breakpoint::Gp1(c) => (h.gp1 == Some(c)).then(|| format!("GP1({c:02X}h)")),
            Breakpoint::GpuFull => h.gpufull.then(|| "GP0 write lost: the GPU's FIFO is full".to_string()),
            Breakpoint::Unmapped => h.unmapped.map(|a| format!("access to unmapped address {a:08X}")),
            Breakpoint::SideLoad => h.sideload.then(|| "EXE side-loaded".to_string()),
            Breakpoint::SpuIrq => p.sys.spu.happened.irq.then(|| "SPU IRQ".to_string()),
            Breakpoint::KeyOn(v) => voice_hit(p.sys.spu.happened.keyon, v).map(|n| format!("key on: voice {n}")),
            Breakpoint::VoiceEnd(v) => {
                voice_hit(p.sys.spu.happened.endx, v).map(|n| format!("voice {n} reached its loop end"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::exe::tests::exe_bytes;
    use crate::{Machine, Stop, Timeline};

    #[test]
    fn parses_every_form() {
        assert_eq!(Breakpoint::parse("pc:80010000"), Ok(Breakpoint::Pc(0x8001_0000)));
        assert_eq!(Breakpoint::parse("write:801F0000-801F0003"), Ok(Breakpoint::Write(0x801F_0000, 0x801F_0003)));
        assert_eq!(Breakpoint::parse("read:1F801070"), Ok(Breakpoint::Read(0x1F80_1070, 0x1F80_1070)));
        assert_eq!(Breakpoint::parse("irq:6"), Ok(Breakpoint::Irq(6)));
        assert_eq!(Breakpoint::parse("dma:2"), Ok(Breakpoint::DmaStart(2)));
        assert_eq!(Breakpoint::parse("gp0:28"), Ok(Breakpoint::Gp0(0x28)));
        assert_eq!(Breakpoint::parse("gp1:08"), Ok(Breakpoint::Gp1(0x08)));
        assert_eq!(Breakpoint::parse("gpufull"), Ok(Breakpoint::GpuFull));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
        assert_eq!(Breakpoint::parse("sideload"), Ok(Breakpoint::SideLoad));
        assert_eq!(Breakpoint::parse("spuirq"), Ok(Breakpoint::SpuIrq));
        assert_eq!(Breakpoint::parse("keyon"), Ok(Breakpoint::KeyOn(None)));
        assert_eq!(Breakpoint::parse("keyon:5"), Ok(Breakpoint::KeyOn(Some(5))));
        assert_eq!(Breakpoint::parse("voiceend:23"), Ok(Breakpoint::VoiceEnd(Some(23))));
        assert!(Breakpoint::parse("keyon:24").is_err());
        assert!(Breakpoint::parse("irq:11").is_err());
        assert!(Breakpoint::parse("pc:zz").is_err());
    }

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn spu_breakpoints_hit_on_what_the_spu_did() {
        let code = [0xFF, 0xFF, 0x00, 0x10, 0, 0, 0, 0];
        let mut p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &code), None).unwrap();
        p.sys.spu.happened.keyon = 1 << 4;
        assert_eq!(Breakpoint::KeyOn(None).hit(&p), Some("key on: voice 4".into()));
        assert_eq!(Breakpoint::KeyOn(Some(4)).hit(&p), Some("key on: voice 4".into()));
        assert_eq!(Breakpoint::KeyOn(Some(3)).hit(&p), None);
        p.sys.spu.happened.endx = 1 << 2;
        assert_eq!(Breakpoint::VoiceEnd(None).hit(&p), Some("voice 2 reached its loop end".into()));
        p.sys.spu.happened.irq = true;
        assert_eq!(Breakpoint::SpuIrq.hit(&p), Some("SPU IRQ".into()));
    }

    #[test]
    fn stops_on_a_write_then_on_a_pc() {
        // addiu $t0,$zero,1 ; sw $t0, 100h($zero) ; b . ; nop
        let code = [0x2408_0001, 0xAC08_0100, 0x1000_FFFF, 0];
        let p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap();
        let mut t = Timeline::new(p);
        // the store writes in MEM, a cycle before it retires
        t.m.breakpoints = vec![Breakpoint::Write(0x100, 0x103)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("write") && why.contains("00000100"), "{why}");
        t.m.breakpoints = vec![Breakpoint::Pc(0x8001_0008)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("80010008"), "{why}");
        assert_eq!(t.m.retired(), Some(0x8001_0008));
    }

    #[test]
    fn an_unmapped_write_stops_by_default() {
        // lui $t0, 1F90h ; sw $zero, 0($t0) ; b . ; nop
        let code = [0x3C08_1F90, 0xAD00_0000, 0x1000_FFFF, 0];
        let p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap();
        let mut t = Timeline::new(p);
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!() };
        assert!(why.contains("1F900000"), "{why}");
    }
}
