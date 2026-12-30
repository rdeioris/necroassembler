//! The sound chips: the YM2612 (`chips::opn`, with its DAC in `dac`), clocked by `Sound::ym_tick` once per 68000 tick, and the
//! PSG (`crate::chips::sn76489`), clocked by `Sound::psg_step` on the Z80's clock; their writes
//! decoded into text on the `YM` and `PSG` lanes; and the mix into the audio sample.
//!
//! At the end of each YM2612 sample (144 ticks, about 53,267 Hz) `ym_tick` returns the stereo
//! sample: the YM2612's left and right (`dac`: the six channels' 9-bit outputs with the ladder
//! offset, the DAC in place of channel 6 if $2B bit 7 is set, panned by $B4 bits 7-6, summed, in
//! 9-bit levels) times [`FM_GAIN`], plus the PSG's centred average over the sample times
//! [`PSG_LEVEL`]/16 on both sides, clamped to 16 bits. The `YM` lane gets the sample's key on and
//! off points ("ch2 key on 1 2 3 4"), its timer overflows, the DAC switching on and off (at the
//! $2B write), and a run while the busy flag is set.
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

pub mod dac;

use super::timing::{PSG_LEVEL, YM_BUSY_TICKS, YM_PAN_POWER_ON};
use crate::chips::opn::slot::{EgPhase, MAX_ATT};
use crate::chips::opn::{Ch3Mode, Config, Opn, OP_OFFSET};
use crate::chips::sn76489::Psg;
use crate::json::{arr, obj, str};
use crate::{Component, Lane, Reader, Trace, Writer};

/// The YM2612 on the 68000's clock: a prescaler of 6, six channels.
pub const YM2612: Config = Config {
    ticks_per_slot: 6,
    busy_after_address: 0,
    busy_after_data: YM_BUSY_TICKS,
    pan_power_on: YM_PAN_POWER_ON,
    channels: 0x3F,
};
/// 68000 ticks per sample.
pub const SAMPLE_TICKS: u32 = YM2612.sample_ticks();

/// The YM2612's sum of 9-bit levels to the 16-bit sample: 16 puts six channels at full scale
/// (±259 levels each with the ladder) just inside 16 bits.
pub const FM_GAIN: i32 = 16;

/// The YM2612's sample rate: the master clock / 7 / 144.
pub const SAMPLE_HZ: f64 = super::timing::MASTER_HZ as f64 / super::timing::MCLK_PER_CPU as f64 / SAMPLE_TICKS as f64;
/// The PSG's clock, the Z80's: the master clock / 15.
pub const PSG_HZ: f64 = super::timing::MASTER_HZ as f64 / super::timing::MCLK_PER_Z80 as f64;

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The nearest equal-tempered note to `hz` (A4 = 440 Hz), "" for none.
fn note_name(hz: f64) -> String {
    if hz < 8.0 {
        return String::new();
    }
    let n = (12.0 * (hz / 440.0).log2()).round() as i32 + 69;
    format!("{}{}", NOTES[n.rem_euclid(12) as usize], n.div_euclid(12) - 1)
}

fn num(v: f64) -> String {
    format!("{v:.2}")
}

pub struct Sound {
    /// The YM2612: its registers (and the register each port selected last), timers and status.
    pub ym: Opn,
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
        Sound { ym: Opn::new(YM2612), psg_latch: 0, psg: [0, 0, 0, 0, 15, 15, 15, 15], synth: Psg::default() }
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
    /// The YM2612's status, read at any of its four addresses: bit 7 busy, bits 1-0 timers B and A.
    pub fn ym_status(&self) -> u8 {
        self.ym.status()
    }

    /// One 68000 tick for the YM2612, at `cycle`: a run on the `YM` lane while it is busy; at the
    /// end of a sample, its key edges and timer overflows on the lane, and the mixed stereo sample.
    pub fn ym_tick(&mut self, trace: &mut Trace, cycle: u64) -> Option<(i16, i16)> {
        if self.ym.busy() {
            trace.span(Lane::Ym, cycle, "busy", 0, || "busy".to_string());
        }
        if !self.ym.tick() {
            return None;
        }
        if trace.enabled {
            let (on, off) = self.ym.key_edges();
            for ch in 0..6 {
                for (edges, what) in [(on, "on"), (off, "off")] {
                    let ops = edges >> (ch * 4) & 15;
                    if ops != 0 {
                        trace.point(Lane::Ym, cycle, "key", || {
                            let ops: Vec<String> =
                                (0..4).filter(|k| ops >> k & 1 != 0).map(|k| (k + 1).to_string()).collect();
                            format!("ch{} key {what} {}", ch + 1, ops.join(" "))
                        });
                    }
                }
            }
            for (bit, name) in [(1, "A"), (2, "B")] {
                if self.ym.overflows() & bit != 0 {
                    trace.point(Lane::Ym, cycle, "timer", || format!("timer {name} overflow"));
                }
            }
        }
        Some(self.mix())
    }

