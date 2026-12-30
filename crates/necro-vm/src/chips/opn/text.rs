//! The FM core in words and as JSON, for the lanes and the sound windows of the machines that have it. The
//! channels' names are the owner's: `name` gives channel 0-5's.

use super::slot::{EgPhase, MAX_ATT};
use super::{Ch3Mode, Opn, OP_OFFSET, STATUS_TIMER_A, STATUS_TIMER_B};
use crate::json::{arr, obj, str};

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The nearest equal-tempered note to `hz` (A4 = 440 Hz), "" for none.
pub fn note_name(hz: f64) -> String {
    if hz < 8.0 {
        return String::new();
    }
    let n = (12.0 * (hz / 440.0).log2()).round() as i32 + 69;
    format!("{}{}", NOTES[n.rem_euclid(12) as usize], n.div_euclid(12) - 1)
}

pub fn num(v: f64) -> String {
    format!("{v:.2}")
}

/// A pan's two bits, left above right.
pub fn pan_name(bits: u8) -> &'static str {
    ["off", "R", "L", "L+R"][bits as usize & 3]
}

/// The operators of a 4-bit mask: `1 2 4`.
pub fn operators(mask: u32) -> String {
    let ops: Vec<String> = (0..4).filter(|k| mask >> k & 1 != 0).map(|k| (k + 1).to_string()).collect();
    ops.join(" ")
}

/// The operator of an operator register, from bits 3-2 of its address: the chip's order 1, 3, 2, 4.
const OPERATOR: [u8; 4] = [1, 3, 2, 4];

/// The register `reg` of port `p` just set to `v`, in words; None if the core has none there.
pub fn register(y: &Opn, p: usize, reg: u8, v: u8, name: &dyn Fn(usize) -> String) -> Option<String> {
    let rv = &y.regs[p];
    if p == 0 {
        if let Some(text) = global(rv, reg, v, name) {
            return Some(text);
        }
    }
    if reg < 0x30 || reg & 3 == 3 {
        return None;
    }
    let ch = 3 * p + (reg & 3) as usize;
    let ch = if y.config().fitted(ch) { name(ch) } else { return None };
    Some(match reg {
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
            format!("{ch} op{op} {body}")
        }
        0xA0..=0xA2 => {
            let hb = rv[0xA4 + (reg & 3) as usize];
            format!("{ch} F-number {:03X}h, block {}", (hb as u16 & 7) << 8 | v as u16, hb >> 3 & 7)
        }
        0xA4..=0xA6 => format!("{ch} block {}, F-number high bits {}", v >> 3 & 7, v & 7),
        0xB0..=0xB2 => format!("{ch} feedback {} algorithm {}", v >> 3 & 7, v & 7),
        0xB4..=0xB6 => format!("{ch} pan {}, AMS {} FMS {}", pan_name(v >> 6), v >> 4 & 3, v & 7),
        _ => return None,
    })
}

/// Port 0's registers of the whole chip, and channel 3's own frequencies.
fn global(rv: &[u8; 256], reg: u8, v: u8, name: &dyn Fn(usize) -> String) -> Option<String> {
    Some(match reg {
        0x22 if v & 8 != 0 => format!("LFO on, frequency {}", v & 7),
        0x22 => "LFO off".to_string(),
        0x24 => format!("timer A high bits {v:02X}h"),
        0x25 => format!("timer A low bits {}", v & 3),
        0x26 => format!("timer B period {v:02X}h"),
        0x27 => {
            let mode = ["normal", "special", "CSM", "special"][(v >> 6) as usize];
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
            let flags = if flags.is_empty() { "none".into() } else { flags.join(" ") };
            format!("{} mode {mode}, timers: {flags}", name(2))
        }
        0x28 => {
            let ch = match v & 7 {
                c @ 0..=2 => name(c as usize),
                c @ 4..=6 => name(c as usize - 1),
                _ => return Some(format!("key {v:02X}h: not a channel")),
            };
            let ops: String = (0..4).filter(|b| v >> (4 + b) & 1 != 0).map(|b| char::from(b'1' + b)).collect();
            if ops.is_empty() {
                format!("key off {ch}")
            } else {
                format!("key on {ch} ops {ops}")
            }
        }
        0xA8..=0xAA | 0xAC..=0xAE => {
            // channel 3's special mode: a frequency for each of three operators
            // UNVERIFIED: which of the three registers is which operator
            let op = [3, 1, 2][(reg & 3) as usize];
            let lo = rv[0xA8 + (reg & 3) as usize];
            let hb = rv[0xAC + (reg & 3) as usize];
            let (block, f) = (hb >> 3 & 7, (hb as u16 & 7) << 8 | lo as u16);
            if reg >= 0xAC {
                format!("{} op{op} block {block}, F-number high bits {}", name(2), hb & 7)
            } else {
                format!("{} op{op} F-number {f:03X}h, block {block}", name(2))
            }
        }
        _ => return None,
    })
}

