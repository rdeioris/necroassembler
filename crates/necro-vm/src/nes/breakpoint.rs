//! The NES's breakpoints: the 6502's (`CommonBreak`: `pc:ADDR`, `read:A-B`, `write:A-B`, `irq`,
//! `nmi`, `jam`, `return:SS`) and the chips' events:
//!
//! - `ppureg:N`: the CPU reads or writes PPU register N (0-7, or its address $2000-$3FFF), a dummy
//!   access included (they have the same side effects);
//! - `vblank`: the vertical blank flag rises (line 241 dot 1, unless a $2002 read suppressed it);
//! - `sprite0`: the sprite 0 hit flag sets;
//! - `oamdma`: a $4014 write starts an OAM DMA;
//! - `apureg:N`: the CPU writes APU register $40NN (00-13, 15 or 17, or the address), or reads
//!   $4015 for `apureg:15`;
//! - `frameirq`: the frame counter's IRQ flag rises; `dmcirq`: the DMC's;
//! - `mapper`: a write switches a mapper's bank or mirroring.

use super::lanes::{Happened, PPU_REGS};
use super::Nes;
use crate::mos6502::debug::{hex, CommonBreak};
use crate::mos6502::Tick;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Common(CommonBreak),
    PpuReg(u8),
    Vblank,
    Sprite0,
    OamDma,
    /// The register's offset from $4000.
    ApuReg(u8),
    FrameIrq,
    DmcIrq,
    Mapper,
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        if let Some(common) = CommonBreak::parse(s) {
            return common.map(Breakpoint::Common);
        }
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let bare = arg.is_empty();
        Ok(match kind {
            "ppureg" => Breakpoint::PpuReg(match hex(arg).ok() {
                Some(n @ 0..=7) => n as u8,
                Some(a @ 0x2000..=0x3FFF) => (a & 7) as u8,
                _ => return Err(format!("'{s}': expected a PPU register, 0-7")),
            }),
            "apureg" => Breakpoint::ApuReg(match hex(arg).ok().map(|n| if n >= 0x4000 { n - 0x4000 } else { n }) {
                Some(n @ (0x00..=0x13 | 0x15 | 0x17)) => n as u8,
                _ => return Err(format!("'{s}': expected an APU register, 00-13, 15 or 17 (hex)")),
            }),
            "vblank" if bare => Breakpoint::Vblank,
            "sprite0" if bare => Breakpoint::Sprite0,
            "oamdma" if bare => Breakpoint::OamDma,
            "frameirq" if bare => Breakpoint::FrameIrq,
            "dmcirq" if bare => Breakpoint::DmcIrq,
            "mapper" if bare => Breakpoint::Mapper,
            _ => {
                return Err(format!(
                    "unknown breakpoint '{s}': expected pc:ADDR, read:A-B, write:A-B, irq, nmi, jam, return:SS, \
                     ppureg:N, vblank, sprite0, oamdma, apureg:NN, frameirq, dmcirq or mapper"
                ))
            }
        })
    }

    /// Why it stops after the tick that just ran, if it does.
    pub fn hit(&self, nes: &Nes, tick: Tick, h: &Happened) -> Option<String> {
        let rw = |write: bool| if write { "written" } else { "read" };
        match *self {
            Breakpoint::Common(c) => c.hit(&nes.cpu, tick),
            Breakpoint::PpuReg(n) => h
                .access
                .filter(|a| (0x2000..=0x3FFF).contains(&a.addr) && a.addr & 7 == n as u16)
                .map(|a| format!("{} {} at {:04X}", PPU_REGS[n as usize], rw(a.kind.is_write()), a.addr)),
            Breakpoint::ApuReg(n) => h
                .access
                .filter(|a| a.addr == 0x4000 + n as u16 && (a.kind.is_write() || n == 0x15))
                .map(|a| format!("APU register {:04X} {}", a.addr, rw(a.kind.is_write()))),
            Breakpoint::Vblank => h.vblank.then(|| "vertical blank".to_string()),
            Breakpoint::Sprite0 => {
                h.sprite0.then(|| format!("sprite 0 hit, line {} dot {}", nes.bus.ppu.line, nes.bus.ppu.dot))
            }
            Breakpoint::OamDma => h.oam_dma.then(|| format!("OAM DMA from {:02X}00", nes.bus.oam_dma.page)),
            Breakpoint::FrameIrq => h.frame_irq.then(|| "frame IRQ".to_string()),
            Breakpoint::DmcIrq => h.dmc_irq.then(|| "DMC IRQ".to_string()),
            Breakpoint::Mapper => h.mapper.then(|| format!("mapper: {}", nes.bus.cart.mapper.describe())),
        }
    }
}

