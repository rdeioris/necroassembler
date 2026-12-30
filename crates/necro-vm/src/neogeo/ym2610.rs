//! The YM2610: four FM channels (`chips::opn`, whose channels 2, 3, 5 and 6 are its FM 1 to 4), the SSG, the
//! six ADPCM-A channels and ADPCM-B, their registers, and the mix.
//!
//! The Z80 has four ports: an address and a data port for each half ($04 and $05, $06 and $07).
//!
//! | Registers       | First half (A)                          | Second half (B)   |
//! |-----------------|-----------------------------------------|-------------------|
//! | $00-$0D         | the SSG, the only ones that read back   | ADPCM-A, $00-$2D  |
//! | $10-$1C         | ADPCM-B, and $1C the end flags' mask    |                   |
//! | $21-$2F         | the LFO, the timers, the FM keys        |                   |
//! | $30-$B6         | FM 1 and 2                              | FM 3 and 4        |
//!
//! Reading $04 gives busy (bit 7) and the timers' flags (1 B, 0 A), whose OR is the interrupt; $06 the end
//! flags: bit 7 ADPCM-B, 5-0 ADPCM-A. A 1 written to $1C clears a flag and keeps it down; a 0 lets it rise.
//!
//! The YM2608's manual asks for clocks between writes: 17 after an address and 83 after a datum (47 from $A0
//! on) in the FM and ADPCM-A registers, 576 after ADPCM-A's keys, none in the SSG's and ADPCM-B's. The chip
//! takes a write that comes sooner here, and the `YM2610` lane marks it. ESTIMATE: the busy flag is up for 32 of
//! the chip's cycles (slots) after any datum, as the YM2612's; MAME 0.276 answers the same.
//!
//! **The mix**, once in 216 ticks: the FM channels' 14 bits, both ADPCMs and the SSG, at the levels below, on
//! the sides their pans say (the SSG on both), limited to 16 bits. The SSG's output is always positive: the
//! console's capacitor takes its constant part away, here a first-order filter. ESTIMATE: at 2 Hz.

use super::timing::{TICKS_PER_SAMPLE, TICKS_PER_SLOT};
use crate::chips::adpcm_a::{self, AdpcmA};
use crate::chips::adpcm_b::{self, AdpcmB};
use crate::chips::opn::text::{self, num, operators, pan_name};
use crate::chips::opn::{Config, Opn};
use crate::chips::ssg::{self, Ssg};
use crate::json::{arr, obj, str};
use crate::{Component, Lane, Reader, Trace, Writer};

/// Ticks of `n` clocks of the chip (3 mclk), rounded up.
const fn ticks(n: u32) -> u16 {
    (n * 3).div_ceil(2) as u16
}

const AFTER_ADDRESS: u16 = ticks(17);
const AFTER_DATA: u16 = ticks(83);
/// The busy flag after a datum, any register's.
const BUSY: u16 = 32 * TICKS_PER_SLOT as u16;
/// After $A0-$B6.
const AFTER_CHANNEL: u16 = ticks(47);
/// After ADPCM-A's $00.
const AFTER_KEYS: u16 = ticks(576);

pub const FM: Config = Config {
    ticks_per_slot: TICKS_PER_SLOT as u8,
    // the busy flag is this chip's own: `busy`
    busy_after_address: 0,
    busy_after_data: 0,
    pan_power_on: 0xC0,
    channels: 0b110110,
    channel_limit: i16::MAX,
};
/// FM 1-4 among the core's six channels.
pub const FM_CHANNELS: [usize; 4] = [1, 2, 4, 5];

const SSG_STEP: u16 = ticks(ssg::STEP_CLOCKS);
const ADPCM_A_TURN: u16 = ticks(adpcm_a::STEP_CLOCKS);

