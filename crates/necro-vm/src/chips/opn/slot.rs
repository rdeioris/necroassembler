//! One operator slot of the YM2612's pipeline: its state, which the pipeline steps one slot at a
//! time, its phase generator, its envelope generator and its output.
//!
//! # Phase
//!
//! The phase is a 20-bit accumulator; its top 10 bits address the sine. Each sample it advances by
//! the increment, built as Yamaha's OPN manual describes it from the F-number (11 bits), the block
//! (3 bits), the detune and the multiple:
//!
//! 1. `(F << block) >> 1`: 17 bits.
//! 2. The detune from [`DETUNE`] by DT bits 1-0 and the key code of block and F-number
//!    ([`key_code`]), added if DT bit 2 is clear and subtracted if it is set. The sum wraps at 17
//!    bits: a negative detune on a low note (where the detune is larger than step 1's value)
//!    wraps it to a very high pitch. The wrap and its width are documented by the public hardware
//!    tests (Nemesis's detune overflow finding on SpritesMind).
//! 3. × MUL ($30 bits 3-0), where MUL 0 is ½: 20 bits, wrapping.
//!
//! PM moves the F-number (by [`Lfo::pm`](super::lfo::Lfo::pm)) before step 1; the key code comes
//! from the F-number as written.
//!
//! A PM'd F-number wraps at 11 bits before step 1 (2047 moved up by 95 plays as 94): MAME 0.276
//! and BlastEm 1.0 both do (tests/vm/genesis/sound_levels.s, `timing.rs`), so PM never reaches the
//! 17-bit wrap. ESTIMATE: that the detune's key code ignores PM (the recordings at FMS 7 played
//! with DT 0).
//!
//! # Envelope
//!
//! The envelope is a 10-bit attenuation (0 loudest, $3FF silent, 0.09375 dB a unit), written from
//! the OPN/OPN2 manuals and Nemesis's hardware tests on SpritesMind ("New Documentation: An
//! authoritative reference on the YM2612": his corrected envelope and SSG-EG description and
//! pseudo-code of 22 Feb 2009, which replaced his earlier findings), with GManiac's measurement of
//! the EG timer there (29 May 2011):
//!
//! - The phases: attack, decay, sustain and release. Each has a 5-bit rate register: AR ($50 bits
//!   4-0), D1R ($60 bits 4-0), D2R ($70 bits 4-0) and RR ($80 bits 3-0, as `2·RR + 1`). The
//!   effective rate is 0 for a register of 0, else `2·R + rks` clamped to 63, where the key scale
//!   `rks = key code >> (3 − KS)` (KS is $50 bits 7-6, the OPN manual's table): [`Envelope::rate`].
//! - A global counter counts once every third sample (Nemesis: "once every 3 fm update cycles"),
//!   the EG clock. It is 12 bits and has 4095 values, not 4096 (GManiac's measurement), so it
//!   skips one value; at each EG clock a slot's rate updates it when the counter's low
//!   [`eg_shift`] bits are 0, by [`eg_increment`]. With 12 bits the slowest rates (shifts 11 and
//!   10) reach only the first 2 or 4 steps of their patterns.
//! - Attack: `att += (~att × inc) >> 4`, an exponential approach to 0; at 0 the decay starts. Decay
//!   adds the increment until the attenuation reaches the sustain level (SL, $80 bits 7-4, × 32;
//!   SL 15 is 31 × 32), then sustain adds D2R's increment; both stop at $3FF. Release adds RR's.
//! - Key on (an edge of the slot's key, [`Slot::clock_key`]; key changes are processed every
//!   cycle, per Nemesis) resets the phase to 0, clears SSG-EG's inversion and starts the attack
//!   from the attenuation as it is (so a key on during release attacks from there). Entering the
//!   attack at a rate of 62 or more puts the attenuation at 0 at once; an attack whose rate becomes
//!   62 or more during it stalls, the attenuation frozen, until the rate drops below 62 or the key
//!   goes off (Nemesis). Key off starts the release.
//!
//! SSG-EG ($90: bit 3 enables it; bit 2 attack, bit 1 alternate, bit 0 hold), per Nemesis's
//! corrected description: the decay, sustain and release add 4 × the increment, and only while the
//! attenuation is below $200, so each cycle runs from 0 to $200 (48 dB). Each sample, before the
//! EG update, the attenuation at $200 or more ends a cycle ([`Slot::ssg_cycle`]): alternate
//! toggles the inversion (with hold, only while it still has its key-on value); without alternate
//! or hold the phase is held at 0; outside the attack, without hold and keyed on the attack
//! restarts (to 0 at once at a rate of 62 or more), otherwise in release, or when the output is
//! not inverted, the attenuation goes to $3FF. The output ([`Slot::eg_output`]) is inverted,
//! `($200 − att) & $3FF`, while keyed on and the inversion flag differs from the attack bit. Key
//! off turns an inverted output into the attenuation itself, so the release starts from the level
//! heard. The resulting shapes, modes 8-15: `\\\\`, `\___`, `\/\/`, `\‾‾‾`, `////`, `/‾‾‾`,
//! `/\/\`, `/___`.
//!
//! ESTIMATE (not settled by the documentation, nor by the references' recordings, which can't place
//! an event to a sample: `timing.rs`): which of the counter's 4096 values it skips (0 here: it runs
//! 1 to 4095 and back to 1) and its value at power-on (1, the first sample an EG clock); the phase
//! changes (attack to decay, decay to sustain) being checked at an EG clock before its update; and
//! the sustain level of SL 15, $3E0 (31 × 32, the OPN manual's 93 dB, as the brief has it), where
//! Nemesis gives $3FF (93 or 96 dB down: below what the references' 16-bit recordings resolve).

