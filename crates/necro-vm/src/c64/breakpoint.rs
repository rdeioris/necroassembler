//! The C64's breakpoints: the 6502's (`CommonBreak`: `pc:ADDR`, `read:A-B`, `write:A-B`, `irq`,
//! `nmi`, `jam`, `return:SS`) and the chips':
//!
//! - `vicreg:NN`: the CPU reads or writes VIC-II register NN (00-3F, or its address $D000-$D3FF;
//!   any mirror), the I/O in, dummy accesses included (they have the same side effects);
//! - `raster:NNN`: the beam starts line NNN (000-137, hex): the tick of its cycle 1;
//! - `badline`: the badline condition becomes true (at a line's start, or mid-line by a YSCROLL or
//!   DEN write);
//! - `sidreg:NN`: the CPU reads or writes SID register NN (00-1F, or $D400-$D7FF);
//! - `gate:V`: voice V's (1-3) gate goes on, by a write to its control register ($D404 + 7(V-1));
//! - `cia1:NN`, `cia2:NN`: the CPU reads or writes the CIA's register N (0-F, or its address);
//!   `cia1`, `cia2` alone: the CIA's /IRQ goes low (CIA 1's is the IRQ, CIA 2's the NMI);
//! - `underflow:1A` (`1B`, `2A`, `2B`): that CIA's timer underflows;
//! - `bank`: the 6510's port changes LORAM, HIRAM or CHAREN, or CIA 2 the VIC-II's bank.

use super::lanes::{bank_text, flag_list, Chip, Happened, CIA_REGS, ICR_FLAGS, VIC_REGS};
use super::sid::REG_NAMES as SID_REGS;
use super::C64;
use crate::mos6502::debug::{hex, CommonBreak};
use crate::mos6502::Tick;

/// A breakpoint, as `parse` reads it (see the module's doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Common(CommonBreak),
    VicReg(u8),
    Raster(u16),
    Badline,
    SidReg(u8),
    /// The voice, 0-2.
    Gate(u8),
    /// The CIA (0, 1) and its register.
    CiaReg(u8, u8),
    /// The CIA's /IRQ goes low.
    CiaIrq(u8),
    /// The CIA (0, 1) and the timer (0 A, 1 B).
    Underflow(u8, u8),
    Bank,
}

