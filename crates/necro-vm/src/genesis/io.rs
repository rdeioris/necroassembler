//! The I/O chip at $A10000-$A1001F and TMSS at $A14000. The registers are bytes at odd addresses:
//! $A10001 is the version register, $A10003-$A1000D the ports' data and control, $A1000F-$A1001F
//! the serial registers (nothing plugged in: they read 0 and ignore writes).
//!
//! The version register reads `A1h`: bit 7 set, an overseas (US) console; bit 6 clear, NTSC;
//! bit 5 set, no expansion unit (Mega CD) attached; bits 3-0 = 1, a console with TMSS.
//!
//! A port's data register reads, bit by bit, what was written where the control register makes the
//! bit an output, and what the device on the port drives where it is an input. Port 1 has a
//! 3-button pad, read through TH (bit 6, an output the game drives): with TH high the pad answers
//! `C B Right Left Down Up` in bits 5-0, with TH low `Start A 0 0 Down Up`, all active low (0 =
//! pressed). Ports 2 and 3 have nothing plugged in and read `7Fh` on their inputs.
//!
//! TMSS (the Trademark Security System) keeps the VDP locked until the 68000 writes the long word
//! `'SEGA'` to $A14000, as two word writes or four byte writes. The register holds what was
//! written; the VDP is unlocked while it holds `'SEGA'`. UNVERIFIED: that writing anything else
//! afterwards locks the VDP again.

use crate::{Component, Lane, Reader, Trace, Writer};

/// The version register: overseas, NTSC, no expansion unit, TMSS.
pub const VERSION: u8 = 0xA1;
/// What TMSS wants written to $A14000.
pub const SEGA: [u8; 4] = *b"SEGA";

/// The pad's buttons by bit of `Io::pad`.
const BUTTONS: [&str; 8] = ["Up", "Down", "Left", "Right", "B", "C", "A", "Start"];

/// TH is bit 6 of a port; with TH an input, the pad's pull-up holds it high.
const TH: u8 = 0x40;

#[derive(Clone, Default)]
pub struct Io {
    /// The TMSS register, $A14000-$A14003, in address order.
    pub tmss: [u8; 4],
    /// `'SEGA'` is in the TMSS register: the VDP answers.
    pub tmss_unlocked: bool,
    /// Port 1's buttons, 1 = pressed: bit 0 Up, 1 Down, 2 Left, 3 Right, 4 B, 5 C, 6 A, 7 Start.
    pub pad: u8,
    /// Data registers of ports 1-3 ($A10003, $A10005, $A10007).
    pub data: [u8; 3],
    /// Control registers of ports 1-3 ($A10009, $A1000B, $A1000D): a 1 bit is an output.
    pub ctrl: [u8; 3],
    /// The `pad` last put on the timeline.
    pad_seen: u8,
}

fn buttons_text(pad: u8) -> String {
    let names: Vec<&str> = (0..8).filter(|b| pad >> b & 1 != 0).map(|b| BUTTONS[b]).collect();
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(" ")
    }
}

impl Io {
    pub fn new() -> Io {
        Io::default()
    }

    /// The level TH has on port `p`: what the 68000 drives where it is an output, the pull-up
    /// otherwise.
    fn th(&self, p: usize) -> bool {
        if self.ctrl[p] & TH != 0 {
            self.data[p] & TH != 0
        } else {
            true
        }
    }

    /// What port 1's pad puts on bits 5-0 (active low) at the current level of TH, and the bit 6
    /// TH input: with TH high `C B Right Left Down Up`, with TH low `Start A 0 0 Down Up`.
    fn pad_inputs(&self) -> u8 {
        let p = !self.pad;
        let low = if self.th(0) { p & 0x3F } else { (p & 0x03) | (p >> 2 & 0x30) };
        low | TH
    }

    /// The register at `addr` ($A10000-$A1001F), with its side effects: a read of port 1 is a
    /// point on the pad lane.
    pub fn read(&mut self, addr: u32, trace: &mut Trace, cycle: u64) -> u8 {
        let a = (addr & 0x1F) as usize;
        match a {
            0x01 => VERSION,
            0x03 | 0x05 | 0x07 => {
                let p = (a - 3) / 2;
                // an output bit reads what was written, an input bit what the port's device drives;
                // bit 7 has no pin: it reads the written bit
                let inputs = if p == 0 { self.pad_inputs() } else { 0x7F };
                let outputs = self.ctrl[p] | 0x80;
                let v = (self.data[p] & outputs) | (inputs & !outputs);
                if p == 0 {
                    let pad = self.pad;
                    trace.point(Lane::Pad, cycle, "pad", || format!("read {v:02X}h: {}", buttons_text(pad)));
                }
                v
            }
            0x09 | 0x0B | 0x0D => self.ctrl[(a - 9) / 2],
            // the serial registers: nothing plugged in
            _ => 0,
        }
    }