//!
//! # Output
//!
//! An operator's output ([`output`]) is a 14-bit signed value from its phase, the modulation into
//! it and its total attenuation, with no multiplier: the sine is stored as a logarithm so the
//! attenuation is an addition (the OPN manuals; on SpritesMind, Mamizou's and TmEE's die readings,
//! "New Documentation: An authoritative reference on the YM2612", p=18725, Feb 2013: "14 bits
//! coming out of the Sine+EG adder"):
//!
//! 1. The phase's top 10 bits plus the modulation (in the same units), wrapping at 10 bits.
//! 2. The quarter-wave symmetry: bits 7-0 index [`log_sin`](super::tables::Tables::log_sin),
//!    mirrored (inverted) when bit 8 is set; bit 9 is the sign.
//! 3. The log-sine value plus the attenuation << 2 (10 bits of 0.09375 dB to 12 bits of 1/256 of
//!    a halving): a 13-bit level.
//! 4. The level's low 8 bits, inverted, index [`exp`](super::tables::Tables::exp) (the table holds
//!    `2^(i/256)`, so `2^(−f/256)` is its entry `255 − f`, halved); `exp << 2` is shifted right by
//!    the level's top bits: a 13-bit magnitude, at most `$7FA << 2` = 8168.
//! 5. Negated when the sign is set.
//!
//! The modulation into an operator is the sum of its modulators' outputs shifted right by one
//! (GManiac's tests, p=18814, Feb 2013: the 14-bit outputs are summed and "their sum shifts RIGHT
//! for ONE bit", "No exceptions"), so a full-scale modulator moves the phase by 4 turns. Operator
//! 1's feedback is the sum of its last two outputs ("there are really two feedback registers", the
//! same post) shifted right by `10 − FB`, none at FB 0 ([`feedback`]): FB 7 moves the phase by up
//! to 2 turns, 4π, and each step down halves it, to FB 1's π/16, the depths of the OPN manual's
//! feedback table. (Summing the two and shifting by `10 − FB` is the average shifted by `9 − FB`.)
//! Which operator modulates which is the algorithm's ([`MODULATORS`], [`CARRIERS`], the OPN
//! manual's eight diagrams); the delays are the pipeline's (`Opn::slot_order`).
//!
//! A channel's output is the sum of its carriers clamped to 14 bits signed ([`clamp_channel`]),
//! after Eke's report that clipping "each channel output to 14-bits fixes a bug in Sonic 3"
//! (SpritesMind, "New Documentation: An authoritative reference on the YM2612", p=9005, 2009), an
//! emulator's observation rather than a hardware test. The YM2610 has its DAC outside, after all the
//! channels are summed: its channels have no limit of their own (`Config::channel_limit`), as MAME 0.276
//! plays FM 2 with four carriers (tests/vm/neogeo/fm.s).
//!
//! ESTIMATE (under one 9-bit DAC level, which the references' recordings don't resolve:
//! `timing.rs`): the negative half as the two's complement of the magnitude (rather than its one's
//! complement, which would make a silent negative half −1); the arithmetic (flooring) shifts of a
//! negative modulation and feedback; the channel's 14-bit clamp (saturating; a four-carrier
//! full-scale chord would show it, not recorded).

use crate::{Reader, Writer};

use super::tables::{eg_increment, eg_shift, key_code, tables, DETUNE};

/// Bits of the phase accumulator.
pub const PHASE_BITS: u32 = 20;
const PHASE_MASK: u32 = (1 << PHASE_BITS) - 1;

/// The most attenuation: silence.
pub const MAX_ATT: u16 = 0x3FF;
/// The attenuation that ends an SSG-EG cycle.
pub const SSG_END: u16 = 0x200;

/// The envelope's phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EgPhase {
    Attack,
    Decay,
    Sustain,
    Release,
}

impl EgPhase {
    fn to_u8(self) -> u8 {
        self as u8
    }

    fn from_u8(v: u8) -> EgPhase {
        [EgPhase::Attack, EgPhase::Decay, EgPhase::Sustain, EgPhase::Release][v as usize & 3]
    }
}

/// An operator's envelope registers, and the key code its key scaling uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    /// The rates' registers: AR, D1R, D2R (5 bits) and RR (4 bits).
    pub ar: u8,
    pub dr: u8,
    pub sr: u8,
    pub rr: u8,
    /// The sustain level, 4 bits.
    pub sl: u8,
    /// The key scale, $50 bits 7-6.
    pub ks: u8,
    /// The operator's key code (block and note, 0-31).
    pub kc: u8,
    /// $90 bits 3-0.
    pub ssg: u8,
}

impl Envelope {
    /// From the operator's $50, $60, $70, $80 and $90 values and its key code.
    pub fn from_regs(r50: u8, r60: u8, r70: u8, r80: u8, r90: u8, kc: u8) -> Envelope {
        Envelope {
            ar: r50 & 0x1F,
            dr: r60 & 0x1F,
            sr: r70 & 0x1F,
            rr: r80 & 15,
            sl: r80 >> 4,
            ks: r50 >> 6,
            kc: kc & 31,
            ssg: r90 & 15,
        }
    }