/// A register number: `max` at most, or an address in `base..=base + span` (its mirrors), masked.
fn register(arg: &str, max: u16, base: u16, span: u16) -> Option<u8> {
    let digits = arg.trim_start_matches("0x").trim_start_matches('$');
    match hex(arg).ok()? {
        n if n <= max && digits.len() <= 2 => Some(n as u8),
        a if (base..=base + span).contains(&a) => Some((a & max) as u8),
        _ => None,
    }
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        if let Some(common) = CommonBreak::parse(s) {
            return common.map(Breakpoint::Common);
        }
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let bare = arg.is_empty();
        let bad = |what: &str| Err(format!("'{s}': expected {what}"));
        Ok(match kind {
            "vicreg" => match register(arg, 0x3F, 0xD000, 0x3FF) {
                Some(r) => Breakpoint::VicReg(r),
                None => return bad("a VIC-II register, 00-3F (hex)"),
            },
            "raster" => match hex(arg) {
                Ok(l @ 0..=0x137) => Breakpoint::Raster(l),
                _ => return bad("a raster line, 000-137 (hex)"),
            },
            "sidreg" => match register(arg, 0x1F, 0xD400, 0x3FF) {
                Some(r) => Breakpoint::SidReg(r),
                None => return bad("a SID register, 00-1F (hex)"),
            },
            "gate" => match arg {
                "1" | "2" | "3" => Breakpoint::Gate(arg.as_bytes()[0] - b'1'),
                _ => return bad("a voice, 1-3"),
            },
            "cia1" | "cia2" => {
                let n = (kind == "cia2") as u8;
                if bare {
                    Breakpoint::CiaIrq(n)
                } else {
                    match register(arg, 0x0F, 0xDC00 + 0x100 * n as u16, 0xFF) {
                        Some(r) => Breakpoint::CiaReg(n, r),
                        None => return bad("a CIA register, 0-F (hex)"),
                    }
                }
            }
            "underflow" => match arg.to_ascii_uppercase().as_str() {
                "1A" => Breakpoint::Underflow(0, 0),
                "1B" => Breakpoint::Underflow(0, 1),
                "2A" => Breakpoint::Underflow(1, 0),
                "2B" => Breakpoint::Underflow(1, 1),
                _ => return bad("a CIA's timer: 1A, 1B, 2A or 2B"),
            },
            "badline" if bare => Breakpoint::Badline,
            "bank" if bare => Breakpoint::Bank,
            _ => {
                return Err(format!(
                    "unknown breakpoint '{s}': expected pc:ADDR, read:A-B, write:A-B, irq, nmi, jam, return:SS, \
                     vicreg:NN, raster:NNN, badline, sidreg:NN, gate:V, cia1[:N], cia2[:N], underflow:1A-2B or bank"
                ))
            }
        })
    }

    /// Why it stops after the tick that just ran, if it does.
    pub fn hit(&self, m: &C64, tick: Tick, h: &Happened) -> Option<String> {
        let rw = |write: bool| if write { "written" } else { "read" };
        let chip = h.chip();
        match *self {
            Breakpoint::Common(c) => c.hit(&m.cpu, tick),
            Breakpoint::VicReg(n) => match chip {
                Some((Chip::Vic(r), a)) if r == n => {
                    let name = VIC_REGS.get(n as usize).copied().unwrap_or("VIC-II register");
                    Some(format!("{name} {} at {:04X}", rw(a.kind.is_write()), a.addr))
                }
                _ => None,
            },
            Breakpoint::SidReg(n) => match chip {
                Some((Chip::Sid(r), a)) if r == n => {
                    let name = SID_REGS.get(n as usize).copied().unwrap_or("SID register");
                    Some(format!("{name} {} at {:04X}", rw(a.kind.is_write()), a.addr))
                }
                _ => None,
            },
            Breakpoint::CiaReg(c, n) => match chip {
                Some((Chip::Cia(cc, r), a)) if (cc, r) == (c, n) => {
                    Some(format!("{} {} at {:04X}", CIA_REGS[c as usize][n as usize], rw(a.kind.is_write()), a.addr))
                }
                _ => None,
            },
            Breakpoint::Raster(l) => (h.cycle == 1 && h.line == l).then(|| format!("raster line {l:03X}")),
            Breakpoint::Badline => h.badline.then(|| format!("badline {:03X} from cycle {}", h.line, h.cycle)),
            Breakpoint::Gate(v) => (h.gate_on >> v & 1 != 0).then(|| format!("voice {} gate on", v + 1)),
            Breakpoint::CiaIrq(c) => h.cia_irq[c as usize].then(|| {
                let (cia, line) = if c == 0 { (&m.bus.cia1, "IRQ") } else { (&m.bus.cia2, "NMI") };
                let why = flag_list(cia.icr & cia.mask, &ICR_FLAGS);
                format!("CIA {} {line}: {why}", c + 1)
            }),
            Breakpoint::Underflow(c, t) => h.underflows[c as usize][t as usize]
                .then(|| format!("CIA {} timer {} underflow", c + 1, ["A", "B"][t as usize])),
            Breakpoint::Bank => h.bank.then(|| bank_text(&m.bus)),
        }
    }
}

impl C64 {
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
    use crate::c64::tests::{prg, to_program};
    use crate::c64::Roms;
    use crate::{Stop, Timeline};

    #[test]
    fn parses_every_form() {
        let p = |s: &str| Breakpoint::parse(s);
        assert_eq!(p("pc:C000"), Ok(Breakpoint::Common(CommonBreak::Pc(0xC000))));
        assert_eq!(p("vicreg:20"), Ok(Breakpoint::VicReg(0x20)));
        assert_eq!(p("vicreg:D060"), Ok(Breakpoint::VicReg(0x20)), "a mirror");
        assert_eq!(p("vicreg:$20"), Ok(Breakpoint::VicReg(0x20)));
        assert_eq!(p("vicreg:0x20"), Ok(Breakpoint::VicReg(0x20)));
        assert_eq!(p("sidreg:$D418"), Ok(Breakpoint::SidReg(0x18)));
        assert_eq!(p("cia2:$D"), Ok(Breakpoint::CiaReg(1, 13)));
        assert_eq!(p("raster:137"), Ok(Breakpoint::Raster(0x137)));
        assert_eq!(p("sidreg:D418"), Ok(Breakpoint::SidReg(0x18)));
        assert_eq!(p("sidreg:D438"), Ok(Breakpoint::SidReg(0x18)), "a mirror");
        assert_eq!(p("gate:3"), Ok(Breakpoint::Gate(2)));
        assert_eq!(p("cia1"), Ok(Breakpoint::CiaIrq(0)));
        assert_eq!(p("cia2:D"), Ok(Breakpoint::CiaReg(1, 13)));
        assert_eq!(p("cia1:DC1D"), Ok(Breakpoint::CiaReg(0, 13)), "a mirror");
        assert_eq!(p("underflow:2b"), Ok(Breakpoint::Underflow(1, 1)));
        assert_eq!(p("badline"), Ok(Breakpoint::Badline));
        assert_eq!(p("bank"), Ok(Breakpoint::Bank));
        for bad in ["vicreg:40", "raster:138", "sidreg:20", "gate:0", "gate:4", "cia1:10", "cia2:DC00", "underflow:3A"]
        {
            assert!(p(bad).is_err(), "{bad}");
        }
        assert!(p("badline:1").is_err());
        let e = p("tiareg:2").unwrap_err();
        assert!(e.contains("tiareg:2") && e.contains("vicreg:NN"), "{e}");
    }

