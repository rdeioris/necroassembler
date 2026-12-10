//! The sound chips' registers, decoded. The YM2612 has no synthesis yet: its writes are stored and
//! turned into text on the `YM` lane, and its status always reads 0 (not busy, its timers
//! stopped). The PSG's writes are decoded the same way onto the `PSG` lane and also synthesised by
//! `psg.rs`, which `Sound::psg_step` clocks.
//!
//! The YM2612 has two ports of 256 registers each: a write to the address port ($A04000 for port
//! 0, $A04002 for port 1) selects a register, a write to the data port ($A04001, $A04003) sets it.
//! Port 0 holds the global registers ($22-$2B) and channels 1-3, port 1 channels 4-6. The channel
//! registers ($30-$B6) take the channel from bits 1-0 of the address (3 is not a channel), and the
//! operator registers ($30-$9F) the operator from bits 3-2, in the chip's order 1, 3, 2, 4.
//!
//! The PSG takes one byte at a time: a latch byte `1cctdddd` picks channel `cc` and the tone
//! period (`t` = 0) or volume (`t` = 1) and gives its low 4 bits; a data byte `0xdddddd` that follows
//! gives a tone's high 6 bits (a volume's or the noise's data are in the 4 or 3 low bits).
//! Channel 3 is the noise: its `t` = 0 register is the noise control.

pub mod psg;

use crate::{Component, Lane, Reader, Trace, Writer};
use psg::Psg;

pub struct Sound {
    /// The register each YM2612 port selected last.
    pub ym_addr: [u8; 2],
    /// The YM2612's registers, by port.
    pub ym: [[u8; 256]; 2],
    /// The PSG's last latch byte.
    pub psg_latch: u8,
    /// The PSG's registers: tone periods 0-2, noise control, volumes of tones 0-2 and of the noise.
    pub psg: [u16; 8],
    /// The PSG's synthesis, fed the same bytes.
    pub synth: Psg,
}

impl Default for Sound {
    fn default() -> Sound {
        // the PSG powers up with every volume off (15)
        Sound {
            ym_addr: [0; 2],
            ym: [[0; 256]; 2],
            psg_latch: 0,
            psg: [0, 0, 0, 0, 15, 15, 15, 15],
            synth: Psg::default(),
        }
    }
}

/// The operator of an operator register, from bits 3-2 of its address: the chip's order 1, 3, 2, 4.
const OPERATOR: [u8; 4] = [1, 3, 2, 4];

fn channel_name(port: usize, reg: u8) -> Option<u8> {
    match reg & 3 {
        3 => None,
        c => Some(c + 1 + 3 * port as u8),
    }
}

impl Sound {
    /// The YM2612's status: always not busy, both timers stopped.
    pub fn ym_status(&self) -> u8 {
        0
    }

    /// A byte written at `$A04000 + port`: 0 selects a register on port 0, 1 sets it, 2 and 3 are
    /// the same for port 1. Setting one is a point on the `YM` lane. (`port` is the low two bits of the address.)
    pub fn ym_write(&mut self, port: u8, v: u8, trace: &mut Trace, cycle: u64) {
        let p = (port >> 1 & 1) as usize;
        if port & 1 == 0 {
            self.ym_addr[p] = v;
            return;
        }
        let reg = self.ym_addr[p];
        self.ym[p][reg as usize] = v;
        trace.point(Lane::Ym, cycle, "ym", || self.ym_text(p, reg, v));
    }

