//! The 6581 SID (the MOS 6581 datasheet; the C64 Programmer's Reference Guide, appendix O; Bob
//! Yannes' interview on its design): three voices, each an oscillator with four waveforms and an
//! envelope (`voice`, `envelope`), a multimode filter (`filter`) and a volume. It decodes 5
//! address lines: $D400-$D41F, mirrored every 32 bytes up to $D7FF.
//!
//! | Register        | What                                                                 |
//! |-----------------|----------------------------------------------------------------------|
//! | $D400-$D406     | voice 1: FREQ (lo, hi), PW (lo, hi: 12 bits), control, AD, SR        |
//! | $D407-$D40D     | voice 2, the same                                                    |
//! | $D40E-$D414     | voice 3, the same                                                    |
//! | $D415-$D418     | the filter's FC (lo 3 bits, hi 8), resonance and routing, mode and volume |
//! | $D419/$D41A     | POTX/POTY: $FF (no paddles: the pots' inputs never charge)           |
//! | $D41B           | OSC3: voice 3's waveform's top 8 bits                                |
//! | $D41C           | ENV3: voice 3's envelope level                                       |
//!
//! **Reads** of the write-only registers ($D400-$D418) and of $D41D-$D41F give the last byte
//! written to the SID, which fades (ESTIMATE: it reads 0 `timing::SID_BUS_FADE` cycles after the
//! write; on the chip the bits drain away in their own time).
//!
//! **A cycle** (`clock`, from `Bus::after_cpu`, after the CPU's access): the three accumulators
//! count, then hard sync resets the voices whose source's MSB rose, unless that source is being
//! synced itself in the same cycle (ESTIMATE: as descriptions of the chip have it, the reset
//! source's MSB rise is suppressed); the envelopes step; the voices'
//! outputs, (waveform - $800) × level, go to the filter if routed and the rest straight to the mix.
//!
//! **The mix** is (unfiltered + filtered + the mixer's DC offset) × volume / 15. The 6581's mixer
//! has a DC level that the volume scales too, so a $D418 write is a step in the output, which is how
//! the 4-bit "digis" play (ESTIMATE: `MIXER_DC`, hand-picked; chips differ). The unfiltered path
//! and the DC are summed as exact integers; only the filter's output is f64.
//!
//! **The sample** (`timing::SAMPLE_CYCLES`): the mix's mean over 22 cycles, scaled (`OUTPUT_SCALE`)
//! and through the output's DC-blocking high-pass (`timing::SID_DC_BLOCK_R`), so the DC offset
//! fades as through the C64's coupling capacitor. Left = right.

pub mod envelope;
pub mod filter;
pub mod voice;

use self::envelope::Phase;
use self::filter::Filter;
use self::voice::{Voice, NOISE};
use super::timing::{SAMPLE_CYCLES, SID_BUS_FADE, SID_DC_BLOCK_R};
use crate::{Component, Reader, Writer};

/// ESTIMATE: the 6581 mixer's DC level, in voice output units (a voice swings ±$800 × 255). No
/// document gives it; it is chosen by hand, half a voice's peak swing, so that a full-volume step
/// (the $D418 digi trick) is about as loud as a voice played at half its level, which is how such
/// digis are described as sounding on a 6581.
pub const MIXER_DC: i32 = 0x400 * 255;
/// The mix to sample units: 1/64, so a voice at full level is ±8,160 and three of them about
/// ±24,500.
pub const OUTPUT_SCALE: f64 = 1.0 / 64.0;

/// The registers' names, $D400-$D41C (as the assembler predefines them).
pub const REG_NAMES: [&str; 29] = [
    "FRELO1", "FREHI1", "PWLO1", "PWHI1", "VCREG1", "ATDCY1", "SUREL1", "FRELO2", "FREHI2", "PWLO2", "PWHI2", "VCREG2",
    "ATDCY2", "SUREL2", "FRELO3", "FREHI3", "PWLO3", "PWHI3", "VCREG3", "ATDCY3", "SUREL3", "CUTLO", "CUTHI", "RESON",
    "SIGVOL", "POTX", "POTY", "RANDOM", "ENV3",
];