    #[track_caller]
    fn stop(t: &mut Timeline<C64>, cycles: u64) -> String {
        match t.run(cycles) {
            Some(Stop::Breakpoint(why)) => why,
            other => panic!("no breakpoint: {other:?}"),
        }
    }

    fn machine(code: &[u8]) -> Timeline<C64> {
        let mut m = C64::new(&prg(code), Roms::default()).unwrap();
        to_program(&mut m);
        Timeline::new(m)
    }

    fn set(t: &mut Timeline<C64>, list: &[&str]) {
        t.m.set_breakpoint_list(list.iter().map(|s| Breakpoint::parse(s).unwrap()));
    }

    #[test]
    fn stops_on_registers_and_the_gate() {
        // STA $D060 (EXTCOL's mirror); LDA #$11; STA $D40B (VCREG2: gate on); LDA $DC0D; JMP *
        let code = [0x8D, 0x60, 0xD0, 0xA9, 0x11, 0x8D, 0x0B, 0xD4, 0xAD, 0x0D, 0xDC, 0x4C, 0x0B, 0xC0];
        let mut t = machine(&code);
        set(&mut t, &["vicreg:20", "sidreg:0B", "gate:2", "cia1:D"]);
        assert_eq!(stop(&mut t, 100), "EXTCOL written at D060");
        assert_eq!(stop(&mut t, 100), "VCREG2 written at D40B");
        // the gate is the same write: on the same tick, a further run stops on the CIA
        assert_eq!(stop(&mut t, 100), "CIAICR read at DC0D");
        let mut t = machine(&code);
        set(&mut t, &["gate:2"]);
        assert_eq!(stop(&mut t, 100), "voice 2 gate on");
        assert_eq!(t.m.bus.sid.voices[1].control, 0x11);
    }

    #[test]
    fn stops_on_the_raster_badlines_and_timers() {
        let mut t = machine(&[0x78, 0x4C, 0x01, 0xC0]);
        // the stub's IRQ handler acknowledged the last underflow; with I set, the next stays
        set(&mut t, &["underflow:1A", "cia1"]);
        assert_eq!(stop(&mut t, 30_000), "CIA 1 timer A underflow");
        // /IRQ falls a cycle later
        assert_eq!(stop(&mut t, 10), "CIA 1 IRQ: timer A");
        set(&mut t, &["raster:100"]);
        stop(&mut t, 30_000);
        // the tick that stopped was line $100's cycle 1: the beam is at its cycle 2
        assert_eq!((t.m.bus.vic.line, t.m.bus.vic.cycle), (0x100, 2));
        set(&mut t, &["badline"]);
        assert_eq!(stop(&mut t, 30_000), "badline 033 from cycle 1");
        assert!(t.m.bus.cia1.irq);
    }

    #[test]
    fn stops_on_a_bank_change() {
        // LDA #$35; STA $01 (BASIC and KERNAL out); LDA #$02; STA $DD00 (VIC bank 1); JMP *
        let code = [0xA9, 0x35, 0x85, 0x01, 0xA9, 0x02, 0x8D, 0x00, 0xDD, 0x4C, 0x09, 0xC0];
        let mut t = machine(&code);
        set(&mut t, &["bank"]);
        assert_eq!(stop(&mut t, 100), "banking RAM, I/O, RAM; VIC bank 0");
        assert_eq!(stop(&mut t, 100), "banking RAM, I/O, RAM; VIC bank 1");
        assert_eq!(t.run(1000), None);
    }
}