    /// A byte written at `addr` ($A10000-$A1001F). The serial registers ignore writes.
    pub fn write(&mut self, addr: u32, v: u8, trace: &mut Trace, cycle: u64) {
        let a = (addr & 0x1F) as usize;
        let th = self.th(0);
        match a {
            0x03 | 0x05 | 0x07 => self.data[(a - 3) / 2] = v,
            0x09 | 0x0B | 0x0D => self.ctrl[(a - 9) / 2] = v,
            _ => {}
        }
        let now = self.th(0);
        if now != th {
            trace.point(Lane::Pad, cycle, "pad", || format!("TH {}", if now { "high" } else { "low" }));
        }
    }

    /// Puts a change of `pad` (made through `Machine::input`, which has no trace) on the timeline.
    pub fn trace_pad(&mut self, trace: &mut Trace, cycle: u64) {
        if self.pad != self.pad_seen {
            let (old, new) = (self.pad_seen, self.pad);
            self.pad_seen = new;
            trace.point(Lane::Pad, cycle, "pad", || {
                format!("buttons: {} (was {})", buttons_text(new), buttons_text(old))
            });
        }
    }

    /// A byte written to TMSS at `addr` ($A14000-$A14003).
    pub fn write_tmss(&mut self, addr: u32, value: u8) {
        self.tmss[(addr & 3) as usize] = value;
        self.tmss_unlocked = self.tmss == SEGA;
    }
}

impl Component for Io {
    fn save(&self, w: &mut Writer) {
        for b in self.tmss {
            w.u8(b);
        }
        w.bool(self.tmss_unlocked);
        w.u8(self.pad);
        w.u8(self.pad_seen);
        for b in self.data.iter().chain(self.ctrl.iter()) {
            w.u8(*b);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in self.tmss.iter_mut() {
            *b = r.u8();
        }
        self.tmss_unlocked = r.bool();
        self.pad = r.u8();
        self.pad_seen = r.u8();
        for b in self.data.iter_mut().chain(self.ctrl.iter_mut()) {
            *b = r.u8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sega_written_a_byte_at_a_time_unlocks_and_anything_else_locks_again() {
        let mut io = Io::new();
        for (k, b) in SEGA.iter().enumerate() {
            assert!(!io.tmss_unlocked);
            io.write_tmss(0xA1_4000 + k as u32, *b);
        }
        assert!(io.tmss_unlocked);
        io.write_tmss(0xA1_4003, b'X');
        assert!(!io.tmss_unlocked);
    }

    #[test]
    fn the_three_button_pad_answers_through_th() {
        let mut io = Io::default();
        let mut t = Trace::default();
        io.pad = 0b1001_0001; // Start, B, Up
        io.write(0xA1_0009, 0x40, &mut t, 0); // port 1: TH is an output
        io.write(0xA1_0003, 0x40, &mut t, 0); // TH high
        assert_eq!(io.read(0xA1_0003, &mut t, 0) & 0x3F, 0b10_1110, "C B Right Left Down Up, active low");
        io.write(0xA1_0003, 0x00, &mut t, 0); // TH low
        assert_eq!(io.read(0xA1_0003, &mut t, 0) & 0x3F, 0b01_0010, "Start A, 0 0, Down Up");
        assert_eq!(io.read(0xA1_0005, &mut t, 0) & 0x7F, 0x7F, "nothing in port 2");
    }

    #[test]
    fn outputs_read_back_and_the_serial_registers_are_empty() {
        let mut io = Io::default();
        let mut t = Trace::default();
        io.write(0xA1_000B, 0x0F, &mut t, 0);
        io.write(0xA1_0005, 0xFA, &mut t, 0);
        assert_eq!(io.read(0xA1_0005, &mut t, 0), 0x8A | 0x70, "outputs 3-0 and bit 7 written, inputs 6-4 high");
        assert_eq!(io.read(0xA1_000B, &mut t, 0), 0x0F);
        io.write(0xA1_000F, 0x55, &mut t, 0);
        assert_eq!(io.read(0xA1_000F, &mut t, 0), 0);
    }

    #[test]
    fn th_changes_reads_and_button_changes_are_on_the_pad_lane() {
        let mut io = Io::default();
        let mut t = Trace::on();
        io.pad = 0b1001_0001;
        io.trace_pad(&mut t, 1);
        io.trace_pad(&mut t, 2);
        io.write(0xA1_0009, 0x40, &mut t, 3);
        io.write(0xA1_0003, 0x00, &mut t, 4);
        io.read(0xA1_0003, &mut t, 5);
        io.write(0xA1_0003, 0x40, &mut t, 6);
        io.read(0xA1_0003, &mut t, 7);
        let texts: Vec<&str> = t.points.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            ["buttons: Up B Start (was none)", "TH low", "read 12h: Up B Start", "TH high", "read 6Eh: Up B Start"]
        );
    }

    #[test]
    fn the_pad_and_the_ports_are_saved() {
        let mut a = Io::default();
        let mut t = Trace::default();
        a.pad = 0x55;
        a.trace_pad(&mut t, 0);
        a.write(0xA1_0009, 0x40, &mut t, 0);
        a.write(0xA1_0003, 0x40, &mut t, 0);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Io::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.pad, b.pad_seen, b.data, b.ctrl), (a.pad, a.pad_seen, a.data, a.ctrl));
    }

    #[test]
    fn the_version_register() {
        assert_eq!(Io::new().read(0xA1_0001, &mut Trace::default(), 0), 0xA1);
    }
}