/// What the debugger shows of a voice.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceState {
    pub freq: u16,
    /// FREQ in Hz on the PAL clock.
    pub hz: f64,
    pub pw: u16,
    pub control: u8,
    pub gate: bool,
    /// "pulse", "triangle+sawtooth", "none" (`Voice::waveform_name`).
    pub waveform: String,
    pub sync: bool,
    pub ring: bool,
    pub test: bool,
    /// The envelope: its level (0-255), phase ("attack", "decay", "sustain", "release") and the
    /// four nibbles.
    pub level: u8,
    pub phase: &'static str,
    pub adsr: [u8; 4],
}

/// What the debugger shows of the filter and the volume.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterState {
    pub fc: u16,
    pub hz: f64,
    pub resonance: u8,
    /// Bits 0-2 voices 1-3, bit 3 the external input.
    pub routing: u8,
    /// "LP", "LP+HP", "none".
    pub mode: String,
    pub voice3_off: bool,
    pub volume: u8,
}

/// The SID.
#[derive(Clone, Debug)]
pub struct Sid {
    /// $D400-$D418 as written (the rest 0).
    pub regs: [u8; 0x20],
    pub voices: [Voice; 3],
    pub filter: Filter,
    /// $D418's volume (0-15), from its writes.
    pub volume: u8,
    /// The last byte written, as the write-only registers read it, and the cycles until it fades.
    pub bus_value: u8,
    pub bus_ttl: u32,
    /// The mix × volume summed over the sample being made: the unfiltered path and the DC exactly,
    /// as integers, the filter's output apart; and the cycles counted in it.
    pub direct_sum: i64,
    pub filter_sum: f64,
    pub counted: u32,
    /// The DC-blocking high-pass's last input and output.
    pub dc_x: f64,
    pub dc_y: f64,
    /// The sample the last cycle made, if it made one: handed to the timeline, not saved.
    pub sample: Option<(i16, i16)>,
    /// The last sample's value (the level the output is at).
    pub last: i16,
}

impl Default for Sid {
    fn default() -> Sid {
        Sid::new()
    }
}

impl Sid {
    /// At power-on: every register 0, the voices silent.
    pub fn new() -> Sid {
        Sid {
            regs: [0; 0x20],
            voices: Default::default(),
            filter: Filter::default(),
            volume: 0,
            bus_value: 0,
            bus_ttl: 0,
            direct_sum: 0,
            filter_sum: 0.0,
            counted: 0,
            dc_x: 0.0,
            dc_y: 0.0,
            sample: None,
            last: 0,
        }
    }

    /// Voice `n`'s ring modulation and sync source: the previous voice (voice 1's is voice 3's).
    fn source(n: usize) -> usize {
        (n + 2) % 3
    }

    /// Voice `n`'s 12-bit waveform now.
    pub fn waveform(&self, n: usize) -> u16 {
        self.voices[n].waveform(self.voices[Self::source(n)].acc & 0x80_0000 != 0)
    }

    /// Register `reg` (mirrored every 32) without side effects.
    pub fn peek(&self, reg: u8) -> u8 {
        match reg & 0x1F {
            0x19 | 0x1A => 0xFF,
            0x1B => (self.waveform(2) >> 4) as u8,
            0x1C => self.voices[2].env.level,
            _ => self.bus_value,
        }
    }

    /// A read of register `reg`.
    pub fn read(&mut self, reg: u8) -> u8 {
        self.peek(reg)
    }

    /// A write of register `reg`: the byte is on the SID's bus; the write-only registers keep it.
    pub fn write(&mut self, reg: u8, v: u8) {
        let r = (reg & 0x1F) as usize;
        self.bus_value = v;
        self.bus_ttl = SID_BUS_FADE;
        if r > 0x18 {
            return;
        }
        self.regs[r] = v;
        if r < 0x15 {
            let voice = &mut self.voices[r / 7];
            match r % 7 {
                0 => voice.freq = (voice.freq & 0xFF00) | v as u16,
                1 => voice.freq = (voice.freq & 0x00FF) | (v as u16) << 8,
                2 => voice.pw = (voice.pw & 0xF00) | v as u16,
                3 => voice.pw = (voice.pw & 0x0FF) | ((v & 15) as u16) << 8,
                4 => voice.set_control(v),
                5 => voice.env.set_ad(v),
                _ => voice.env.set_sr(v),
            }
        } else {
            match r {
                0x15 => self.filter.set_fc_lo(v),
                0x16 => self.filter.set_fc_hi(v),
                0x17 => self.filter.set_res_filt(v),
                _ => {
                    self.filter.mode_vol = v;
                    self.volume = self.filter.volume();
                }
            }
        }
    }