    /// Channel `ch`'s (0-5) output into the DAC for the sample just finished: the DAC's value for
    /// channel 6 while $2B bit 7 is set.
    pub fn ym_channel_output(&self, ch: usize) -> i16 {
        if ch == 5 && self.dac_on() {
            dac::dac_sample(self.ym.regs[0][0x2A])
        } else {
            self.ym.channel_output(ch)
        }
    }

    /// Whether the DAC replaces channel 6 ($2B bit 7).
    pub fn dac_on(&self) -> bool {
        self.ym.regs[0][0x2B] & 0x80 != 0
    }

    /// The stereo sample of the YM2612 sample just finished, with the PSG's average over it (which
    /// starts again).
    fn mix(&mut self) -> (i16, i16) {
        let out: [i16; 6] = std::array::from_fn(|ch| self.ym_channel_output(ch));
        let pan: [u8; 6] = std::array::from_fn(|ch| self.ym.regs[ch / 3][0xB4 + ch % 3] >> 6);
        let (l, r) = dac::mix(out, pan);
        let psg = self.synth.take_centred() * PSG_LEVEL / 16;
        let side = |fm: i32| (fm * FM_GAIN + psg).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        (side(l), side(r))
    }

    /// A byte written at `$A04000 + port`: 0 selects a register on port 0, 1 sets it, 2 and 3 are
    /// the same for port 1. Setting one is a point on the `YM` lane. (`port` is the low two bits of the address.)
    pub fn ym_write(&mut self, port: u8, v: u8, trace: &mut Trace, cycle: u64) {
        let p = (port >> 1 & 1) as usize;
        let reg = self.ym.addr[p];
        let dac = self.dac_on();
        self.ym.write(port, v);
        if port & 1 == 0 {
            return;
        }
        trace.point(Lane::Ym, cycle, "ym", || self.ym_text(p, reg, v));
        if self.dac_on() != dac {
            trace.point(Lane::Ym, cycle, "dac", || format!("DAC {}", if dac { "off" } else { "on" }));
        }
    }

