//! The Atari 2600's breakpoints: the 6502's (`CommonBreak`: `pc:ADDR`, `read:A-B`, `write:A-B`,
//! `irq`, `nmi`, `jam`, `return:SS`; the 6507 has no interrupt pins, so `irq` and `nmi` never stop)
//! and the chips' events:
//!
//! - `tiareg:NN`: the CPU writes TIA register NN (00-3F hex, A0-A5; or an address that reaches the
//!   TIA, a mirror included);
//! - `wsync`: the CPU writes WSYNC (RDY goes low; the stop is on the write's cycle);
//! - `vsync`: a frame ends (VSYNC turned off);
//! - `timer`: the RIOT's timer goes past 0;
//! - `collision`: a collision latch sets.

use super::bus::{decode, Decoded};
use super::lanes::{collision_names, tia_write_name, Happened};
use super::tia::reg;
use super::Atari2600;
use crate::mos6502::debug::{hex, CommonBreak};
use crate::mos6502::Tick;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Common(CommonBreak),
    /// A write register, A0-A5.
    TiaReg(u8),
    Wsync,
    Vsync,
    Timer,
    Collision,
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        if let Some(common) = CommonBreak::parse(s) {
            return common.map(Breakpoint::Common);
        }
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let bare = arg.is_empty();
        Ok(match kind {
            "tiareg" => Breakpoint::TiaReg(match hex(arg).ok() {
                Some(n @ 0..=0x3F) if arg.len() <= 2 => n as u8,
                Some(a) => match decode(a) {
                    Decoded::Tia(r) => r,
                    _ => return Err(format!("'{s}': {a:04X} isn't a TIA address")),
                },
                None => return Err(format!("'{s}': expected a TIA register, 00-3F (hex)")),
            }),
            "wsync" if bare => Breakpoint::Wsync,
            "vsync" if bare => Breakpoint::Vsync,
            "timer" if bare => Breakpoint::Timer,
            "collision" if bare => Breakpoint::Collision,
            _ => {
                return Err(format!(
                    "unknown breakpoint '{s}': expected pc:ADDR, read:A-B, write:A-B, irq, nmi, jam, return:SS, \
                     tiareg:NN, wsync, vsync, timer or collision"
                ))
            }
        })
    }

    /// Why it stops after the tick that just ran, if it does.
    pub fn hit(&self, vcs: &Atari2600, tick: Tick, h: &Happened) -> Option<String> {
        let tia = &vcs.bus.tia;
        match *self {
            Breakpoint::Common(c) => c.hit(&vcs.cpu, tick),
            Breakpoint::TiaReg(n) => h.tia_write().filter(|&r| r == n).map(|r| {
                let a = h.access.map_or(0, |a| a.addr);
                format!("{} written at {a:04X}", tia_write_name(r))
            }),
            Breakpoint::Wsync => {
                (h.tia_write() == Some(reg::WSYNC)).then(|| format!("WSYNC at line {} clock {}", tia.line, tia.hclock))
            }
            Breakpoint::Vsync => h.frame.then(|| format!("frame {} ends", tia.frame_count - 1)),
            Breakpoint::Timer => h.timer.then(|| "timer underflow".to_string()),
            Breakpoint::Collision => h.collided().then(|| {
                format!(
                    "collision {} at line {} clock {}",
                    collision_names(&h.collisions).join(", "),
                    tia.line,
                    tia.hclock
                )
            }),
        }
    }
}

impl Atari2600 {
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
    use crate::atari2600::tests::rom;
    use crate::{Stop, Timeline};

    #[test]
    fn parses_every_form() {
        let p = |s: &str| Breakpoint::parse(s);
        assert_eq!(p("pc:F000"), Ok(Breakpoint::Common(CommonBreak::Pc(0xF000))));
        assert_eq!(p("write:0080-00FF"), Ok(Breakpoint::Common(CommonBreak::Write(0x80, 0xFF))));
        assert_eq!(p("tiareg:2A"), Ok(Breakpoint::TiaReg(0x2A)));
        assert_eq!(p("tiareg:02"), Ok(Breakpoint::TiaReg(2)));
        assert_eq!(p("tiareg:0042"), Ok(Breakpoint::TiaReg(2)), "a mirror");
        assert_eq!(p("wsync"), Ok(Breakpoint::Wsync));
        assert_eq!(p("vsync"), Ok(Breakpoint::Vsync));
        assert_eq!(p("timer"), Ok(Breakpoint::Timer));
        assert_eq!(p("collision"), Ok(Breakpoint::Collision));
        assert!(p("tiareg:0080").is_err(), "RAM");
        assert!(p("tiareg").is_err());
        assert!(p("tiareg:zz").is_err());
        assert!(p("wsync:1").is_err());
        let e = p("ppureg:2").unwrap_err();
        assert!(e.contains("ppureg:2") && e.contains("tiareg:NN"), "{e}");
    }

    fn stop(t: &mut Timeline<Atari2600>, cycles: u64) -> String {
        match t.run(cycles) {
            Some(Stop::Breakpoint(why)) => why,
            other => panic!("no breakpoint: {other:?}"),
        }
    }

    #[test]
    fn stops_on_tia_writes_wsync_the_timer_and_the_frame() {
        // LDA #1; STA TIM1T; STA COLUBK; STA WSYNC; LDA #2; STA VSYNC; LDA #0; STA VSYNC; JMP *
        let code = [
            0xA9, 0x01, 0x8D, 0x94, 0x02, 0x85, 0x09, 0x85, 0x02, 0xA9, 0x02, 0x85, 0x00, 0xA9, 0x00, 0x85, 0x00, 0x4C,
            0x11, 0xF0,
        ];
        let mut t = Timeline::new(Atari2600::new(&rom(&code)).unwrap());
        t.m.set_breakpoint_list(["tiareg:09", "timer", "wsync", "vsync"].iter().map(|s| Breakpoint::parse(s).unwrap()));
        assert_eq!(stop(&mut t, 100), "timer underflow");
        assert_eq!(stop(&mut t, 100), "COLUBK written at 0009");
        assert!(stop(&mut t, 100).starts_with("WSYNC at line 0 clock "));
        assert_eq!(stop(&mut t, 200), "frame 0 ends");
        assert_eq!(t.run(1000), None);
    }

    #[test]
    fn stops_on_a_collision() {
        let mut m = Atari2600::new(&rom(&[0x4C, 0x00, 0xF0])).unwrap();
        let b = super::super::lanes::Before::of(&m.bus);
        m.bus.tia.collisions[2] = 0x80;
        let h = Happened::of(&b, &m.cpu, &m.bus);
        assert_eq!(Breakpoint::Collision.hit(&m, Tick::Busy, &h).unwrap(), "collision P0-PF at line 0 clock 0");
        assert_eq!(Breakpoint::Timer.hit(&m, Tick::Busy, &h), None);
    }
}