impl Nes {
    /// Replaces the breakpoints: the 6502's into `common` (after `jam`, always on), the chips'
    /// into `chips`.
    pub fn set_breakpoint_list(&mut self, list: impl IntoIterator<Item = Breakpoint>) {
        self.common = vec![CommonBreak::Jam];
        self.chips.clear();
        for b in list {
            match b {
                Breakpoint::Common(CommonBreak::Jam) => {}
                Breakpoint::Common(c) => self.common.push(c),
                chip => self.chips.push(chip),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::tests::rom;
    use crate::{Stop, Timeline};

    #[test]
    fn parses_every_form() {
        let p = |s: &str| Breakpoint::parse(s);
        assert_eq!(p("pc:C000"), Ok(Breakpoint::Common(CommonBreak::Pc(0xC000))));
        assert_eq!(p("write:2000-2007"), Ok(Breakpoint::Common(CommonBreak::Write(0x2000, 0x2007))));
        assert_eq!(p("jam"), Ok(Breakpoint::Common(CommonBreak::Jam)));
        assert_eq!(p("return:000000FB"), Ok(Breakpoint::Common(CommonBreak::Return(0xFB))));
        assert_eq!(p("ppureg:2"), Ok(Breakpoint::PpuReg(2)));
        assert_eq!(p("ppureg:2007"), Ok(Breakpoint::PpuReg(7)));
        assert_eq!(p("ppureg:3FFE"), Ok(Breakpoint::PpuReg(6)), "a mirror");
        assert_eq!(p("apureg:15"), Ok(Breakpoint::ApuReg(0x15)));
        assert_eq!(p("apureg:4017"), Ok(Breakpoint::ApuReg(0x17)));
        assert_eq!(p("vblank"), Ok(Breakpoint::Vblank));
        assert_eq!(p("sprite0"), Ok(Breakpoint::Sprite0));
        assert_eq!(p("oamdma"), Ok(Breakpoint::OamDma));
        assert_eq!(p("frameirq"), Ok(Breakpoint::FrameIrq));
        assert_eq!(p("dmcirq"), Ok(Breakpoint::DmcIrq));
        assert_eq!(p("mapper"), Ok(Breakpoint::Mapper));
        assert!(p("ppureg:8").is_err());
        assert!(p("ppureg").is_err());
        assert!(p("apureg:14").is_err(), "OAM DMA, not the APU's");
        assert!(p("apureg:16").is_err(), "the pads' strobe");
        assert!(p("apureg:18").is_err());
        assert!(p("vblank:1").is_err());
        assert_eq!(p("pc:zz").unwrap_err(), "'pc:zz': 'zz' is not a 16-bit hex number", "the whole entry quoted");
        assert_eq!(p("read:5-1").unwrap_err(), "'read:5-1': the range ends before it starts");
        assert_eq!(p("return:1FF").unwrap_err(), "'return:1FF': expected a stack pointer, 00-FF");
        let e = p("vdpreg:01").unwrap_err();
        assert!(e.contains("vdpreg:01") && e.contains("ppureg:N"), "{e}");
    }

    /// Runs until a stop, at most `cycles`: its text and the cycle after it.
    fn stop(t: &mut Timeline<Nes>, cycles: u64) -> (String, u64) {
        match t.run(cycles) {
            Some(Stop::Breakpoint(why)) => (why, t.cycle()),
            other => panic!("no breakpoint: {other:?}"),
        }
    }

    #[test]
    fn stops_on_the_ppu_and_apu_registers_and_the_oam_dma() {
        // LDA $2002; STA $4000; LDA #2; STA $4014; JMP *
        let code = [0xAD, 0x02, 0x20, 0x8D, 0x00, 0x40, 0xA9, 0x02, 0x8D, 0x14, 0x40, 0x4C, 0x0B, 0xC0];
        let mut t = Timeline::new(Nes::new(&rom(&code)).unwrap());
        t.m.set_breakpoint_list(["ppureg:2", "apureg:00", "oamdma"].iter().map(|s| Breakpoint::parse(s).unwrap()));
        assert_eq!(stop(&mut t, 100).0, "PPUSTATUS read at 2002");
        assert_eq!(stop(&mut t, 100).0, "APU register 4000 written");
        assert_eq!(stop(&mut t, 100).0, "OAM DMA from 0200");
        assert_eq!(t.run(1000), None);
    }

    #[test]
    fn stops_on_vblank_and_the_frame_irq() {
        let mut t = Timeline::new(Nes::new(&rom(&[0x4C, 0x00, 0xC0])).unwrap());
        t.m.set_breakpoint_list([Breakpoint::Vblank, Breakpoint::FrameIrq]);
        let (why, at) = stop(&mut t, 100_000);
        assert_eq!(why, "vertical blank");
        assert_eq!((t.m.bus.ppu.line, t.m.bus.ppu.status & 0x80), (241, 0x80));
        assert!(t.m.bus.ppu.dot <= 4);
        let (why, at2) = stop(&mut t, 100_000);
        assert_eq!(why, "frame IRQ");
        assert!(at2 > at && at2 < 30_000, "{at2}");
        assert_eq!(stop(&mut t, 100_000).0, "vertical blank", "the next frame's");
    }

    #[test]
    fn stops_on_the_dmc_irq_and_a_bank_switch() {
        // UxROM. LDA #1; STA $8000; LDA #$8F; STA $4010; LDA #$10; STA $4015; JMP *
        let code = [0xA9, 0x01, 0x8D, 0x00, 0x80, 0xA9, 0x8F, 0x8D, 0x10, 0x40, 0xA9, 0x10, 0x8D, 0x15, 0x40];
        let mut code = code.to_vec();
        code.extend([0x4C, 0x0F, 0xC0]);
        let mut f = rom(&code);
        f[6] = 0x20;
        let mut t = Timeline::new(Nes::new(&f).unwrap());
        t.m.set_breakpoint_list([Breakpoint::Mapper, Breakpoint::DmcIrq]);
        assert_eq!(stop(&mut t, 1000).0, "mapper: UxROM bank 01");
        assert_eq!(stop(&mut t, 1000).0, "DMC IRQ");
    }

    #[test]
    fn stops_on_sprite_0_hit() {
        let mut n = Nes::new(&rom(&[0x4C, 0x00, 0xC0])).unwrap();
        let b = super::super::lanes::Before::of(&n.bus);
        n.bus.ppu.status |= 0x40;
        let h = Happened::of(&b, &n.cpu, &n.bus, Default::default());
        assert!(Breakpoint::Sprite0.hit(&n, Tick::Busy, &h).unwrap().starts_with("sprite 0 hit, line "));
        assert_eq!(Breakpoint::Vblank.hit(&n, Tick::Busy, &h), None);
    }
}