/// The parts' levels in the mix, in 64ths of their own 16 bits (the FM's channel has 14). ESTIMATE: no document
/// gives them; they are the ones in MAME 0.276's recordings of tests/vm/neogeo's ssg, fm, adpcm_a and adpcm_b, the
/// whole 2% louder.
const FM_LEVEL: i32 = 32;
const ADPCM_A_LEVEL: i32 = 30;
const ADPCM_B_LEVEL: i32 = 32;
const SSG_LEVEL: i32 = 73;
/// The filter's memory: 2^12 samples.
const DC_SHIFT: u32 = 12;

/// The bit of ADPCM-B in the end flags.
pub const END_B: u8 = 0x80;

/// What the last tick or write did. Cleared at the start of every tick.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Events {
    /// The FM operators keyed on in the sample just ended, bit core channel x 4 + operator.
    pub fm_keys: u32,
    /// ADPCM-A's channels keyed on, by bit.
    pub adpcm_a: u8,
    pub adpcm_b: bool,
    /// Samples ended, by bit of the end flags.
    pub ended: u8,
    /// The register written: the half in bit 8.
    pub reg: Option<u16>,
    /// The timers that ran out: bit 0 A, 1 B.
    pub timers: u8,
}

pub struct Ym2610 {
    pub fm: Opn,
    pub ssg: Ssg,
    pub a: AdpcmA,
    pub b: AdpcmB,
    /// The register each half has selected.
    pub addr: [u8; 2],
    /// $1C, and the flags it masks.
    pub mask: u8,
    pub ends: u8,
    /// Ticks the busy flag stays up, and until the manual allows the next write.
    busy: u16,
    wait: u16,
    /// Ticks since the SSG's last step, and since ADPCM-A's last turn.
    ssg_ticks: u16,
    a_ticks: u16,
    /// The SSG's output now, and its sum over the sample's ticks.
    ssg_now: i32,
    ssg_sum: i32,
    /// The SSG's constant part, `DC_SHIFT` bits of fraction.
    dc: i32,
    pub events: Events,
}

impl Default for Ym2610 {
    fn default() -> Ym2610 {
        Ym2610 {
            fm: Opn::new(FM),
            ssg: Ssg::default(),
            a: AdpcmA::default(),
            b: AdpcmB::default(),
            addr: [0; 2],
            mask: 0,
            ends: 0,
            busy: 0,
            wait: 0,
            ssg_ticks: 0,
            a_ticks: 0,
            ssg_now: 0,
            ssg_sum: 0,
            dc: 0,
            events: Events::default(),
        }
    }
}

fn fm_name(core: usize) -> String {
    match FM_CHANNELS.iter().position(|&c| c == core) {
        Some(n) => format!("FM {}", n + 1),
        None => format!("no channel ({core} of the core's)"),
    }
}

impl Ym2610 {
    /// The reset line. The divisions of the clock go on, so a sample still ends every 216 ticks.
    pub fn reset(&mut self) {
        self.fm.reset();
        let fm = std::mem::replace(&mut self.fm, Opn::new(FM));
        *self = Ym2610 { fm, ssg_ticks: self.ssg_ticks, a_ticks: self.a_ticks, dc: self.dc, ..Default::default() };
    }

    /// The interrupt line: a timer's flag is up.
    pub fn irq(&self) -> bool {
        self.fm.status() & 3 != 0
    }

    pub fn read(&self, port: u8) -> u8 {
        match port & 3 {
            0 => ((self.busy > 0) as u8) << 7 | self.fm.status() & 3,
            1 => self.ssg.regs.get(self.addr[0] as usize).copied().unwrap_or(0),
            2 => self.ends,
            _ => 0,
        }
    }