    /// The register `reg` of port `p` just set to `v`, in words.
    fn ym_text(&self, p: usize, reg: u8, v: u8) -> String {
        let rv = &self.ym[p];
        let unused = || format!("port {p} reg {reg:02X}h = {v:02X}h: not a register");
        if p == 0 {
            match reg {
                0x22 => {
                    return if v & 8 != 0 { format!("LFO on, frequency {}", v & 7) } else { "LFO off".to_string() };
                }
                0x24 => return format!("timer A high bits {v:02X}h"),
                0x25 => return format!("timer A low bits {}", v & 3),
                0x26 => return format!("timer B period {v:02X}h"),
                0x27 => {
                    let mode = ["normal", "special", "CSM", "CSM"][(v >> 6) as usize];
                    let flags: Vec<&str> = [
                        (0x20, "reset B"),
                        (0x10, "reset A"),
                        (0x08, "enable B"),
                        (0x04, "enable A"),
                        (0x02, "load B"),
                        (0x01, "load A"),
                    ]
                    .iter()
                    .filter(|(m, _)| v & m != 0)
                    .map(|(_, n)| *n)
                    .collect();
                    return format!(
                        "ch3 mode {mode}, timers: {}",
                        if flags.is_empty() { "none".into() } else { flags.join(" ") }
                    );
                }
                0x28 => {
                    // channels 1-3 are 0-2, 4-6 are 4-6
                    let ch = match v & 7 {
                        c @ 0..=2 => c + 1,
                        c @ 4..=6 => c,
                        _ => return format!("key {v:02X}h: not a channel"),
                    };
                    let ops: String = (0..4).filter(|b| v >> (4 + b) & 1 != 0).map(|b| char::from(b'1' + b)).collect();
                    return if ops.is_empty() { format!("key off ch{ch}") } else { format!("key on ch{ch} ops {ops}") };
                }
                0x2A => return format!("DAC data {v:02X}h"),
                0x2B => return format!("DAC {}", if v & 0x80 != 0 { "on (ch6 is the DAC)" } else { "off" }),
                0x20..=0x2F => return unused(),
                0xA8..=0xAA | 0xAC..=0xAE => {
                    // channel 3's special mode: a frequency for each of three operators
                    // UNVERIFIED: which of the three registers is which operator
                    let (op, hi) = (
                        match reg & 3 {
                            0 => 3,
                            1 => 1,
                            _ => 2,
                        },
                        reg >= 0xAC,
                    );
                    let lo = rv[0xA8 + (reg & 3) as usize];
                    let hb = rv[0xAC + (reg & 3) as usize];
                    let (block, f) = (hb >> 3 & 7, (hb as u16 & 7) << 8 | lo as u16);
                    return if hi {
                        format!("ch3 op{op} block {block}, F-number high bits {}", hb & 7)
                    } else {
                        format!("ch3 op{op} F-number {f:03X}h, block {block}")
                    };
                }
                _ => {}
            }
        }
        let Some(ch) = channel_name(p, reg) else { return unused() };
        match reg {
            0x30..=0x9F => {
                let op = OPERATOR[(reg >> 2 & 3) as usize];
                let body = match reg >> 4 {
                    3 => format!("DT={} MUL={}", v >> 4 & 7, v & 15),
                    4 => format!("TL={v:02X}h"),
                    5 => format!("RS={} AR={}", v >> 6, v & 31),
                    6 => format!("AM={} D1R={}", v >> 7, v & 31),
                    7 => format!("D2R={}", v & 31),
                    8 => format!("D1L={} RR={}", v >> 4, v & 15),
                    _ => format!("SSG-EG={}", v & 15),
                };
                format!("ch{ch} op{op} {body}")
            }
            0xA0..=0xA2 => {
                let hb = rv[0xA4 + (reg & 3) as usize];
                format!("ch{ch} F-number {:03X}h, block {}", (hb as u16 & 7) << 8 | v as u16, hb >> 3 & 7)
            }
            0xA4..=0xA6 => format!("ch{ch} block {}, F-number high bits {}", v >> 3 & 7, v & 7),
            0xB0..=0xB2 => format!("ch{ch} feedback {} algorithm {}", v >> 3 & 7, v & 7),
            0xB4..=0xB6 => {
                let pan = match v >> 6 {
                    0 => "off",
                    1 => "R",
                    2 => "L",
                    _ => "L+R",
                };
                format!("ch{ch} pan {pan}, AMS {} FMS {}", v >> 4 & 3, v & 7)
            }
            _ => unused(),
        }
    }

    /// One Z80 clock for the PSG.
    pub fn psg_step(&mut self) {
        self.synth.step();
    }

    /// A byte written to the PSG: a latch byte (`1cctdddd`) or a data byte (`0xdddddd`).
    pub fn psg_write(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        self.synth.write(v);
        let latch = v & 0x80 != 0;
        if latch {
            self.psg_latch = v;
        }
        let ch = (self.psg_latch >> 5 & 3) as usize;
        let volume = self.psg_latch & 0x10 != 0;
        let text = if volume {
            self.psg[4 + ch] = (v & 15) as u16;
            let name = if ch == 3 { "noise".to_string() } else { ch.to_string() };
            Some(if ch == 3 { format!("{name} volume {}", v & 15) } else { format!("volume {name} {}", v & 15) })
        } else if ch == 3 {
            self.psg[3] = (v & 7) as u16;
            let kind = if v & 4 != 0 { "white" } else { "periodic" };
            let rate = match v & 3 {
                3 => "3 (follows tone 2)".to_string(),
                r => r.to_string(),
            };
            Some(format!("noise {kind}, rate {rate}"))
        } else if latch {
            // the low 4 bits of the period; the data byte that follows completes and reports it
            self.psg[ch] = self.psg[ch] & 0x3F0 | (v & 15) as u16;
            None
        } else {
            self.psg[ch] = self.psg[ch] & 15 | ((v & 0x3F) as u16) << 4;
            Some(format!("tone {ch} period {:03X}h", self.psg[ch]))
        };
        if let Some(text) = text {
            trace.point(Lane::Psg, cycle, "psg", || text);
        }
    }
}