    /// The register values the voices and the filter keep, from `regs` (after a restore).
    fn load_regs(&mut self) {
        let r = self.regs;
        for (n, voice) in self.voices.iter_mut().enumerate() {
            let b = n * 7;
            voice.freq = u16::from_le_bytes([r[b], r[b + 1]]);
            voice.pw = u16::from_le_bytes([r[b + 2], r[b + 3] & 15]);
            voice.control = r[b + 4];
            voice.env.set_ad(r[b + 5]);
            voice.env.set_sr(r[b + 6]);
        }
        self.filter.fc = (r[0x15] & 7) as u16 | (r[0x16] as u16) << 3;
        self.filter.res_filt = r[0x17];
        self.filter.mode_vol = r[0x18];
        self.filter.update();
        self.volume = self.filter.volume();
    }

    /// One CPU cycle.
    pub fn clock(&mut self) {
        for v in &mut self.voices {
            v.clock();
        }
        // hard sync, from the MSBs as they rose this cycle: a voice whose source is itself being
        // synced this cycle isn't (ESTIMATE)
        let rose = self.voices.each_ref().map(|v| v.msb_rose);
        let synced: [bool; 3] =
            std::array::from_fn(|n| self.voices[n].control & voice::SYNC != 0 && rose[Self::source(n)]);
        for n in 0..3 {
            if synced[n] && !synced[Self::source(n)] {
                self.voices[n].acc = 0;
            }
        }
        let route = self.filter.routing();
        let (mut direct, mut filtered) = (0i32, 0i32);
        for n in 0..3 {
            self.voices[n].env.clock();
            let v = &self.voices[n];
            let combined = v.control & NOISE != 0 && v.control & 0x70 != 0;
            if v.env.level == 0 && !combined {
                continue; // its output is 0
            }
            let wave = self.waveform(n);
            let v = &mut self.voices[n];
            if combined {
                v.combine_noise(wave);
            }
            let out = v.output(wave);
            if route & (1 << n) != 0 {
                filtered += out;
            } else if n != 2 || !self.filter.voice3_off() {
                direct += out;
            }
        }
        // with nothing routed and the integrators at rest, the filter gives 0 and stays at rest
        let idle = route & 7 == 0 && self.filter.bp == 0.0 && self.filter.lp == 0.0;
        if !idle {
            self.filter_sum += self.filter.clock(filtered as f64) * self.volume as f64;
        }
        self.direct_sum += (direct + MIXER_DC) as i64 * self.volume as i64;
        self.counted += 1;
        if self.counted as u64 == SAMPLE_CYCLES {
            let sum = self.direct_sum as f64 + self.filter_sum;
            let x = sum / 15.0 / SAMPLE_CYCLES as f64 * OUTPUT_SCALE;
            self.dc_y = x - self.dc_x + SID_DC_BLOCK_R * self.dc_y;
            self.dc_x = x;
            let s = self.dc_y.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            self.sample = Some((s, s));
            self.last = s;
            (self.direct_sum, self.filter_sum, self.counted) = (0, 0.0, 0);
        }
        if self.bus_ttl > 0 {
            self.bus_ttl -= 1;
            if self.bus_ttl == 0 {
                self.bus_value = 0;
            }
        }
    }

    /// Voice `n` (0-2) as the debugger shows it.
    pub fn voice_state(&self, n: usize) -> VoiceState {
        let v = &self.voices[n];
        let e = &v.env;
        VoiceState {
            freq: v.freq,
            hz: v.freq as f64 * super::timing::CPU_HZ as f64 / 16_777_216.0,
            pw: v.pw,
            control: v.control,
            gate: v.control & voice::GATE != 0,
            waveform: v.waveform_name(),
            sync: v.control & voice::SYNC != 0,
            ring: v.control & voice::RING != 0,
            test: v.control & voice::TEST != 0,
            level: e.level,
            phase: e.phase_name(),
            adsr: [e.attack, e.decay, e.sustain, e.release],
        }
    }