    pub fn write(&mut self, port: u8, v: u8, trace: &mut Trace, cycle: u64) {
        let half = (port >> 1 & 1) as usize;
        if self.wait > 0 {
            let left = self.wait as u32 * 2 / 3;
            trace.point(Lane::Ym2610, cycle, "soon", || {
                format!("written {left} of the chip's clocks before the manual allows it")
            });
        }
        if port & 1 == 0 {
            self.addr[half] = v;
            // the FM's own address is set with each datum
            self.wait = if self.waits(half) { AFTER_ADDRESS } else { 0 };
            return;
        }
        let reg = self.addr[half];
        self.events.reg = Some((half as u16) << 8 | reg as u16);
        self.wait = match (half, reg) {
            (1, 0) => AFTER_KEYS,
            (_, 0xA0..) => AFTER_CHANNEL,
            _ if self.waits(half) => AFTER_DATA,
            _ => 0,
        };
        self.busy = BUSY;
        match (half, reg) {
            (0, 0x00..=0x0D) => {
                self.ssg.write(reg, v);
                self.ssg_now = self.ssg.output();
            }
            (0, 0x10..=0x1B) => self.events.adpcm_b |= self.b.write(reg - 0x10, v),
            (0, 0x1C) => {
                self.mask = v & 0xBF;
                self.ends &= !v;
            }
            (1, 0x00..=0x2F) => self.events.adpcm_a |= self.a.write(reg, v),
            (_, 0x20..) => {
                self.fm.write((half as u8) << 1, reg);
                self.fm.write((half as u8) << 1 | 1, v);
            }
            _ => {}
        }
        trace.point(Lane::Ym2610, cycle, "ym", || self.text(half, reg, v));
        self.trace_starts(trace, cycle, half, reg, v);
    }

    /// Whether the register selected is in a part that needs time: FM, or ADPCM-A.
    fn waits(&self, half: usize) -> bool {
        half == 1 || self.addr[0] >= 0x20
    }