    /// The effective rate (0-63) of a 5-bit rate register: 0 stays 0, else `2·R` plus the key
    /// scale, clamped to 63.
    pub fn rate(&self, r: u8) -> u8 {
        if r == 0 {
            0
        } else {
            (2 * r + (self.kc >> (3 - self.ks))).min(63)
        }
    }

    /// The effective rate of a phase.
    pub fn phase_rate(&self, phase: EgPhase) -> u8 {
        self.rate(match phase {
            EgPhase::Attack => self.ar,
            EgPhase::Decay => self.dr,
            EgPhase::Sustain => self.sr,
            EgPhase::Release => self.rr << 1 | 1,
        })
    }

    /// The sustain level in attenuation units: SL × 32, SL 15 being 31 × 32.
    pub fn sustain_level(&self) -> u16 {
        if self.sl == 15 {
            31 << 5
        } else {
            (self.sl as u16) << 5
        }
    }

    fn ssg_on(&self) -> bool {
        self.ssg & 8 != 0
    }
}

/// An operator slot's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The 20-bit phase accumulator.
    pub phase: u32,
    /// The envelope's 10-bit attenuation.
    pub att: u16,
    pub eg: EgPhase,
    /// The key as the slot last saw it.
    pub key: bool,
    /// SSG-EG's inversion flag.
    pub ssg_inv: bool,
    /// The output the operator computed last, 14 bits signed.
    pub out: i16,
    /// The outputs the other operators read: the last two results that have left the pipeline
    /// (the latest, and the one before it, which only operator 1's feedback uses).
    pub done: i16,
    pub done_prev: i16,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot { phase: 0, att: MAX_ATT, eg: EgPhase::Release, key: false, ssg_inv: false, out: 0, done: 0, done_prev: 0 }
    }
}

impl Slot {
    /// Advance the phase by one sample's increment.
    pub fn step_phase(&mut self, inc: u32) {
        self.phase = (self.phase + inc) & PHASE_MASK;
    }

    /// The key as the pipeline passes the slot. On an edge it keys the slot on (the phase to 0, the
    /// attack started) or off (the release), and returns the new key.
    pub fn clock_key(&mut self, key: bool, env: &Envelope) -> Option<bool> {
        if key == self.key {
            return None;
        }
        if key {
            self.phase = 0;
            self.ssg_inv = false;
            self.start_attack(env);
        } else {
            if env.ssg_on() {
                // the release starts from the level heard
                self.att = self.eg_output(env);
            }
            self.eg = EgPhase::Release;
        }
        self.key = key;
        Some(key)
    }

    fn start_attack(&mut self, env: &Envelope) {
        if env.rate(env.ar) >= 62 {
            self.att = 0;
            self.eg = EgPhase::Decay;
        } else {
            self.eg = EgPhase::Attack;
        }
    }

    /// SSG-EG's end of a cycle, checked each sample before the EG update: the attenuation at $200
    /// or more.
    /// Returns whether the phase is held at 0 this sample (it then doesn't advance).
    pub fn ssg_cycle(&mut self, env: &Envelope) -> bool {
        if !env.ssg_on() || self.att < SSG_END {
            return false;
        }
        let (attack, alternate, hold) = (env.ssg & 4 != 0, env.ssg & 2 != 0, env.ssg & 1 != 0);
        if alternate && (!hold || !self.ssg_inv) {
            self.ssg_inv = !self.ssg_inv;
        }
        let held = !alternate && !hold;
        if held {
            self.phase = 0;
        }
        if self.eg != EgPhase::Attack {
            if self.eg != EgPhase::Release && !hold {
                self.start_attack(env);
            } else if self.eg == EgPhase::Release || self.ssg_inv == attack {
                self.att = MAX_ATT;
            }
        }
        held
    }

    /// One EG clock, with the global counter's value.
    pub fn clock_envelope(&mut self, env: &Envelope, counter: u16) {
        match self.eg {
            EgPhase::Attack if self.att == 0 => self.eg = EgPhase::Decay,
            _ => {}
        }
        if self.eg == EgPhase::Decay && self.att >= env.sustain_level() {
            self.eg = EgPhase::Sustain;
        }
        let rate = env.phase_rate(self.eg);
        if counter & ((1 << eg_shift(rate)) - 1) != 0 {
            return;
        }
        let inc = eg_increment(rate, counter) as i32;
        if self.eg == EgPhase::Attack {
            // at 62 or more the attack stalls (entering it at such a rate is instant instead)
            if rate < 62 {
                let att = self.att as i32;
                self.att = (att + ((!att * inc) >> 4)).max(0) as u16;
            }
        } else if env.ssg_on() {
            if self.att < SSG_END {
                self.att += 4 * inc as u16;
            }
        } else {
            self.att = (self.att + inc as u16).min(MAX_ATT);
        }
    }

    /// The envelope's output attenuation: the attenuation, inverted by SSG-EG while keyed on and
    /// the inversion flag differs from the attack bit.
    pub fn eg_output(&self, env: &Envelope) -> u16 {
        if env.ssg_on() && self.eg != EgPhase::Release && self.ssg_inv != (env.ssg & 4 != 0) {
            SSG_END.wrapping_sub(self.att) & MAX_ATT
        } else {
            self.att
        }
    }

    /// The operator's result leaves the pipeline: the other operators (and its own feedback) read
    /// it from now on.
    pub fn finish(&mut self) {
        self.done_prev = self.done;
        self.done = self.out;
    }