    /// The filter and the volume as the debugger shows them.
    pub fn filter_state(&self) -> FilterState {
        let f = &self.filter;
        FilterState {
            fc: f.fc,
            hz: filter::cutoff_hz(f.fc),
            resonance: f.resonance(),
            routing: f.routing(),
            mode: f.mode_name(),
            voice3_off: f.voice3_off(),
            volume: f.volume(),
        }
    }
}

impl Component for Sid {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        for v in &self.voices {
            w.u32(v.acc);
            w.u32(v.lfsr);
            w.bool(v.msb_rose);
            let e = &v.env;
            w.u8(e.level);
            w.u8(match e.phase {
                Phase::Attack => 0,
                Phase::DecaySustain => 1,
                Phase::Release => 2,
            });
            w.u16(e.rate_counter);
            w.u8(e.exp_counter);
            w.u8(e.exp_period);
            w.bool(e.hold_zero);
        }
        w.u64(self.filter.bp.to_bits());
        w.u64(self.filter.lp.to_bits());
        w.u8(self.bus_value);
        w.u32(self.bus_ttl);
        w.u64(self.direct_sum as u64);
        w.u64(self.filter_sum.to_bits());
        w.u32(self.counted);
        w.u64(self.dc_x.to_bits());
        w.u64(self.dc_y.to_bits());
        w.u16(self.last as u16);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        self.load_regs();
        for v in &mut self.voices {
            v.acc = r.u32();
            v.lfsr = r.u32();
            v.msb_rose = r.bool();
            let e = &mut v.env;
            e.level = r.u8();
            e.phase = match r.u8() {
                0 => Phase::Attack,
                1 => Phase::DecaySustain,
                _ => Phase::Release,
            };
            e.rate_counter = r.u16();
            e.exp_counter = r.u8();
            e.exp_period = r.u8();
            e.hold_zero = r.bool();
        }
        self.filter.bp = f64::from_bits(r.u64());
        self.filter.lp = f64::from_bits(r.u64());
        self.bus_value = r.u8();
        self.bus_ttl = r.u32();
        self.direct_sum = r.u64() as i64;
        self.filter_sum = f64::from_bits(r.u64());
        self.counted = r.u32();
        self.dc_x = f64::from_bits(r.u64());
        self.dc_y = f64::from_bits(r.u64());
        self.last = r.u16() as i16;
        self.sample = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voice 3 sawtooth: OSC3 reads the accumulator's top 8 bits; ENV3 its envelope.
    #[test]
    fn osc3_and_env3_read_voice_3() {
        let mut s = Sid::new();
        s.write(0x0E, 0x00);
        s.write(0x0F, 0x10); // FREQ $1000: the top byte steps every 16 cycles
        s.write(0x13, 0x00); // attack 0
        s.write(0x14, 0xF0); // sustain 15
        s.write(0x12, 0x21); // sawtooth, gate
        for c in 1..=4096u32 {
            s.clock();
            assert_eq!(s.peek(0x1B), ((c * 0x1000) >> 16) as u8, "cycle {c}");
            assert_eq!(s.read(0x1C), (c / 9).min(255) as u8, "attack 0: a step every 9 cycles");
        }
        s.write(0x12, 0x80); // noise, gate off: OSC3 is the noise
        assert_eq!(s.peek(0x1B), (s.voices[2].noise() >> 4) as u8);
        assert_eq!(s.voice_state(2).phase, "release");
        // voice 3 off the mix doesn't stop OSC3 and ENV3
        s.write(0x18, 0x80);
        assert_eq!(s.peek(0x1C), s.voices[2].env.level);
        assert_eq!((s.peek(0x19), s.peek(0x3A)), (0xFF, 0xFF), "POTX, POTY (mirrored)");
    }

    #[test]
    fn write_only_registers_read_the_last_write_until_it_fades() {
        let mut s = Sid::new();
        s.write(0x04, 0x41);
        s.write(0x18, 0x5A);
        assert_eq!((s.peek(0x00), s.peek(0x04), s.peek(0x1D)), (0x5A, 0x5A, 0x5A));
        for _ in 0..SID_BUS_FADE - 1 {
            s.clock();
        }
        assert_eq!(s.peek(0x10), 0x5A);
        s.clock();
        assert_eq!(s.peek(0x10), 0);
    }