    fn trace_starts(&self, trace: &mut Trace, cycle: u64, half: usize, reg: u8, v: u8) {
        if !trace.enabled {
            return;
        }
        match (half, reg) {
            (0, 0x10) if self.events.adpcm_b => trace.point(Lane::Adpcm, cycle, "start", || {
                let b = &self.b;
                let again = if b.repeats() { ", repeating" } else { "" };
                format!("ADPCM-B starts: ${:06X}-${:06X} at {} Hz{again}", b.start(), b.stop(), self.rate_b() as u32)
            }),
            (0, 0x10) => trace.point(Lane::Adpcm, cycle, "stop", || "ADPCM-B stopped".into()),
            (1, 0) => {
                for ch in (0..6).filter(|ch| v >> ch & 1 != 0) {
                    if v & 0x80 != 0 {
                        trace.point(Lane::Adpcm, cycle, "stop", || format!("ADPCM-A {} stopped", ch + 1));
                    } else {
                        trace.point(Lane::Adpcm, cycle, "start", || {
                            format!("ADPCM-A {} starts: ${:06X}-${:06X}", ch + 1, self.a.start(ch), self.a.stop(ch))
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// ADPCM-B's samples a second, on the MVS's clock.
    fn rate_b(&self) -> f64 {
        8_000_000.0 / 144.0 * self.b.delta_n() as f64 / 65536.0
    }

    fn end(&mut self, bit: u8, trace: &mut Trace, cycle: u64) {
        self.events.ended |= bit;
        let raised = bit & !self.mask;
        self.ends |= raised;
        trace.point(Lane::Adpcm, cycle, "end", || {
            let name = if bit == END_B { "ADPCM-B".into() } else { format!("ADPCM-A {}", bit.trailing_zeros() + 1) };
            format!("{name} ended{}", if raised == 0 { " (its flag is masked)" } else { "" })
        });
    }

    /// One tick, with the V ROMs of the two ADPCMs; the stereo sample if one ended.
    pub fn tick(&mut self, v1: &[u8], v2: &[u8], trace: &mut Trace, cycle: u64) -> Option<(i16, i16)> {
        self.events = Events::default();
        if self.busy > 0 {
            trace.span(Lane::Ym2610, cycle, "busy", 0, || "busy".into());
            self.busy -= 1;
        }
        self.wait = self.wait.saturating_sub(1);
        self.ssg_ticks += 1;
        if self.ssg_ticks == SSG_STEP {
            self.ssg_ticks = 0;
            self.ssg.step();
            self.ssg_now = self.ssg.output();
        }
        self.ssg_sum += self.ssg_now;
        self.a_ticks += 1;
        if self.a_ticks == ADPCM_A_TURN {
            self.a_ticks = 0;
            let turn = self.a.step(v1);
            if let Some(addr) = turn.read {
                trace.point(Lane::Adpcm, cycle, "read", || {
                    let v = v1.get(addr as usize).copied().unwrap_or(0);
                    format!("ADPCM-A {} reads V1 ${addr:06X}: ${v:02X}", turn.channel + 1)
                });
            }
            if turn.ended {
                self.end(1 << turn.channel, trace, cycle);
            }
        }
        if !self.fm.tick() {
            return None;
        }
        self.events.timers = self.fm.overflows();
        self.events.fm_keys = self.fm.key_edges().0;
        if trace.enabled {
            self.trace_sample(trace, cycle);
        }
        let did = self.b.sample(v2);
        if let Some(addr) = did.read {
            trace.point(Lane::Adpcm, cycle, "read", || {
                let v = v2.get(addr as usize).copied().unwrap_or(0);
                format!("ADPCM-B reads V2 ${addr:06X}: ${v:02X}")
            });
        }
        if did.ended {
            self.end(END_B, trace, cycle);
        }
        Some(self.mix())
    }

    /// The key edges and timers of the sample just ended, on the lane.
    fn trace_sample(&self, trace: &mut Trace, cycle: u64) {
        let (on, off) = self.fm.key_edges();
        for (n, core) in FM_CHANNELS.into_iter().enumerate() {
            for (edges, what) in [(on, "on"), (off, "off")] {
                let ops = edges >> (core * 4) & 15;
                if ops != 0 {
                    trace.point(Lane::Ym2610, cycle, "key", || format!("FM {} key {what} {}", n + 1, operators(ops)));
                }
            }
        }
        for (bit, name) in [(1, "A"), (2, "B")] {
            if self.events.timers & bit != 0 {
                trace.point(Lane::Ym2610, cycle, "timer", || format!("timer {name} ran out"));
            }
        }
    }

    fn mix(&mut self) -> (i16, i16) {
        let mut sides = [0i32; 2];
        let mut add = |out: i32, pan: u8| {
            sides[0] += out * (pan >> 1 & 1) as i32;
            sides[1] += out * (pan & 1) as i32;
        };
        for core in FM_CHANNELS {
            add(self.fm.channel_output(core) as i32 * FM_LEVEL, self.fm.regs[core / 3][0xB4 + core % 3] >> 6);
        }
        for ch in 0..6 {
            add(self.a.output(ch) * ADPCM_A_LEVEL, self.a.pan(ch));
        }
        add(self.b.output() * ADPCM_B_LEVEL, self.b.pan());
        let ssg = std::mem::take(&mut self.ssg_sum) / TICKS_PER_SAMPLE as i32;
        self.dc += ((ssg << DC_SHIFT) - self.dc) >> DC_SHIFT;
        add((ssg - (self.dc >> DC_SHIFT)) * SSG_LEVEL, 3);
        let [l, r] = sides.map(|v| (v >> 6).clamp(i16::MIN as i32, i16::MAX as i32) as i16);
        (l, r)
    }

    /// The register `reg` of `half` just set to `v`, in words.
    fn text(&self, half: usize, reg: u8, v: u8) -> String {
        let volume = |v: u8| {
            if v & 0x10 != 0 {
                "the envelope".to_string()
            } else {
                (v & 15).to_string()
            }
        };
        match (half, reg) {
            (0, 0..=5) => {
                let ch = reg as usize / 2;
                format!("SSG {} period {}", ['A', 'B', 'C'][ch], self.ssg.tone_period(ch))
            }
            (0, 6) => format!("SSG noise period {}", v & 31),
            (0, 7) => {
                let on = |shift: u8| -> String {
                    let s: String = (0..3).filter(|b| v >> (shift + b) & 1 == 0).map(|b| (b'A' + b) as char).collect();
                    if s.is_empty() {
                        "none".into()
                    } else {
                        s
                    }
                };
                format!("SSG tones {}, noise {}", on(0), on(3))
            }
            (0, 8..=10) => format!("SSG {} volume {}", ['A', 'B', 'C'][reg as usize - 8], volume(v)),
            (0, 11 | 12) => format!("SSG envelope period {}", self.ssg.envelope_period()),
            (0, 13) => format!("SSG envelope shape {}", v & 15),
            (0, 0x10) => {
                let bits: Vec<_> = [(adpcm_b::START, "start"), (adpcm_b::REPEAT, "repeat"), (adpcm_b::RESET, "reset")]
                    .into_iter()
                    .filter(|b| v & b.0 != 0)
                    .map(|b| b.1)
                    .collect();
                format!("ADPCM-B {}", if bits.is_empty() { "stop".into() } else { bits.join(" ") })
            }
            (0, 0x11) => format!("ADPCM-B pan {}", pan_name(v >> 6)),
            (0, 0x12 | 0x13) => format!("ADPCM-B starts at ${:06X}", self.b.start()),
            (0, 0x14 | 0x15) => format!("ADPCM-B stops at ${:06X}", self.b.stop()),
            (0, 0x19 | 0x1A) => format!("ADPCM-B Delta-N ${:04X}: {} Hz", self.b.delta_n(), self.rate_b() as u32),
            (0, 0x1B) => format!("ADPCM-B volume {v}"),
            (0, 0x1C) => format!("end flags cleared and masked: ${v:02X}"),
            (1, 0) => {
                let list = six(v);
                format!("ADPCM-A {} {list}", if v & 0x80 != 0 { "stop" } else { "start" })
            }
            (1, 1) => format!("ADPCM-A master volume {}", v & 63),
            (1, 0x08..=0x0D) => format!("ADPCM-A {} volume {}, pan {}", reg - 7, v & 31, pan_name(v >> 6)),
            (1, 0x10..=0x1D) if reg & 7 < 6 => {
                let ch = (reg & 7) as usize;
                format!("ADPCM-A {} starts at ${:06X}", ch + 1, self.a.start(ch))
            }
            (1, 0x20..=0x2D) if reg & 7 < 6 => {
                let ch = (reg & 7) as usize;
                format!("ADPCM-A {} stops at ${:06X}", ch + 1, self.a.stop(ch))
            }
            (0, 0x20..) | (1, 0x30..) => {
                text::register(&self.fm, half, reg, v, &fm_name).unwrap_or_else(|| self.unused(half, reg, v))
            }
            _ => self.unused(half, reg, v),
        }
    }

    fn unused(&self, half: usize, reg: u8, v: u8) -> String {
        format!("register ${reg:02X} of {} = ${v:02X}: not one", ["A", "B"][half])
    }

    /// The chip as JSON, at `rate` samples a second.
    pub fn state_json(&self, rate: f64) -> String {
        let h2 = |v: u8| format!("\"{v:02X}\"");
        let hex = |v: u32| format!("\"{v:06X}\"");
        let clock = rate * 144.0;
        let regs = |half: usize| {
            arr((0..=255u8).map(|reg| {
                h2(match (half, reg) {
                    (0, 0x00..=0x0D) => self.ssg.regs[reg as usize],
                    (0, 0x10..=0x1B) => self.b.regs[reg as usize - 0x10],
                    (0, 0x1C) => self.mask,
                    (1, 0x00..=0x2F) => self.a.regs[reg as usize],
                    _ => self.fm.regs[half][reg as usize],
                })
            }))
        };
        let s = &self.ssg;
        let tones = arr((0..3).map(|ch| {
            let hz = clock / 64.0 / s.tone_period(ch).max(1) as f64;
            let v = s.regs[8 + ch];
            obj(&[
                ("period", s.tone_period(ch).to_string()),
                ("hz", num(hz)),
                ("note", str(&text::note_name(hz))),
                ("tone", (s.regs[7] >> ch & 1 == 0).to_string()),
                ("noise", (s.regs[7] >> ch & 8 == 0).to_string()),
                ("volume", (v & 15).to_string()),
                ("envelope", (v & 16 != 0).to_string()),
                ("level", s.level(ch).to_string()),
            ])
        }));
        let ssg = obj(&[
            ("tones", tones),
            ("noise", s.noise_period().to_string()),
            ("envelopeperiod", s.envelope_period().to_string()),
            ("envelopehz", num(clock / 1024.0 / s.envelope_period().max(1) as f64)),
            ("shape", (s.regs[13] & 15).to_string()),
            ("envelopelevel", s.envelope_level().to_string()),
        ]);
        let channels = arr(self.a.channels.iter().enumerate().map(|(ch, c)| {
            obj(&[
                ("playing", c.playing.to_string()),
                ("start", hex(self.a.start(ch))),
                ("stop", hex(self.a.stop(ch))),
                ("addr", hex(c.addr)),
                ("volume", (self.a.regs[8 + ch] & 31).to_string()),
                ("pan", str(pan_name(self.a.pan(ch)))),
                ("output", self.a.output(ch).to_string()),
                ("ended", (self.ends >> ch & 1 != 0).to_string()),
            ])
        }));
        let b = &self.b;
        let adpcm_b = obj(&[
            ("playing", b.playing.to_string()),
            ("repeat", b.repeats().to_string()),
            ("start", hex(b.start())),
            ("stop", hex(b.stop())),
            ("addr", hex(b.addr)),
            ("deltan", b.delta_n().to_string()),
            ("hz", num(rate * b.delta_n() as f64 / 65536.0)),
            ("volume", b.volume().to_string()),
            ("pan", str(pan_name(b.pan()))),
            ("output", b.output().to_string()),
            ("ended", (self.ends & END_B != 0).to_string()),
        ]);
        obj(&[
            ("regs", arr((0..2).map(regs))),
            ("addr", arr(self.addr.iter().map(|&v| h2(v)))),
            ("busy", (self.busy > 0).to_string()),
            ("irq", self.irq().to_string()),
            ("ends", h2(self.ends)),
            ("timers", text::timers_json(&self.fm)),
            ("lfo", text::lfo_json(&self.fm)),
            ("fm2mode", str(text::ch3_mode_name(&self.fm))),
            ("fm", text::channels_json(&self.fm, rate, &|ch| self.fm.channel_output(ch))),
            ("ssg", ssg),
            (
                "adpcma",
                obj(&[("master", (self.a.regs[1] & 63).to_string()), ("hz", num(rate / 3.0)), ("channels", channels)]),
            ),
            ("adpcmb", adpcm_b),
        ])
    }
}

/// ADPCM-A's channels in a mask: `1 3`.
fn six(mask: u8) -> String {
    let list: Vec<String> = (0..6).filter(|c| mask >> c & 1 != 0).map(|c| (c + 1).to_string()).collect();
    if list.is_empty() {
        "nothing".into()
    } else {
        list.join(" ")
    }
}

impl Component for Ym2610 {
    fn save(&self, w: &mut Writer) {
        self.fm.save(w);
        self.ssg.save(w);
        self.a.save(w);
        self.b.save(w);
        w.bytes(&self.addr);
        w.u8(self.mask);
        w.u8(self.ends);
        for v in [self.busy, self.wait, self.ssg_ticks, self.a_ticks] {
            w.u16(v);
        }
        w.u32(self.ssg_sum as u32);
        w.u32(self.dc as u32);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.fm.restore(r);
        self.ssg.restore(r);
        self.a.restore(r);
        self.b.restore(r);
        self.addr.copy_from_slice(r.bytes());
        self.mask = r.u8();
        self.ends = r.u8();
        for v in [&mut self.busy, &mut self.wait, &mut self.ssg_ticks, &mut self.a_ticks] {
            *v = r.u16();
        }
        self.ssg_sum = r.u32() as i32;
        self.dc = r.u32() as i32;
        self.ssg_now = self.ssg.output();
        self.events = Events::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: usize = TICKS_PER_SAMPLE as usize;

    fn set(y: &mut Ym2610, half: u8, reg: u8, v: u8) {
        y.write(half * 2, reg, &mut Trace::default(), 0);
        y.write(half * 2 + 1, v, &mut Trace::default(), 0);
    }

    fn run(y: &mut Ym2610, ticks: usize, rom: &[u8]) -> Vec<(i16, i16)> {
        (0..ticks).filter_map(|c| y.tick(rom, rom, &mut Trace::default(), c as u64)).collect()
    }

    /// FM `ch`'s operator 4 alone, at full volume, near 440 Hz.
    fn patch(y: &mut Ym2610, half: u8, ch: u8) {
        set(y, half, 0xB0 + ch, 7);
        for (op, tl) in [(0, 127), (4, 127), (8, 127), (12, 0)] {
            for (reg, v) in [(0x30, 1), (0x40, tl), (0x50, 31), (0x60, 0), (0x70, 0), (0x80, 15)] {
                set(y, half, reg + op + ch, v);
            }
        }
        set(y, half, 0xA4 + ch, 0x24);
        set(y, half, 0xA0 + ch, 0x0E);
    }

    #[test]
    fn a_sample_every_216_ticks_from_the_start() {
        let mut y = Ym2610::default();
        let mut at = |n: usize, from: u64| -> Vec<u64> {
            (from..from + n as u64).filter(|&c| y.tick(&[], &[], &mut Trace::default(), c).is_some()).collect()
        };
        assert_eq!(at(3 * SAMPLE, 0), [215, 431, 647]);
        at(100, 648);
        y.reset();
        let next = (748..1000).find(|&c| y.tick(&[], &[], &mut Trace::default(), c).is_some());
        assert_eq!(next, Some(863), "a reset leaves the division as it is");
    }

    #[test]
    fn registers_reach_their_parts() {
        let mut y = Ym2610::default();
        set(&mut y, 0, 0x08, 0x0C);
        assert_eq!((y.ssg.regs[8], y.read(1)), (0x0C, 0x0C), "the SSG's read back");
        set(&mut y, 0, 0x12, 0x34);
        set(&mut y, 0, 0x13, 0x12);
        assert_eq!((y.b.start(), y.read(1)), (0x12_3400, 0));
        set(&mut y, 1, 0x12, 0x34);
        set(&mut y, 1, 0x1A, 0x12);
        assert_eq!(y.a.start(2), 0x12_3400);
        // $30 up: the core's half and register
        set(&mut y, 0, 0x4D, 0x11);
        set(&mut y, 1, 0x4E, 0x22);
        assert_eq!((y.fm.regs[0][0x4D], y.fm.regs[1][0x4E]), (0x11, 0x22));
        // $0E and $20 of the wrong half aren't anything
        set(&mut y, 0, 0x0E, 0xFF);
        assert_eq!(y.read(1), 0);
        assert_eq!(y.events.reg, Some(0x00E));
    }

    #[test]
    fn four_fm_channels_have_keys() {
        for code in 0..8u8 {
            let mut y = Ym2610::default();
            for half in 0..2 {
                for ch in 0..3 {
                    patch(&mut y, half, ch);
                }
            }
            set(&mut y, 0, 0x28, 0xF0 | code);
            let loudest = run(&mut y, 200 * SAMPLE, &[]).iter().map(|s| s.0.abs()).max().unwrap();
            if matches!(code, 1 | 2 | 5 | 6) {
                assert!((4000..4096).contains(&loudest), "key {code}: {loudest}");
            } else {
                assert_eq!(loudest, 0, "key {code}");
            }
        }
    }

    #[test]
    fn a_timer_counts_samples_and_interrupts() {
        let mut y = Ym2610::default();
        set(&mut y, 0, 0x24, ((1024 - 8) >> 2) as u8);
        set(&mut y, 0, 0x25, 0);
        set(&mut y, 0, 0x27, 0x05);
        let mut ends = vec![];
        for c in 0..30 * SAMPLE {
            y.tick(&[], &[], &mut Trace::default(), 0);
            if y.events.timers & 1 != 0 {
                ends.push(c / SAMPLE);
                assert!(y.irq());
                assert_eq!(y.read(0) & 3, 1);
                set(&mut y, 0, 0x27, 0x15);
                assert!(!y.irq());
            }
        }
        assert_eq!(ends.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), [8, 8]);
    }

    #[test]
    fn busy_after_a_datum() {
        let busy = |half: u8, reg: u8| {
            let mut y = Ym2610::default();
            set(&mut y, half, reg, 0);
            (0..2000)
                .take_while(|_| {
                    let up = y.read(0) & 0x80 != 0;
                    y.tick(&[], &[], &mut Trace::default(), 0);
                    up
                })
                .count()
        };
        for (half, reg) in [(0, 0x40), (1, 0x08), (0, 0xA1), (0, 0x07), (0, 0x1B)] {
            assert_eq!(busy(half, reg), 288, "{half} {reg:02X}");
        }
        // a write that comes too soon is taken, and marked
        let (mut y, mut t) = (Ym2610::default(), Trace::on());
        y.write(2, 1, &mut t, 0);
        y.write(3, 0x3F, &mut t, 1);
        assert!(t.points.iter().any(|e| e.kind == "soon"));
        assert_eq!(y.a.regs[1], 0x3F);
    }

    #[test]
    fn end_flags_and_their_mask() {
        let rom = vec![0x08; 0x400];
        let mut y = Ym2610::default();
        set(&mut y, 0, 0x1C, 0x02);
        // channels 1 and 2 play 256 bytes: 512 nibbles, each 432 clocks
        set(&mut y, 1, 0, 0x03);
        run(&mut y, 511 * 648, &rom);
        assert_eq!(y.read(2), 0);
        run(&mut y, 3 * 648, &rom);
        assert_eq!(y.read(2), 1, "channel 2's is masked");
        set(&mut y, 0, 0x1C, 0x01);
        assert_eq!(y.read(2), 0, "cleared");
        // ADPCM-B once through 256 bytes at the full rate
        set(&mut y, 0, 0x1C, 0);
        for (r, v) in [(0x19, 0xFF), (0x1A, 0xFF), (0x10, 0x80)] {
            set(&mut y, 0, r, v);
        }
        run(&mut y, 520 * SAMPLE, &rom);
        assert_eq!(y.read(2), END_B);
    }

    #[test]
    fn a_save_in_the_middle_of_a_sample_goes_on_the_same() {
        let rom: Vec<u8> = (0..0x400).map(|k| (k * 37 >> 2) as u8).collect();
        let mut y = Ym2610::default();
        patch(&mut y, 1, 2);
        for (half, reg, v) in [
            (0, 0x28, 0xF6),
            (0, 0x00, 0x40),
            (0, 0x07, 0x36),
            (0, 0x08, 0x1F),
            (0, 0x0B, 0x03),
            (0, 0x1A, 0x50),
            (0, 0x1B, 0xFF),
            (0, 0x11, 0xC0),
            (0, 0x10, 0x90),
            (1, 0x01, 0x3F),
            (1, 0x08, 0xDF),
            (1, 0x00, 0x01),
        ] {
            set(&mut y, half, reg, v);
        }
        run(&mut y, 40 * SAMPLE + 77, &rom);
        let mut w = Writer::new();
        y.save(&mut w);
        let saved = w.buf;
        let first = run(&mut y, 60 * SAMPLE, &rom);
        let mut again = Ym2610::default();
        again.restore(&mut Reader::new(&saved));
        assert_eq!(run(&mut again, 60 * SAMPLE, &rom), first);
        assert!(first.iter().any(|s| s.0 != 0));
    }
}