    /// The register `reg` of port `p` just set to `v`, in words.
    fn ym_text(&self, p: usize, reg: u8, v: u8) -> String {
        let rv = &self.ym.regs[p];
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

impl Sound {
    /// The sound chips' state as JSON: `ym` (registers, timers, LFO, channel 3's mode, the DAC and
    /// the six channels with their operators) and `psg` (the tones, the noise and the latch).
    pub fn state_json(&self) -> String {
        let y = &self.ym;
        let h2 = |v: u8| format!("\"{v:02X}\"");
        let control = y.regs[0][0x27];
        let (counter_a, counter_b) = y.timer_counters();
        let timer = |period: u16, counter: u16, bit: u8| {
            obj(&[
                ("period", period.to_string()),
                ("load", (control & bit != 0).to_string()),
                ("counter", counter.to_string()),
                ("enabled", (control & bit << 2 != 0).to_string()),
                ("overflowed", (y.status() & bit != 0).to_string()),
            ])
        };
        let ch3mode = match y.ch3_mode() {
            Ch3Mode::Normal => "normal",
            Ch3Mode::Special => "special",
            Ch3Mode::Csm => "CSM",
        };
        let channels = arr((0..6).map(|ch| {
            let (p, c) = (ch / 3, ch % 3);
            let r = &y.regs[p];
            let (b0, b4) = (r[0xB0 + c], r[0xB4 + c]);
            // operator 4 always plays the channel's frequency
            let f = y.op_freq(ch, 3);
            let (fnum, block) = (f & 0x7FF, f >> 11);
            let hz = (fnum as f64) * (1u32 << block) as f64 / 2.0 * SAMPLE_HZ / (1u32 << 20) as f64;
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
                ("pan", str(["off", "R", "L", "L+R"][(b4 >> 6) as usize])),
                ("ams", (b4 >> 4 & 3).to_string()),
                ("fms", (b4 & 7).to_string()),
                ("fnum", fnum.to_string()),
                ("block", block.to_string()),
                ("note", obj(&[("name", str(&note_name(hz))), ("hz", num(hz))])),
                ("output", self.ym_channel_output(ch).to_string()),
                ("operators", operators),
            ])
        }));
        let ym = obj(&[
            ("regs", arr(y.regs.iter().map(|port| arr(port.iter().map(|&v| h2(v)))))),
            ("addr", arr(y.addr.iter().map(|&v| h2(v)))),
            ("busy", y.busy().to_string()),
            ("timers", obj(&[("a", timer(y.period_a(), counter_a, 1)), ("b", timer(y.period_b(), counter_b, 2))])),
            (
                "lfo",
                obj(&[("on", (y.regs[0][0x22] & 8 != 0).to_string()), ("rate", (y.regs[0][0x22] & 7).to_string())]),
            ),
            ("ch3mode", str(ch3mode)),
            ("dac", obj(&[("on", self.dac_on().to_string()), ("value", y.regs[0][0x2A].to_string())])),
            ("channels", channels),
        ]);
        let p = &self.synth;
        let tone_hz = |period: u16| PSG_HZ / 32.0 / period.max(1) as f64;
        let tones = arr((0..3).map(|ch| {
            obj(&[
                ("period", p.period(ch).to_string()),
                ("hz", num(tone_hz(p.period(ch)))),
                ("volume", p.volume(ch).to_string()),
            ])
        }));
        let noise = p.noise();
        let rate = match noise & 3 {
            3 => "tone 2".to_string(),
            r => (0x10u16 << r).to_string(),
        };
        let psg = obj(&[
            ("tones", tones),
            (
                "noise",
                obj(&[
                    ("mode", str(if noise & 4 != 0 { "white" } else { "periodic" })),
                    ("rate", str(&rate)),
                    ("volume", p.volume(3).to_string()),
                ]),
            ),
            ("latch", h2(p.latch())),
        ]);
        obj(&[("ym", ym), ("psg", psg)])
    }
}