    pub fn save(&self, w: &mut Writer) {
        w.u32(self.phase);
        w.u16(self.att);
        w.u8(self.eg.to_u8());
        w.bool(self.key);
        w.bool(self.ssg_inv);
        for v in [self.out, self.done, self.done_prev] {
            w.u16(v as u16);
        }
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.phase = r.u32();
        self.att = r.u16();
        self.eg = EgPhase::from_u8(r.u8());
        self.key = r.bool();
        self.ssg_inv = r.bool();
        self.out = r.u16() as i16;
        self.done = r.u16() as i16;
        self.done_prev = r.u16() as i16;
    }
}

/// An operator's output, 14 bits signed: the 20-bit `phase`'s top 10 bits plus `modulation` (in
/// those 10 bits' units) through the log-sine table, with the total attenuation `att` (10 bits)
/// added, through the exponent table.
pub fn output(phase: u32, modulation: i32, att: u16) -> i16 {
    let p = ((phase >> 10) as i32 + modulation) as u32 & 0x3FF;
    let t = tables();
    let quarter = (p & 0xFF) as usize;
    let log_sin = t.log_sin[if p & 0x100 != 0 { quarter ^ 0xFF } else { quarter }] as u32;
    let level = log_sin + ((att as u32 & MAX_ATT as u32) << 2);
    let mag = ((t.exp[(level & 0xFF) as usize ^ 0xFF] as u32) << 2) >> (level >> 8);
    if p & 0x200 != 0 {
        -(mag as i16)
    } else {
        mag as i16
    }
}

/// Operator 1's feedback, in the phase's 10-bit units: its last two outputs summed and shifted
/// right by `10 − fb`; none at `fb` 0.
pub fn feedback(last: i16, before: i16, fb: u8) -> i32 {
    if fb & 7 == 0 {
        0
    } else {
        (last as i32 + before as i32) >> (10 - (fb & 7))
    }
}

/// The modulation into an operator from its modulators' outputs (already summed), in the phase's
/// 10-bit units.
pub fn modulation(sum: i32) -> i32 {
    sum >> 1
}

/// By algorithm ($B0 bits 2-0), the operators whose outputs modulate each operator: bit n is
/// operator n + 1 (operator 1's own input is its feedback). The OPN manual's diagrams.
pub const MODULATORS: [[u8; 4]; 8] = [
    [0, 0b0001, 0b0010, 0b0100], // 1 → 2 → 3 → 4
    [0, 0, 0b0011, 0b0100],      // (1 + 2) → 3 → 4
    [0, 0, 0b0010, 0b0101],      // (1 + (2 → 3)) → 4
    [0, 0b0001, 0, 0b0110],      // ((1 → 2) + 3) → 4
    [0, 0b0001, 0, 0b0100],      // 1 → 2, 3 → 4
    [0, 0b0001, 0b0001, 0b0001], // 1 → 2, 3, 4
    [0, 0b0001, 0, 0],           // 1 → 2, 3, 4
    [0; 4],                      // 1, 2, 3, 4
];

/// By algorithm, the operators heard (the carriers), bit n operator n + 1.
pub const CARRIERS: [u8; 8] = [0b1000, 0b1000, 0b1000, 0b1000, 0b1010, 0b1110, 0b1110, 0b1111];

/// The YM2612's [`clamp_channel`] limit: 14 bits signed.
pub const LIMIT_14: i16 = 0x1FFF;

/// A channel's output: the sum of its carriers clamped to `limit`, on the YM2612 14 bits signed (Eke,
/// SpritesMind p=9005). ESTIMATE: see the module doc.
pub fn clamp_channel(sum: i32, limit: i16) -> i16 {
    sum.clamp(-(limit as i32) - 1, limit as i32) as i16
}

/// An operator's total attenuation (10 bits, saturating at $3FF): its envelope output, its TL
/// ($40 bits 6-0, × 8) and the LFO's AM when the operator's AM bit ($60 bit 7) is set.
pub fn total_attenuation(eg_out: u16, tl: u8, am: u16) -> u16 {
    (eg_out + ((tl as u16 & 0x7F) << 3) + am).min(MAX_ATT)
}