pub fn ch3_mode_name(y: &Opn) -> &'static str {
    match y.ch3_mode() {
        Ch3Mode::Normal => "normal",
        Ch3Mode::Special => "special",
        Ch3Mode::Csm => "CSM",
    }
}

pub fn lfo_json(y: &Opn) -> String {
    let v = y.regs[0][0x22];
    obj(&[("on", (v & 8 != 0).to_string()), ("rate", (v & 7).to_string())])
}

pub fn timers_json(y: &Opn) -> String {
    let control = y.regs[0][0x27];
    let (a, b) = y.timer_counters();
    let timer = |period: u16, counter: u16, bit: u8| {
        obj(&[
            ("period", period.to_string()),
            ("load", (control & bit != 0).to_string()),
            ("counter", counter.to_string()),
            ("enabled", (control & bit << 2 != 0).to_string()),
            ("overflowed", (y.status() & bit != 0).to_string()),
        ])
    };
    obj(&[("a", timer(y.period_a(), a, STATUS_TIMER_A)), ("b", timer(y.period_b(), b, STATUS_TIMER_B))])
}

/// The fitted channels with their operators, at `rate` samples a second; `output` gives channel 0-5's last
/// sample.
pub fn channels_json(y: &Opn, rate: f64, output: &dyn Fn(usize) -> i16) -> String {
    arr((0..6).filter(|&ch| y.config().fitted(ch)).map(|ch| {
        let (p, c) = (ch / 3, ch % 3);
        let r = &y.regs[p];
        let (b0, b4) = (r[0xB0 + c], r[0xB4 + c]);
        // operator 4 always plays the channel's frequency
        let f = y.op_freq(ch, 3);
        let (fnum, block) = (f & 0x7FF, f >> 11);
        let hz = (fnum as f64) * (1u32 << block) as f64 / 2.0 * rate / (1u32 << 20) as f64;
        let operators = arr((0..4).map(|op| {
            let reg = |base: usize| r[base + OP_OFFSET[op] as usize + c];
            let slot = &y.slots[ch * 4 + op];
            let phase = match slot.eg {
                EgPhase::Attack => "attack",
                EgPhase::Decay => "decay",
                EgPhase::Sustain => "sustain",
                EgPhase::Release if slot.att >= MAX_ATT => "off",
                EgPhase::Release => "release",
            };
            obj(&[
                ("key", slot.key.to_string()),
                ("phase", str(phase)),
                ("level", y.attenuation(ch, op).to_string()),
                ("tl", (reg(0x40) & 0x7F).to_string()),
                ("mul", (reg(0x30) & 15).to_string()),
                ("dt", (reg(0x30) >> 4 & 7).to_string()),
                ("ssg", (reg(0x90) & 15).to_string()),
            ])
        }));
        obj(&[
            ("algorithm", (b0 & 7).to_string()),
            ("feedback", (b0 >> 3 & 7).to_string()),
            ("pan", str(pan_name(b4 >> 6))),
            ("ams", (b4 >> 4 & 3).to_string()),
            ("fms", (b4 & 7).to_string()),
            ("fnum", fnum.to_string()),
            ("block", block.to_string()),
            ("note", obj(&[("name", str(&note_name(hz))), ("hz", num(hz))])),
            ("output", output(ch).to_string()),
            ("operators", operators),
        ])
    }))
}