impl Component for Sound {
    fn save(&self, w: &mut Writer) {
        self.ym.save(w);
        w.u8(self.psg_latch);
        for r in self.psg {
            w.u16(r);
        }
        self.synth.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.ym.restore(r);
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

    fn set(s: &mut Sound, port: u8, reg: u8, v: u8) {
        s.ym.write(port * 2, reg);
        s.ym.write(port * 2 + 1, v);
    }

    /// The next `n` samples, ticking the YM2612 (and the PSG, 15/7 Z80 clocks a tick on average).
    fn samples(s: &mut Sound, n: usize, t: &mut Trace) -> Vec<(i16, i16)> {
        let mut out = vec![];
        let mut cycle = 0;
        let mut z80 = 0;
        while out.len() < n {
            z80 += 7;
            while z80 >= 15 {
                z80 -= 15;
                s.psg_step();
            }
            if let Some(v) = s.ym_tick(t, cycle) {
                out.push(v);
            }
            cycle += 1;
        }
        out
    }

    /// Channel 1, algorithm 7, operator 4 alone keyed on at TL 0 with an instant attack, panned
    /// `pan`, block 4 F-number 1083: 440.1 Hz at 53,267 Hz.
    fn a4(pan: u8) -> Sound {
        let mut s = Sound::default();
        set(&mut s, 0, 0xB0, 7);
        set(&mut s, 0, 0xB4, pan);
        set(&mut s, 0, 0x3C, 0x01); // op4 DT 0 MUL 1
        set(&mut s, 0, 0x4C, 0x00); // TL 0
        set(&mut s, 0, 0x5C, 0x1F); // AR 31
        set(&mut s, 0, 0xA4, 4 << 3 | (1083 >> 8) as u8);
        set(&mut s, 0, 0xA0, (1083 & 0xFF) as u8);
        set(&mut s, 0, 0x28, 0x80); // key on ch1 op4
        s
    }

    #[test]
    fn a_sine_at_a4_crosses_zero_880_times_a_second() {
        let mut s = a4(0xC0);
        let rate = SAMPLE_HZ.round() as usize;
        assert_eq!(rate, 53_267);
        let v = samples(&mut s, rate, &mut Trace::default());
        let crossings = v.windows(2).filter(|w| (w[0].0 < 0) != (w[1].0 < 0)).count();
        let hz = crossings as f64 / 2.0;
        assert!((hz - 440.0).abs() <= 1.0, "{hz} Hz");
        let peak = v.iter().map(|x| x.0).max().unwrap();
        assert_eq!(peak as i32, 255 * FM_GAIN, "a full-scale sine: 9-bit 255");
        assert_eq!(
            v.iter().map(|x| x.0).min().unwrap() as i32,
            (-256 - crate::genesis::timing::YM_LADDER - crate::genesis::timing::YM_LADDER_NEGATIVE) * FM_GAIN
        );
        assert!(v.iter().all(|x| x.0 == x.1), "L+R");
    }

    #[test]
    fn the_pans_power_on_at_left_and_right() {
        let s = Sound::default();
        for port in 0..2 {
            assert_eq!(s.ym.regs[port][0xB4..=0xB6], [0xC0; 3], "port {port}");
        }
        assert_eq!(s.state_json().matches("\"pan\":\"L+R\"").count(), 6);
        // a channel keyed on without a $B4 write is heard on both sides
        let mut s = a4(0xC0);
        s.ym.regs[0][0xB4] = Sound::default().ym.regs[0][0xB4];
        let v = samples(&mut s, 500, &mut Trace::default());
        assert!(v.iter().any(|x| x.0 != 0) && v.iter().all(|x| x.0 == x.1));
    }

    #[test]
    fn pan_masks_a_side() {
        for (pan, left, right) in [(0x80, true, false), (0x40, false, true), (0x00, false, false)] {
            let mut s = a4(pan);
            let v = samples(&mut s, 500, &mut Trace::default());
            assert_eq!(v.iter().any(|x| x.0 != 0), left, "pan {pan:02X}h left");
            assert_eq!(v.iter().any(|x| x.1 != 0), right, "pan {pan:02X}h right");
        }
    }

    #[test]
    fn the_dac_reproduces_a_ramp() {
        let mut s = Sound::default();
        set(&mut s, 1, 0xB6, 0xC0); // channel 6 L+R
        set(&mut s, 0, 0x2B, 0x80);
        let mut t = Trace::default();
        let mut got = vec![];
        for v in 0..=255u8 {
            set(&mut s, 0, 0x2A, v);
            got.push(samples(&mut s, 1, &mut t)[0]);
        }
        let gap = crate::genesis::timing::YM_LADDER + crate::genesis::timing::YM_LADDER_NEGATIVE;
        for (v, &(l, r)) in got.iter().enumerate() {
            let level = (v as i32 - 128) * 2;
            let want = (if level >= 0 { level } else { level - gap }) * FM_GAIN;
            assert_eq!((l as i32, r as i32), (want, want), "value {v:02X}h");
        }
        assert!(got.windows(2).all(|w| w[1].0 > w[0].0), "rising");
        assert_eq!(got[128].0 - got[127].0, (2 + gap as i16) * FM_GAIN as i16, "the ladder's step at zero");
        // off again: channel 6 is the FM channel, silent
        set(&mut s, 0, 0x2B, 0x00);
        assert_eq!(samples(&mut s, 1, &mut t)[0], (0, 0));
    }

    #[test]
    fn the_psg_is_mixed_on_both_sides() {
        let mut s = Sound::default();
        let mut t = Trace::default();
        for b in [0x80, 0x00, 0x90] {
            s.psg_write(b, &mut t, 0); // tone 0 period 0 (held high), volume 0
        }
        samples(&mut s, 1, &mut t);
        let v = samples(&mut s, 3, &mut t);
        let want = (4096 * PSG_LEVEL / 16) as i16;
        assert_eq!(v, [(want, want); 3]);
        // a tone's swing against the DAC's $00-$FF square's (517 levels): between the references'
        // 0.215 (BlastEm 1.0) and 0.376 (MAME 0.276), timing::PSG_LEVEL
        let ratio = (2 * 4096 * PSG_LEVEL / 16) as f64 / (517 * FM_GAIN) as f64;
        assert!((0.215..0.376).contains(&ratio), "{ratio}");
    }

    #[test]
    fn the_ym_lane_shows_keys_timers_the_dac_and_busy() {
        let mut s = Sound::default();
        let mut t = Trace::on();
        s.ym_write(0, 0x28, &mut t, 0);
        s.ym_write(1, 0xF1, &mut t, 0); // key on ch2, all four
        s.ym_write(0, 0x24, &mut t, 0);
        s.ym_write(1, 0xFF, &mut t, 0);
        s.ym_write(0, 0x25, &mut t, 0);
        s.ym_write(1, 0x03, &mut t, 0);
        s.ym_write(0, 0x27, &mut t, 0);
        s.ym_write(1, 0x01, &mut t, 0); // timer A: 1023, loaded
        s.ym_write(0, 0x2B, &mut t, 0);
        s.ym_write(1, 0x80, &mut t, 0);
        s.ym_write(1, 0x80, &mut t, 0); // again: no change
        let tick = |s: &mut Sound, t: &mut Trace, from: u64, to: u64| {
            for c in from..to {
                s.ym_tick(t, c);
            }
        };
        tick(&mut s, &mut t, 0, 288);
        s.ym_write(0, 0x28, &mut t, 288);
        s.ym_write(1, 0x51, &mut t, 288); // ch2: ops 1 and 3 stay, 2 and 4 off
        tick(&mut s, &mut t, 288, 432);
        let texts: Vec<(u64, &str)> =
            t.points.iter().filter(|p| p.kind != "ym").map(|p| (p.cycle, p.text.as_str())).collect();
        assert_eq!(
            texts,
            [
                (0, "DAC on"),
                (143, "ch2 key on 1 2 3 4"),
                (143, "timer A overflow"),
                (287, "timer A overflow"),
                (431, "ch2 key off 2 4"),
                (431, "timer A overflow"),
            ]
        );
        let busy: Vec<(u64, u64)> = t.runs.iter().filter(|r| r.lane == Lane::Ym).map(|r| (r.from, r.to)).collect();
        assert_eq!(busy, [(0, 191), (288, 431)], "a busy run after each data write");
    }

    #[test]
    fn the_state_has_the_ym2612s_and_the_psgs_fields() {
        let mut s = a4(0xC0);
        let mut t = Trace::default();
        set(&mut s, 0, 0x2A, 0x9C);
        samples(&mut s, 10, &mut t);
        for b in [0x8E, 0x0F, 0x93, 0xE6, 0xF4] {
            s.psg_write(b, &mut t, 0);
        }
        let j = s.state_json();
        for key in [
            "\"ym\":{\"regs\":[[\"00\",",
            "\"addr\":[\"2A\",\"00\"]",
            "\"busy\":false",
            "\"timers\":{\"a\":{\"period\":0,\"load\":false,\"counter\":0,\"enabled\":false,\"overflowed\":false},\"b\":{",
            "\"lfo\":{\"on\":false,\"rate\":0}",
            "\"ch3mode\":\"normal\"",
            "\"dac\":{\"on\":false,\"value\":156}",
            "\"channels\":[{\"algorithm\":7,\"feedback\":0,\"pan\":\"L+R\",\"ams\":0,\"fms\":0,\"fnum\":1083,\"block\":4,\"note\":{\"name\":\"A4\",\"hz\":440.13}",
            "\"operators\":[{\"key\":false,\"phase\":\"off\",\"level\":1023,",
            "{\"key\":true,\"phase\":\"sustain\",\"level\":0,\"tl\":0,\"mul\":1,\"dt\":0,\"ssg\":0}]",
            "\"psg\":{\"tones\":[{\"period\":254,\"hz\":440.40,\"volume\":3}",
            "\"noise\":{\"mode\":\"white\",\"rate\":\"64\",\"volume\":4},\"latch\":\"F4\"}",
        ] {
            assert!(j.contains(key), "{key} in {j}");
        }
        assert_eq!(j.matches("\"operators\"").count(), 6);
        assert_eq!(j.matches("\"phase\"").count(), 24);
        assert_eq!(j.matches('{').count(), j.matches('}').count());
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
        assert_eq!(s.ym.regs[1][0x40], 0x7F);
        assert_eq!(
            texts(&t),
            [
                "ch4 op1 TL=7Fh",
                "key off ch1",
                "key on ch4 ops 1",
                "key 23h: not a channel",
                "DAC on (ch6 is the DAC)",
                "DAC on",
                "ch1 block 5, F-number high bits 2",
                "ch1 F-number 255h, block 5",
                "ch5 pan L+R, AMS 1 FMS 3",
                "ch1 feedback 7 algorithm 5",
                "port 0 reg 33h = 01h: not a register",
            ]
        );
        assert_eq!(s.ym_status(), 0x80, "busy after a data write");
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
        assert_eq!((b.psg_latch, b.psg), (a.psg_latch, a.psg));
        assert_eq!(b.ym, a.ym);
        assert_eq!(b.ym.regs[1][0xB4], 0xC7);
    }
}