    /// Volume steps alone (no voice) move the output: the mixer's DC offset, the digi trick.
    #[test]
    fn volume_writes_make_digis() {
        let mut s = Sid::new();
        let mut levels = vec![];
        for vol in [0u8, 15, 0, 15] {
            s.write(0x18, vol);
            for _ in 0..SAMPLE_CYCLES * 4 {
                s.clock();
            }
            levels.push(s.last);
        }
        assert_eq!(levels[0], 0, "silent at power-on");
        // each step is volume × the DC: 4,080 (through the high-pass, which lets steps by)
        let steps: Vec<i32> = levels.windows(2).map(|w| w[1] as i32 - w[0] as i32).collect();
        assert!(steps[0] > 3500 && steps[1] < -3500 && steps[2] > 3500, "{levels:?}");
    }

    #[test]
    fn hard_sync_and_the_sample_rate() {
        let mut s = Sid::new();
        s.write(0x01, 0x10); // voice 1: FREQ $1000, its MSB rises every 4096 cycles
        s.write(0x08, 0x01); // voice 2: FREQ $0100, far slower
        s.write(0x0B, 0x02); // synced to voice 1
        let mut n = 0;
        for _ in 0..6143 {
            s.clock();
            n += s.sample.take().is_some() as u32;
        }
        assert_eq!(s.voices[1].acc, 4095 * 0x100, "reset when voice 1's MSB rose, 4,096 cycles ago");
        s.clock();
        assert_eq!(s.voices[1].acc, 0, "and again");
        assert_eq!(n, 6143 / SAMPLE_CYCLES as u32);
    }

    /// Voice 1 synced to voice 3 and voice 2 to voice 1: when voices 1 and 3 cross their MSBs in
    /// the same cycle, voice 1 is reset, and voice 2 is not (its source was being synced).
    #[test]
    fn a_voice_synced_by_a_voice_being_synced_is_not() {
        let mut s = Sid::new();
        s.write(0x01, 0x10); // voice 1: FREQ $1000
        s.write(0x08, 0x01); // voice 2: FREQ $0100
        s.write(0x0F, 0x10); // voice 3: FREQ $1000, in step with voice 1
        s.write(0x04, 0x02); // voice 1 synced to voice 3
        s.write(0x0B, 0x02); // voice 2 synced to voice 1
        for _ in 0..2048 {
            s.clock();
        }
        assert!(s.voices[0].msb_rose && s.voices[2].msb_rose, "both rose in cycle 2048");
        assert_eq!(s.voices[0].acc, 0, "voice 1 reset by voice 3");
        assert_eq!(s.voices[1].acc, 2048 * 0x100, "voice 2 not reset: voice 1 was being synced");
        // without voice 1's sync, voice 2 is reset by its rise
        let mut s = Sid::new();
        s.write(0x01, 0x10);
        s.write(0x08, 0x01);
        s.write(0x0B, 0x02);
        for _ in 0..2048 {
            s.clock();
        }
        assert_eq!(s.voices[1].acc, 0);
    }

    #[test]
    fn save_and_restore() {
        let mut a = Sid::new();
        for (r, v) in [(0x00, 0x34), (0x01, 0x12), (0x03, 0x08), (0x05, 0x22), (0x06, 0xA9), (0x04, 0x41)] {
            a.write(r, v);
        }
        for (r, v) in [(0x0F, 0x09), (0x12, 0x81), (0x16, 0x40), (0x17, 0xF1), (0x18, 0x1F)] {
            a.write(r, v);
        }
        for _ in 0..12_345 {
            a.clock();
        }
        a.sample = None; // taken, as the timeline takes each one
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Sid::new();
        let mut rd = Reader::new(&w.buf);
        b.restore(&mut rd);
        assert!(rd.done());
        let (mut sa, mut sb) = (vec![], vec![]);
        for _ in 0..50_000 {
            a.clock();
            b.clock();
            sa.extend(a.sample.take());
            sb.extend(b.sample.take());
        }
        assert_eq!(sa, sb);
        assert!(sa.iter().any(|&(l, _)| l != 0));
        let (mut wa, mut wb) = (Writer::new(), Writer::new());
        a.save(&mut wa);
        b.save(&mut wb);
        assert_eq!(wa.buf, wb.buf);
    }
}