impl Component for Sound {
    fn save(&self, w: &mut Writer) {
        for b in self.ym_addr {
            w.u8(b);
        }
        for port in &self.ym {
            w.bytes(port);
        }
        w.u8(self.psg_latch);
        for r in self.psg {
            w.u16(r);
        }
        self.synth.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in self.ym_addr.iter_mut() {
            *b = r.u8();
        }
        for port in self.ym.iter_mut() {
            port.copy_from_slice(r.bytes());
        }
        self.psg_latch = r.u8();
        for v in self.psg.iter_mut() {
            *v = r.u16();
        }
        self.synth.restore(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(t: &Trace) -> Vec<&str> {
        t.points.iter().map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn ym_and_psg_writes_are_decoded() {
        let mut s = Sound::default();
        let mut t = Trace::on();
        s.ym_write(0, 0x28, &mut t, 0);
        s.ym_write(1, 0xF2, &mut t, 1); // key on ch3, operators 1234
        s.ym_write(0, 0x44, &mut t, 2);
        s.ym_write(1, 0x20, &mut t, 3); // TL of ch1 op3 (register 44h: operator slot 2 = op3)
        s.psg_write(0x8C, &mut t, 4);
        s.psg_write(0x1A, &mut t, 5); // tone 0 period 1ACh
        assert_eq!(texts(&t), ["key on ch3 ops 1234", "ch1 op3 TL=20h", "tone 0 period 1ACh"]);
    }

    #[test]
    fn the_ym_registers_are_stored_and_the_channels_follow_the_port() {
        let mut s = Sound::default();
        let mut t = Trace::on();
        let mut w = |s: &mut Sound, port: u8, reg: u8, v: u8| {
            s.ym_write(port * 2, reg, &mut t, 0);
            s.ym_write(port * 2 + 1, v, &mut t, 0);
        };
        w(&mut s, 1, 0x40, 0x7F); // port 1: channel 4
        w(&mut s, 0, 0x28, 0x00); // key off ch1
        w(&mut s, 0, 0x28, 0x14); // key on ch4 op1 (channel numbers 4-6 are 4-6, not 3-5)
        w(&mut s, 0, 0x28, 0x23); // 3 is not a channel
        w(&mut s, 0, 0x2B, 0x80);
        w(&mut s, 0, 0xA4, 0x2A); // block 5, F-number high 2
        w(&mut s, 0, 0xA0, 0x55);
        w(&mut s, 1, 0xB5, 0xC0 | 0x13);
        w(&mut s, 0, 0xB0, 0x3D);
        w(&mut s, 0, 0x33, 1); // x3 is not a channel
        assert_eq!(s.ym[1][0x40], 0x7F);
        assert_eq!(
            texts(&t),
            [
                "ch4 op1 TL=7Fh",
                "key off ch1",
                "key on ch4 ops 1",
                "key 23h: not a channel",
                "DAC on (ch6 is the DAC)",
                "ch1 block 5, F-number high bits 2",
                "ch1 F-number 255h, block 5",
                "ch5 pan L+R, AMS 1 FMS 3",
                "ch1 feedback 7 algorithm 5",
                "port 0 reg 33h = 01h: not a register",
            ]
        );
        assert_eq!(s.ym_status(), 0);
    }

    #[test]
    fn the_psg_decodes_volume_noise_and_two_byte_tones() {
        let mut s = Sound::default();
        let mut t = Trace::on();
        for b in [0x9F, 0xBA, 0xE5, 0xE3, 0xDF, 0xC1, 0x02] {
            s.psg_write(b, &mut t, 0);
        }
        assert_eq!(
            texts(&t),
            [
                "volume 0 15",
                "volume 1 10",
                "noise white, rate 1",
                "noise periodic, rate 3 (follows tone 2)",
                "volume 2 15",
                "tone 2 period 021h",
            ]
        );
        assert_eq!(s.psg[2], 0x21);
        assert_eq!(s.psg[5], 10);
    }

    #[test]
    fn psg_writes_reach_the_synth_and_its_state_is_saved() {
        let mut a = Sound::default();
        let mut t = Trace::default();
        for b in [0x80 | 0x0C, 0x1A, 0x90] {
            a.psg_write(b, &mut t, 0);
        }
        for _ in 0..16 * 100 + 5 {
            a.psg_step();
        }
        assert_eq!(a.synth.count, 100);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Sound::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(a.synth, b.synth);
    }

    #[test]
    fn save_and_restore() {
        let mut a = Sound::default();
        let mut t = Trace::default();
        a.ym_write(2, 0xB4, &mut t, 0);
        a.ym_write(3, 0xC7, &mut t, 0);
        a.psg_write(0x8C, &mut t, 0);
        a.psg_write(0x1A, &mut t, 0);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Sound::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.ym_addr, b.psg_latch, b.psg), (a.ym_addr, a.psg_latch, a.psg));
        assert_eq!(b.ym[1][0xB4], 0xC7);
    }
}