/// The phase increment per sample of an 11-bit F-number at a block, with detune `dt` ($30 bits
/// 6-4), multiple `mul` ($30 bits 3-0) and the LFO's PM offset `pm` to the F-number.
pub fn phase_increment(fnum: u16, block: u8, dt: u8, mul: u8, pm: i16) -> u32 {
    let f = (fnum as i32 + pm as i32) as u32 & 0x7FF;
    let base = (f << (block & 7)) >> 1;
    let d = DETUNE[(dt & 3) as usize][key_code(block, fnum) as usize] as u32;
    let detuned = if dt & 4 != 0 { base.wrapping_sub(d) } else { base + d } & 0x1FFFF;
    let mul = (mul & 15) as u32;
    (if mul == 0 { detuned >> 1 } else { detuned * mul }) & PHASE_MASK
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: (u16, u8) = (1081, 4);

    #[test]
    fn a4_advances_by_8648_a_sample() {
        assert_eq!(phase_increment(A4.0, A4.1, 0, 1, 0), 8648);
        // 8648 / 2^20 of a turn at 53,267 Hz is 439.3 Hz
        let hz = 8648.0 * 53267.0 / (1u32 << 20) as f64;
        assert!((hz - 440.0).abs() < 1.0, "{hz}");
    }

    #[test]
    fn detune_adds_or_subtracts_by_its_sign_bit() {
        // A4's key code is 18: detunes 3, 6 and 9
        assert_eq!(phase_increment(A4.0, A4.1, 1, 1, 0), 8648 + 3);
        assert_eq!(phase_increment(A4.0, A4.1, 2, 1, 0), 8648 + 6);
        assert_eq!(phase_increment(A4.0, A4.1, 3, 1, 0), 8648 + 9);
        assert_eq!(phase_increment(A4.0, A4.1, 4, 1, 0), 8648, "-0");
        assert_eq!(phase_increment(A4.0, A4.1, 5, 1, 0), 8648 - 3);
        assert_eq!(phase_increment(A4.0, A4.1, 6, 1, 0), 8648 - 6);
        assert_eq!(phase_increment(A4.0, A4.1, 7, 1, 0), 8648 - 9);
        // the detune is added before the multiple
        assert_eq!(phase_increment(A4.0, A4.1, 3, 2, 0), (8648 + 9) * 2);
    }

    #[test]
    fn a_negative_detune_below_the_lowest_note_wraps_at_17_bits() {
        // F-number 1 at block 0 is 0 after the shift; key code 0's DT 3 is 2
        assert_eq!(phase_increment(1, 0, 7, 1, 0), 0x1FFFE);
        assert_eq!(phase_increment(1, 0, 7, 0, 0), 0xFFFF);
        // the 20-bit product of a wrapped value wraps too
        assert_eq!(phase_increment(1, 0, 7, 15, 0), 0x1FFFE * 15 & 0xFFFFF);
    }

    #[test]
    fn mul_0_is_a_half_and_15_the_most() {
        assert_eq!(phase_increment(A4.0, A4.1, 0, 0, 0), 4324);
        assert_eq!(phase_increment(A4.0, A4.1, 0, 15, 0), 8648 * 15);
        // the top note at MUL 15 fills the 20 bits
        assert_eq!(phase_increment(0x7FF, 7, 0, 15, 0), (0x7FF << 6) * 15 & 0xFFFFF);
    }

    #[test]
    fn pm_moves_the_fnum_but_not_the_key_code() {
        assert_eq!(phase_increment(A4.0, A4.1, 0, 1, 10), (1091 << 4) >> 1);
        assert_eq!(phase_increment(A4.0, A4.1, 0, 1, -10), (1071 << 4) >> 1);
        // key code 18 still: detune 9
        assert_eq!(phase_increment(A4.0, A4.1, 3, 1, -10), ((1071 << 4) >> 1) + 9);
        // the moved F-number wraps at 11 bits: 2047 + 95 plays as 94 (MAME 0.276 and BlastEm 1.0
        // both fall to about 150 Hz there from 3328 Hz, timing.rs)
        assert_eq!(phase_increment(0x7FF, 6, 0, 1, 95), (94 << 6) >> 1);
        assert_eq!(phase_increment(0, 6, 0, 1, -1), (0x7FF << 6) >> 1);
    }

    #[test]
    fn the_phase_wraps_at_20_bits() {
        let mut s = Slot { phase: 0xFFFF0, ..Slot::default() };
        s.step_phase(0x20);
        assert_eq!(s.phase, 0x10);
    }

    /// A slot run sample by sample as the pipeline runs it: the key, SSG-EG's cycle, and an EG
    /// clock every third sample from the first, with the counter counting 1 to 4095 at each.
    struct Run {
        slot: Slot,
        env: Envelope,
        samples: u32,
        counter: u16,
    }

    impl Run {
        fn new(env: Envelope) -> Run {
            Run { slot: Slot::default(), env, samples: 0, counter: 1 }
        }

        fn sample(&mut self, key: bool) {
            self.slot.clock_key(key, &self.env);
            self.slot.ssg_cycle(&self.env);
            if self.samples % 3 == 0 {
                self.slot.clock_envelope(&self.env, self.counter);
                self.counter = self.counter % 4095 + 1;
            }
            self.samples += 1;
        }

        /// Samples with the key until `done`, up to `max`: how many.
        fn until(&mut self, key: bool, max: u32, done: impl Fn(&Slot) -> bool) -> Option<u32> {
            (1..=max).find(|_| {
                self.sample(key);
                done(&self.slot)
            })
        }
    }

    fn env(ar: u8, dr: u8, sr: u8, rr: u8, sl: u8) -> Envelope {
        Envelope { ar, dr, sr, rr, sl, ..Envelope::default() }
    }

    #[test]
    fn attack_at_rate_62_reaches_0_at_once() {
        let e = env(31, 0, 0, 0, 15);
        assert_eq!(e.rate(e.ar), 62);
        let mut r = Run::new(e);
        r.slot.phase = 0x1234;
        r.sample(true);
        assert_eq!((r.slot.att, r.slot.eg, r.slot.phase), (0, EgPhase::Decay, 0), "the phase reset too");
    }

    #[test]
    fn attack_at_rate_48_takes_73_eg_clocks() {
        // rate 48 adds 1 at every EG clock: (~att × 1) >> 4 from 1023 is 73 updates to 0, the first
        // in the key on's sample and one every 3 samples after it
        let e = env(24, 0, 0, 0, 0);
        assert_eq!(e.rate(e.ar), 48);
        let mut r = Run::new(e);
        r.sample(true);
        assert_eq!((r.slot.att, r.slot.eg), (1023 - 64, EgPhase::Attack), "(~1023 × 1) >> 4 = -64");
        assert_eq!(r.until(true, 1000, |s| s.att == 0), Some(72 * 3));
        // a slower rate: 32 updates at every 8th EG clock, by 1 at every other one of those (its
        // pattern 0, 1, 0, 1, ...), so the first comes at counter 8 (the 8th EG clock, the counter
        // starting at 1) and the 73rd 72 × 16 later
        let mut r = Run::new(env(16, 0, 0, 0, 0));
        assert_eq!(r.until(true, 100_000, |s| s.att == 0), Some(1 + (7 + 72 * 16) * 3));
    }

    #[test]
    fn an_attack_raised_to_rate_62_stalls() {
        let mut r = Run::new(env(20, 0, 0, 0, 0));
        r.until(true, 10_000, |s| s.att < 900).unwrap();
        r.env.ar = 31;
        let att = r.slot.att;
        for _ in 0..300 {
            r.sample(true);
        }
        assert_eq!((r.slot.att, r.slot.eg), (att, EgPhase::Attack), "frozen");
        r.env.ar = 20;
        r.until(true, 10_000, |s| s.att < att).expect("it goes on below 62");
    }

    #[test]
    fn decay_stops_at_the_sustain_level() {
        // instant attack, decay at rate 48 (1 an EG clock), SL 5 = 160, no sustain rate
        let mut r = Run::new(env(31, 24, 0, 0, 5));
        r.sample(true);
        assert_eq!(r.until(true, 2000, |s| s.att == 160), Some(160 * 3 - 3));
        assert_eq!(r.slot.eg, EgPhase::Decay);
        for _ in 0..300 {
            r.sample(true);
        }
        assert_eq!((r.slot.att, r.slot.eg), (160, EgPhase::Sustain));
        // SL 15 is 31 × 32, not 15 × 32
        assert_eq!(env(0, 0, 0, 0, 15).sustain_level(), 992);
        assert_eq!(env(0, 0, 0, 0, 14).sustain_level(), 448);
        // the sustain rate goes on down to silence and stops there
        let mut r = Run::new(env(31, 31, 24, 0, 1));
        assert!(r.until(true, 5000, |s| s.att == MAX_ATT && s.eg == EgPhase::Sustain).is_some());
        for _ in 0..30 {
            r.sample(true);
        }
        assert_eq!(r.slot.att, MAX_ATT);
    }

    #[test]
    fn release_at_rr_15_falls_by_8_an_eg_clock() {
        let e = env(31, 0, 0, 15, 0);
        assert_eq!(e.phase_rate(EgPhase::Release), 62, "2 × (2·15 + 1)");
        let mut r = Run::new(e);
        r.sample(true);
        assert_eq!(r.slot.att, 0);
        // the key off's sample is the next EG clock's: 128 updates of 8, one every 3 samples
        r.sample(false);
        r.sample(false);
        assert_eq!((r.slot.att, r.slot.eg), (0, EgPhase::Release));
        assert_eq!(r.until(false, 2000, |s| s.att == MAX_ATT), Some(127 * 3 + 1));
        // RR 0 is rate 2 at the slowest, not 0: it still releases
        assert_eq!(env(0, 0, 0, 0, 0).phase_rate(EgPhase::Release), 2);
    }

    #[test]
    fn key_scaling_raises_the_rate() {
        let at = |ks, kc| Envelope { ks, kc, ..env(1, 0, 0, 0, 0) };
        // rks = key code >> (3 − KS)
        assert_eq!([0, 1, 2, 3].map(|ks| at(ks, 31).rate(1)), [2 + 3, 2 + 7, 2 + 15, 2 + 31]);
        assert_eq!(at(3, 12).rate(1), 14);
        assert_eq!(at(3, 31).rate(31), 63, "clamped");
        assert_eq!(at(3, 31).rate(0), 0, "a rate of 0 stays 0");
        // the attack is shorter at a high key code
        let slow = Run::new(Envelope { ks: 3, kc: 0, ..env(20, 0, 0, 0, 0) }).until(true, 100_000, |s| s.att == 0);
        let fast = Run::new(Envelope { ks: 3, kc: 20, ..env(20, 0, 0, 0, 0) }).until(true, 100_000, |s| s.att == 0);
        assert!(fast.unwrap() * 8 < slow.unwrap(), "{fast:?} {slow:?}");
    }

    #[test]
    fn key_on_during_release_attacks_from_where_it_is() {
        let mut r = Run::new(env(31, 0, 0, 14, 0));
        r.sample(true);
        r.until(false, 100_000, |s| s.att > 500).unwrap();
        let att = r.slot.att;
        r.slot.phase = 0x5555;
        r.env.ar = 10; // a slow attack, so it shows
        r.sample(true);
        assert_eq!(r.slot.eg, EgPhase::Attack);
        assert_eq!(r.slot.phase, 0);
        assert!(r.slot.att <= att && r.slot.att > att - 64, "from {att}: {}", r.slot.att);
    }

    /// How a stretch of the output moves: up (getting louder), down, held loud or held silent.
    #[derive(Debug, PartialEq)]
    enum Shape {
        Down,
        Up,
        Loud,
        Silent,
    }

    fn shape(early: u16, late: u16) -> Shape {
        match (early, late) {
            (0, 0) => Shape::Loud,
            (MAX_ATT, MAX_ATT) => Shape::Silent,
            (e, l) if e < 0x80 && l > 0x180 && l < SSG_END => Shape::Down,
            (e, l) if e > 0x180 && e <= SSG_END && l < 0x80 => Shape::Up,
            _ => panic!("{early:#x} then {late:#x}"),
        }
    }

    #[test]
    fn ssg_eg_modes_8_to_15_over_two_periods() {
        use Shape::*;
        let expected = [
            (8, [Down, Down]),
            (9, [Down, Silent]),
            (10, [Down, Up]),
            (11, [Down, Loud]),
            (12, [Up, Up]),
            (13, [Up, Loud]),
            (14, [Up, Down]),
            (15, [Up, Silent]),
        ];
        for (ssg, shapes) in expected {
            // instant attack; decay and sustain at rate 62: 8 × 4 = 32 an EG clock, 16 EG clocks
            // from 0 to $200, ending the first cycle at sample 46 and the second at 94
            let mut r = Run::new(Envelope { ssg, ..env(31, 31, 31, 0, 15) });
            let out: Vec<u16> = (0..140)
                .map(|_| {
                    r.sample(true);
                    r.slot.eg_output(&r.env)
                })
                .collect();
            assert_eq!(shape(out[1], out[40]), shapes[0], "mode {ssg}, the first period");
            assert_eq!(shape(out[47], out[88]), shapes[1], "mode {ssg}, the second period");
            if ssg & 1 != 0 {
                assert_eq!(shape(out[100], out[139]), shapes[1], "mode {ssg} holds");
            } else {
                assert_eq!(shape(out[95], out[136]), shapes[0], "mode {ssg}, a third period like the first");
            }
            assert!(out.iter().all(|&o| o <= SSG_END || o == MAX_ATT), "mode {ssg}: 48 dB a cycle");
        }
    }

    #[test]
    fn ssg_eg_repeat_resets_the_phase_unless_it_alternates() {
        for (ssg, reset) in [(8, true), (10, false)] {
            let mut r = Run::new(Envelope { ssg, ..env(31, 31, 31, 0, 15) });
            for _ in 0..46 {
                r.sample(true);
            }
            r.slot.phase = 0x1234;
            r.sample(true); // the cycle's end
            assert_eq!(r.slot.phase == 0, reset, "mode {ssg}");
        }
        // without SSG-EG the 4× and the $200 end don't apply: the decay runs on to the SL
        let mut r = Run::new(env(31, 31, 31, 0, 15));
        assert!(r.until(true, 1000, |s| s.att == MAX_ATT).is_some());
    }

    #[test]
    fn ssg_eg_key_off_releases_from_the_level_heard() {
        // mode 12, inverted: halfway through a cycle the output is $200 − att
        let mut r = Run::new(Envelope { ssg: 12, ..env(31, 31, 31, 15, 15) });
        for _ in 0..30 {
            r.sample(true);
        }
        let heard = r.slot.eg_output(&r.env);
        assert_eq!(heard, SSG_END - r.slot.att);
        r.slot.clock_key(false, &r.env);
        assert_eq!(r.slot.eg, EgPhase::Release);
        assert_eq!(r.slot.eg_output(&r.env), heard, "not inverted any more, the same level");
        assert_eq!(r.slot.att, heard);
        // the release runs at 4× to $200, then to silence
        assert!(r.until(false, 200, |s| s.att == MAX_ATT).is_some());
    }

    #[test]
    fn an_ssg_eg_release_reaching_200h_is_silenced_that_sample() {
        // RR 0: rate 2, an update at most every 2048 EG clocks; the threshold doesn't wait for it
        let mut r = Run::new(Envelope { ssg: 8, ..env(31, 0, 0, 0, 15) });
        r.sample(true);
        r.sample(false);
        r.slot.att = SSG_END - 1;
        r.sample(false);
        assert_eq!(r.slot.att, SSG_END - 1, "no update yet");
        r.slot.att = SSG_END;
        r.sample(false);
        assert_eq!((r.slot.att, r.slot.eg), (MAX_ATT, EgPhase::Release));
    }

    #[test]
    fn a_held_ssg_eg_phase_reports_it() {
        let e = Envelope { ssg: 8, ..env(31, 31, 31, 0, 15) };
        let mut s = Slot { phase: 0x1234, att: SSG_END, eg: EgPhase::Decay, key: true, ..Slot::default() };
        assert!(s.ssg_cycle(&e));
        assert_eq!((s.phase, s.att, s.eg), (0, 0, EgPhase::Decay), "held, and the attack restarted at once");
        assert!(!s.ssg_cycle(&e), "below $200: not held");
        let mut s = Slot { att: SSG_END, eg: EgPhase::Decay, ..s };
        assert!(!s.ssg_cycle(&Envelope { ssg: 10, ..e }), "alternate doesn't hold the phase");
    }

    #[test]
    fn the_total_attenuation_adds_tl_and_am_and_saturates() {
        assert_eq!(total_attenuation(100, 0, 0), 100);
        assert_eq!(total_attenuation(100, 10, 0), 180, "TL × 8");
        assert_eq!(total_attenuation(100, 10, 126), 306);
        assert_eq!(total_attenuation(100, 0x7F, 126), MAX_ATT);
        assert_eq!(total_attenuation(0, 0xFF, 0), 0x7F << 3, "TL is 7 bits");
    }

    #[test]
    fn a_slot_saves_and_restores() {
        let s = Slot {
            phase: 0xABCDE,
            att: 0x1F3,
            eg: EgPhase::Sustain,
            key: true,
            ssg_inv: true,
            out: -8168,
            done: 1234,
            done_prev: -1,
        };
        let mut w = Writer::new();
        s.save(&mut w);
        let mut t = Slot::default();
        let mut r = Reader::new(&w.buf);
        t.restore(&mut r);
        assert!(r.done());
        assert_eq!(s, t);
    }

    /// The phase accumulator whose top 10 bits are `p`.
    fn ph(p: u32) -> u32 {
        p << 10
    }

    #[test]
    fn the_output_follows_the_quarter_wave_sine() {
        // the peak, at a quarter turn: log-sine 0, exponent $7FA << 2
        assert_eq!(output(ph(256), 0, 0), 8168);
        assert_eq!(output(ph(255), 0, 0), 8168, "mirrored around the peak");
        // the quarter is mirrored by bit 8 and negated by bit 9
        for p in [0, 1, 37, 100, 200, 254] {
            let o = output(ph(p), 0, 0);
            assert_eq!(output(ph(511 - p), 0, 0), o, "{p}");
            assert_eq!(output(ph(512 + p), 0, 0), -o, "{p}");
            assert_eq!(output(ph(1023 - p), 0, 0), -o, "{p}");
        }
        // rising through the first quarter, and close to 8168 · sin
        for p in 0..256 {
            let o = output(ph(p), 0, 0) as f64;
            let sine = 8168.0 * ((p as f64 + 0.5) * std::f64::consts::PI / 512.0).sin();
            assert!((o - sine).abs() <= sine * 0.004 + 1.0, "{p}: {o} vs {sine}");
        }
        assert_eq!(output(ph(0), 0, 0), 25, "the smallest step: level $859 is 2^-8.35");
        // the low 10 bits of the phase don't count
        assert_eq!(output(ph(256) | 0x3FF, 0, 0), 8168);
    }

    #[test]
    fn the_attenuation_halves_the_output_every_256_units_of_level() {
        // 64 attenuation units (6 dB, TL 8) are 256 of level: a halving
        assert_eq!(output(ph(256), 0, 64), 4084);
        assert_eq!(output(ph(256), 0, 128), 2042);
        assert_eq!(output(ph(768), 0, 192), -1021);
        assert_eq!(output(ph(256), 0, MAX_ATT), 0, "silent");
        assert_eq!(output(ph(768), 0, MAX_ATT), 0);
        // between: one unit is 4 of level, 2^(-4/256): the exponent's entry 251, 2020
        assert_eq!(output(ph(256), 0, 1), 2020 << 2);
    }

    #[test]
    fn modulation_moves_the_phase_in_its_top_10_bits() {
        assert_eq!(output(ph(0), 256, 0), 8168);
        assert_eq!(output(ph(512), -256, 0), 8168);
        assert_eq!(output(ph(0), -256, 0), -8168, "wrapping below 0");
        assert_eq!(output(ph(1000), 1024 * 3 + 280, 0), output(ph(256), 0, 0), "and at 10 bits");
        // a full-scale modulator: 8168 >> 1 is 4084 units, almost 4 turns
        assert_eq!(modulation(8168), 4084);
        assert_eq!(modulation(8168 + 4084), 6126, "summed before the shift");
        assert_eq!(modulation(-3), -2, "an arithmetic shift");
    }

    #[test]
    fn feedback_sums_the_last_two_outputs_by_the_manuals_depths() {
        assert_eq!(feedback(8168, 8168, 0), 0);
        // FB 7 is 4π: two full-scale outputs move the phase by 2042, almost 2 turns of 1024
        assert_eq!(feedback(8168, 8168, 7), 2042);
        // each step down halves it: FB 1 is π/16, 32 units
        assert_eq!([6, 5, 4, 3, 2, 1].map(|fb| feedback(8168, 8168, fb)), [1021, 510, 255, 127, 63, 31]);
        // the two are summed: one alone is half
        assert_eq!(feedback(8168, 0, 7), 1021);
        assert_eq!(feedback(-8168, -8168, 7), -2042);
        assert_eq!(feedback(100, -100, 7), 0);
    }

    #[test]
    fn the_algorithms_follow_the_manuals_diagrams() {
        // every algorithm hears operator 4, and operator 4 modulates nothing
        for alg in 0..8 {
            assert_ne!(CARRIERS[alg] & 0b1000, 0);
            assert!(MODULATORS[alg].iter().all(|m| m & 0b1000 == 0));
            assert_eq!(MODULATORS[alg][0], 0, "operator 1 takes only its feedback");
            // a carrier modulates nothing; a modulator is not heard
            let modulating = MODULATORS[alg].iter().fold(0, |a, m| a | m);
            assert_eq!(modulating & CARRIERS[alg], 0, "algorithm {alg}");
            // every operator either modulates or is heard
            assert_eq!(modulating | CARRIERS[alg], 0b1111, "algorithm {alg}");
        }
        assert_eq!(CARRIERS.map(|c| c.count_ones()), [1, 1, 1, 1, 2, 3, 3, 4]);
    }

    #[test]
    fn a_channel_clamps_to_14_bits() {
        assert_eq!(clamp_channel(8168 * 4, LIMIT_14), 0x1FFF);
        assert_eq!(clamp_channel(-8168 * 4, LIMIT_14), -0x2000);
        assert_eq!(clamp_channel(-1234, LIMIT_14), -1234);
        assert_eq!(clamp_channel(8168 * 4, i16::MAX), 8168 * 4);
    }
}
