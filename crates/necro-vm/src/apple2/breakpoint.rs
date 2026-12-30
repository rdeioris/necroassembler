//! The Apple II's breakpoints: the 6502's (`CommonBreak`: `pc:ADDR`, `read:A-B`, `write:A-B`,
//! `irq`, `nmi`, `jam`, `return:SS`; with no card in a slot, `irq` and `nmi` never stop) and the
//! machine's:
//!
//! - `switch:C0NN`: the CPU accesses the soft switch $C0NN ($C000-$C07F; or `switch:NN`), a read
//!   or a write, dummy ones included, any of its mirrors (`lanes::canonical`: `switch:C030` stops
//!   on $C03F too);
//! - `speaker`: the speaker toggles.

use super::lanes::{canonical, switch_name, Happened};
use super::Apple2;
use crate::mos6502::debug::{hex, CommonBreak};
use crate::mos6502::Tick;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Common(CommonBreak),
    /// A soft switch, by its canonical address.
    Switch(u16),
    Speaker,
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        if let Some(common) = CommonBreak::parse(s) {
            return common.map(Breakpoint::Common);
        }
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        Ok(match kind {
            "switch" => {
                let a = match hex(arg) {
                    Ok(n @ 0..=0x7F) if arg.len() <= 2 => 0xC000 | n,
                    Ok(a @ 0xC000..=0xC07F) => a,
                    _ => return Err(format!("'{s}': expected a soft switch, C000-C07F (hex)")),
                };
                Breakpoint::Switch(canonical(a))
            }
            "speaker" if arg.is_empty() => Breakpoint::Speaker,
            _ => {
                return Err(format!(
                    "unknown breakpoint '{s}': expected pc:ADDR, read:A-B, write:A-B, irq, nmi, jam, return:SS, \
                     switch:C0NN or speaker"
                ))
            }
        })
    }

    /// Why it stops after the tick that just ran, if it does.
    pub fn hit(&self, m: &Apple2, tick: Tick, h: &Happened) -> Option<String> {
        match *self {
            Breakpoint::Common(c) => c.hit(&m.cpu, tick),
            Breakpoint::Switch(n) => h.switch().filter(|&s| s == n).map(|s| {
                let a = h.access.unwrap();
                let rw = if a.kind.is_write() { "write" } else { "read" };
                format!("{} {rw} at {:04X}", switch_name(s), a.addr)
            }),
            Breakpoint::Speaker => h.toggled.then(|| {
                // the scanner's position in the toggle's cycle, before the tick stepped it
                let side = if m.bus.speaker.level { "high" } else { "low" };
                format!("speaker {side} at line {} cycle {}", h.line, h.hpos)
            }),
        }
    }
}

impl Apple2 {
    /// Replaces the breakpoints: the 6502's into `common` (after `jam`, always on), the machine's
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
    use crate::apple2::tests::bin;
    use crate::{Stop, Timeline};

    #[test]
    fn parses_every_form() {
        let p = |s: &str| Breakpoint::parse(s);
        assert_eq!(p("pc:0803"), Ok(Breakpoint::Common(CommonBreak::Pc(0x803))));
        assert_eq!(p("switch:C050"), Ok(Breakpoint::Switch(0xC050)));
        assert_eq!(p("switch:57"), Ok(Breakpoint::Switch(0xC057)));
        assert_eq!(p("switch:C03F"), Ok(Breakpoint::Switch(0xC030)), "a mirror");
        assert_eq!(p("speaker"), Ok(Breakpoint::Speaker));
        assert!(p("switch:C080").is_err(), "a slot");
        assert!(p("switch").is_err());
        assert!(p("speaker:1").is_err());
        let e = p("tiareg:2").unwrap_err();
        assert!(e.contains("tiareg:2") && e.contains("switch:C0NN"), "{e}");
    }

    fn stop(t: &mut Timeline<Apple2>, cycles: u64) -> String {
        match t.run(cycles) {
            Some(Stop::Breakpoint(why)) => why,
            other => panic!("no breakpoint: {other:?}"),
        }
    }

    #[test]
    fn stops_on_a_switch_and_the_speaker() {
        // BIT TXTCLR; STA $C03F; LDA HIRES; JMP * (the stub reads TXTSET, MIXCLR, LOWSCR and LORES)
        let code = [0x2C, 0x50, 0xC0, 0x8D, 0x3F, 0xC0, 0xAD, 0x57, 0xC0, 0x4C, 0x0C, 0x08];
        let mut t = Timeline::new(Apple2::new(&bin(&code), None, None).unwrap());
        t.m.set_breakpoint_list(["switch:C050", "speaker", "switch:57"].iter().map(|s| Breakpoint::parse(s).unwrap()));
        assert_eq!(stop(&mut t, 20_000), "TXTCLR read at C050");
        // STA $C03F: the toggle is its write, the last of its 4 cycles
        let (line, hpos) = (t.m.bus.video.line(), t.m.bus.video.hpos());
        let mut scan = t.m.bus.video.clone();
        for _ in 0..3 {
            scan.step();
        }
        let why = stop(&mut t, 100);
        assert_eq!(why, format!("speaker high at line {} cycle {}", scan.line(), scan.hpos()), "from {line}/{hpos}");
        assert_eq!(stop(&mut t, 100), "HIRES read at C057");
        assert_eq!(t.run(1000), None);
    }
}
