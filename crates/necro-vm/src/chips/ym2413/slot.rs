//! One operator slot of the YM2413: its state, which the pipeline steps one slot at a time, and
//! its phase generator.
//!
//! The YM2413's behaviour here is written from Yamaha's YM2413 application manual and Wouter
//! Vermaelen's measurements of a real chip (SMS Power, "YM2413 Reverse Engineering Notes",
//! 2015-2018; their text and data in github.com/andete/ym2413, results/), cited by date.
//!
//! # Phase
//!
//! The phase is a 19-bit counter, 10 integer bits (the position in the 1024-step sine) above 9
//! fractional ones (2015-03-16: "Phase-counter is a 10.9-fixed-point counter"; the die has 18
//! chains of 19 flip-flops for it). Each sample it advances by
//!
//! `step = (((2·F + pm) × ML[MULTI]) << block) >> 2`
//!
//! with F the channel's 9-bit F-number, the block 3 bits, [`ML`] the application manual's multiple
//! table doubled (½, 1, 2, ..., 10, 10, 12, 12, 15, 15 as 1, 2, 4, ..., 30) and `pm` the vibrato's
//! offset, 0 without vibrato, when the formula is the 2015-03-16 note's `((F × ML) << block) >> 1`
//! (2015-12-01 adds the vibrato). The step can take 20 bits; its top bit falls off the 19-bit
//! counter, which wraps.
//!
//! The vibrato ([`pm_offset`]) takes its row from the F-number's top 3 bits and its column from
//! the LFO's position, which advances every 1024 samples through 8 columns (6.1 Hz at 3.58 MHz,
//! where the manual says 6.4): the third column is the F-number's top 3 bits, the second and
//! fourth half of it, the first and fifth 0, the last three the first three negated (2015-12-01:
//! the row for 7 measured as 0, 3, 7, 3, 0, −3, −7, −3, about 14 cents).
//!
//! # Envelope
//!
//! The envelope is a 7-bit level, 0 loudest to 127, 0.375 dB a step (2015-03-20: 128 steps over
//! 48 dB; the die has 18 chains of 7 flip-flops). Its states (2015-12-31's model): damp, attack,
//! decay, sustain, and the release, which is no state of its own but the key being off (on a
//! carrier: a modulator ignores the key going off and carries on, 2015-12-31 "the modulator
//! envelope does not switch to the release phase").
//!
//! - Key on (an edge of the key as the slot sees it) starts the damp: a decay at rate 12 until the
//!   level's top 5 bits are all set (124 or more, 2017-01-26 "the damp phase only goes up to 124").
//!   The damp's end resets the phase to 0 and starts the attack, or with AR 15 puts the level at 0
//!   and goes straight to the decay (2017-01-26 §2.8).
//! - Attack: the level moves to `x − (x >> m) − 1` (floored at 0) at its updates, `m` = 4 below
//!   rate 48 (updates at the global counter's multiples of `2^shift`, ignoring its 2 low bits, so in
//!   runs of 4 samples), and every sample from rate 48 with `m` = 16 − rate/4, one less in the
//!   counter's boosted quarters (2017-01-26 §2.5-2.7). AR 0 and AR 15 hold it (§2.8). At 0 the
//!   decay starts.
//! - Decay: the level rises by the rate's increment ([`decay_increment`]) until its top 4 bits are
//!   SL (an equality on the top bits, 2015-12-31 b2/b3), then sustain.
//! - Sustain: a sustained (EG type 1) operator holds; a percussive one decays at RR.
//! - Release (a carrier with its key off): at rate 5 with the channel's sustain bit, else at RR for
//!   a sustained operator and 7 for a percussive one (2015-12-31, the text; its pseudo-code swaps
//!   the EG types).
//!
//! The rates: `4·R + Rks` clamped to 63, R = 0 staying 0, where Rks is the block's top 2 bits, or
//! with KSR the block and the F-number's bit 8 (the application manual's table, measured
//! 2015-12-24). The decay-direction increments ([`decay_increment`], 2015-03-20 and 2017-01-26 §3):
//! below rate 52 the rate updates when the global counter's low `13 − rate/4` bits are 0, by the
//! 8-step pattern of its low 2 bits indexed by the counter's next 3 bits; from 52 every sample,
//! where the rates 52-55 add 1 every other sample and 1 every sample in their boosted quarters, 56-59
//! add 1 and 2 in their boosted quarters, and 60-63 add 2. A boosted quarter is a run of 4 samples
//! whose counter bits 3-2 pick a 1 from the same patterns' even columns: rate & 3 = 1 boosts 4
//! samples in 16, 2 boosts 8, 3 boosts 12. The level stops at 127.
//!
//! The global counter counts once a sample, at its end, from 0 at power on.
//! ESTIMATE (the notes measure segment lengths, not the order inside a sample): in each sample a
//! slot latches its key, then makes its state's transition (damp to attack, attack to decay, decay
//! to sustain) and then its update with the new state's rate; the damp's phase reset comes before
//! the sample's output; the AR 15 jump is taken only at the damp's end. ESTIMATE: R = 0 is rate 0
//! for the decay and the release too (the manual's rate table has no entry for it; the notes'
//! DR 0 and RR 0 never moved); rates 60-63 of an attack below AR 15 (AR 14 with a high Rks) use
//! `m` = 1, the fastest the boosted pattern reaches. The power-on level is 127 with the key off.
//!
//! # Output
//!
//! An operator's output (2015-04-09, 2015-12-03, 2015-12-12, 2016-07-16): the phase's 10 integer
//! bits plus the modulation, through the quarter-wave log-sine table (bit 8 mirrors it, bit 9 is
//! the sign), plus the total attenuation × 16, through the exponent table:
//!
//! - the log-sine table: `round(−log2(sin((i + ½)·π/512))·256)`, 256 entries, 2137 down to 0;
//! - the exponent table: `round((2^(i/256) − 1)·1024)`, 256 entries of 10 bits; a level `L` gives
//!   `((exp[255 − (L & 255)] | 1024) << 1) >> (L >> 8)`, 12 bits, its one's complement when the
//!   sign is set (so a negative half has a −0).
//! - The total attenuation, clamped to 127: the envelope level, the KSL's attenuation ([`ksl`]),
//!   the tremolo's level, and 2·TL for the modulator (0.75 dB a step) or 8·volume for the carrier
//!   (3 dB).
//! - The half sine (DM, DC): the negative half's magnitude is 0 but its sign stays, so it is −0
//!   (2016-07-16).
//! - An envelope level of 124 or more (top 5 bits set) mutes the operator: its output is +0
//!   (2016-07-16).
//! - The modulator's output is the 12-bit result >> 1 (−2048 to 2047); it moves the carrier's
//!   phase by twice that, so a full-scale modulator is ±8π. Its feedback is the sum of its last two
//!   outputs >> (8 − FB), none at FB 0 (FB 7 is ±4π, the manual's table halving each step down).
//!   The carrier reads the modulator's output of the sample before (2015-12-03: "mod is 1 sample
//!   behind car").
//! - The carrier's output is the 12-bit result >> 4: −256 to 255, the 9-bit DAC's range.

use std::sync::OnceLock;

use crate::{Reader, Writer};

/// Bits of the phase counter.
pub const PHASE_BITS: u32 = 19;
const PHASE_MASK: u32 = (1 << PHASE_BITS) - 1;

/// The multiple of MULTI 0-15, doubled: the manual's ½, 1, 2, ..., 10, 10, 12, 12, 15, 15 × 2.
pub const ML: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];

/// The vibrato's offset to `2·F` for a 9-bit F-number at the LFO's position `step` (0-7).
pub fn pm_offset(fnum: u16, step: u8) -> i32 {
    let row = (fnum >> 6 & 7) as i32;
    let v = match step & 3 {
        0 => 0,
        2 => row,
        _ => row >> 1,
    };
    if step & 4 != 0 {
        -v
    } else {
        v
    }
}

/// The phase step per sample of a 9-bit F-number at a block, with MULTI `mul` and the vibrato's
/// offset `pm` (0 without vibrato).
pub fn phase_increment(fnum: u16, block: u8, mul: u8, pm: i32) -> u32 {
    let f = 2 * (fnum & 0x1FF) as i32 + pm;
    (((f.max(0) as u32 * ML[(mul & 15) as usize]) << (block & 7)) >> 2) & PHASE_MASK
}

/// The quarter-wave log-sine table and the exponent table, generated on first use.
pub struct Tables {
    pub log_sin: [u16; 256],
    pub exp: [u16; 256],
}

/// The tables: `round(−log2(sin((i + ½)·π/512))·256)` and `round((2^(i/256) − 1)·1024)`. No entry
/// of either lies near a half, so any platform's floating point gives the same integers.
pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = Tables { log_sin: [0; 256], exp: [0; 256] };
        for i in 0..256 {
            let x = (i as f64 + 0.5) * std::f64::consts::PI / 512.0;
            t.log_sin[i] = (-x.sin().log2() * 256.0).round() as u16;
            t.exp[i] = (((i as f64 / 256.0).exp2() - 1.0) * 1024.0).round() as u16;
        }
        t
    })
}

/// The level that mutes an operator: its top 5 bits set.
pub const MUTE: u8 = 0x7C;
/// The quietest level.
pub const MAX_LEVEL: u8 = 127;

/// The 8-step increment patterns of a rate's low 2 bits.
pub const PATTERNS: [[u8; 8]; 4] =
    [[0, 1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 1, 1, 0, 1], [0, 1, 1, 1, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 1]];

/// The effective rate (0-63) of a 4-bit rate register `r` with the key scale `rks`: 0 stays 0.
pub fn rate(r: u8, rks: u8) -> u8 {
    if r == 0 {
        0
    } else {
        (4 * r + rks).min(63)
    }
}

/// The key scale of the rates: with KSR the block above the F-number's bit 8, without it the
/// block's top 2 bits.
pub fn rks(ksr: bool, block: u8, fnum: u16) -> u8 {
    if ksr {
        (block & 7) << 1 | (fnum >> 8 & 1) as u8
    } else {
        (block & 7) >> 1
    }
}

/// Whether the fast rates' boosted quarter is on at the global counter: the pattern of the rate's
/// low 2 bits at the even column the counter's bits 3-2 pick.
fn boosted(rate: u8, counter: u16) -> bool {
    PATTERNS[(rate & 3) as usize][(counter >> 1 & 6) as usize] != 0
}

/// The level a decay, sustain, release or damp at `rate` adds this sample, at the global counter.
pub fn decay_increment(rate: u8, counter: u16) -> u8 {
    match rate {
        0..=3 => 0,
        4..=51 => {
            let shift = 13 - (rate / 4) as u32;
            if counter & ((1 << shift) - 1) != 0 {
                0
            } else {
                PATTERNS[(rate & 3) as usize][(counter >> shift & 7) as usize]
            }
        }
        52..=55 => {
            if boosted(rate, counter) {
                1
            } else {
                (counter & 1) as u8
            }
        }
        56..=59 => 1 + boosted(rate, counter) as u8,
        _ => 2,
    }
}

/// The attack's move: `x − (x >> m) − 1`, floored at 0.
pub fn attack_curve(level: u8, m: u32) -> u8 {
    (level as i32 - (level >> m) as i32 - 1).max(0) as u8
}

/// The attack at `rate` this sample, at the global counter: the new level.
pub fn attack_step(level: u8, rate: u8, counter: u16) -> u8 {
    match rate {
        0..=3 => level,
        4..=47 => {
            let shift = 13 - (rate / 4) as u32;
            let mask = ((1u16 << shift) - 1) & !3;
            if counter & mask != 0 || PATTERNS[(rate & 3) as usize][(counter >> shift & 7) as usize] == 0 {
                level
            } else {
                attack_curve(level, 4)
            }
        }
        _ => {
            let m = 16 - (rate / 4) as u32 - boosted(rate, counter) as u32;
            attack_curve(level, m.max(1))
        }
    }
}

/// The envelope's state, as kept in the slot. The release is the key being off (on a carrier).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EgState {
    Damp,
    Attack,
    Decay,
    Sustain,
}

/// The envelope's phase as shown: the state, or the release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EgPhase {
    Damp,
    Attack,
    Decay,
    Sustain,
    Release,
}

impl EgPhase {
    pub fn name(self) -> &'static str {
        match self {
            EgPhase::Damp => "damp",
            EgPhase::Attack => "attack",
            EgPhase::Decay => "decay",
            EgPhase::Sustain => "sustain",
            EgPhase::Release => "release",
        }
    }
}

impl EgState {
    fn to_u8(self) -> u8 {
        self as u8
    }

    fn from_u8(v: u8) -> EgState {
        [EgState::Damp, EgState::Attack, EgState::Decay, EgState::Sustain][v as usize & 3]
    }
}

/// What an operator's envelope reads: its patch's rates, sustain level and EG type, the key scale
/// of its channel's frequency, the channel's sustain bit, and whether the key going off releases
/// it (a carrier).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    pub ar: u8,
    pub dr: u8,
    pub sl: u8,
    pub rr: u8,
    pub rks: u8,
    /// EG type 1: the sustain holds.
    pub sustained: bool,
    /// The channel's sustain bit: the release at rate 5.
    pub sus: bool,
    /// Whether the key going off releases the operator.
    pub releases: bool,
}

impl Envelope {
    /// The 4-bit rate of the release.
    pub fn release_rate(&self) -> u8 {
        if self.sus {
            5
        } else if self.sustained {
            self.rr
        } else {
            7
        }
    }
}

/// An operator slot's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The 19-bit phase counter: 10.9 fixed point.
    pub phase: u32,
    /// The envelope's 7-bit level, 0 loudest.
    pub level: u8,
    pub state: EgState,
    /// The key as the slot last saw it.
    pub key: bool,
    /// The output it computed last (a modulator's −2048 to 2047, a carrier's −256 to 255), and a
    /// modulator's output of the sample before that (its feedback's second term, and what its
    /// carrier reads).
    pub out: i16,
    pub prev: i16,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot { phase: 0, level: MAX_LEVEL, state: EgState::Sustain, key: false, out: 0, prev: 0 }
    }
}

impl Slot {
    /// Advance the phase by one sample's step.
    pub fn step_phase(&mut self, inc: u32) {
        self.phase = (self.phase + inc) & PHASE_MASK;
    }

    /// The phase's integer part: the position in the 1024-step sine.
    pub fn phase10(&self) -> u32 {
        self.phase >> 9
    }

    /// Whether the envelope mutes the operator: a level of 124 or more.
    pub fn muted(&self) -> bool {
        self.level & MUTE == MUTE
    }

    /// The envelope's phase as shown, for an operator with `env`.
    pub fn eg_phase(&self, env: &Envelope) -> EgPhase {
        if env.releases && !self.key {
            return EgPhase::Release;
        }
        match self.state {
            EgState::Damp => EgPhase::Damp,
            EgState::Attack => EgPhase::Attack,
            EgState::Decay => EgPhase::Decay,
            EgState::Sustain => EgPhase::Sustain,
        }
    }

    /// The key as the pipeline passes the slot: on an edge to on the damp starts. Returns the new
    /// key on an edge.
    pub fn clock_key(&mut self, key: bool) -> Option<bool> {
        if key == self.key {
            return None;
        }
        self.key = key;
        if key {
            self.state = EgState::Damp;
        }
        Some(key)
    }

    /// One sample of the envelope at the global counter: the state's transition, then, if `run`
    /// (the test register's bit 3 clear), its update.
    pub fn clock_envelope(&mut self, env: &Envelope, counter: u16, run: bool) {
        let releasing = env.releases && !self.key;
        if !releasing {
            match self.state {
                EgState::Damp if self.muted() => {
                    self.phase = 0;
                    if env.ar == 15 {
                        self.level = 0;
                        self.state = EgState::Decay;
                    } else {
                        self.state = EgState::Attack;
                    }
                }
                EgState::Attack if self.level == 0 => self.state = EgState::Decay,
                _ => {}
            }
            if self.state == EgState::Decay && self.level >> 3 == env.sl {
                self.state = EgState::Sustain;
            }
        }
        if !run {
            return;
        }
        let decay = |r: u8| rate(r, env.rks);
        let r = if releasing {
            decay(env.release_rate())
        } else {
            match self.state {
                EgState::Attack => {
                    if env.ar != 0 && env.ar != 15 {
                        self.level = attack_step(self.level, rate(env.ar, env.rks), counter);
                    }
                    return;
                }
                EgState::Damp => decay(12),
                EgState::Decay => decay(env.dr),
                EgState::Sustain if env.sustained => 0,
                EgState::Sustain => decay(env.rr),
            }
        };
        self.level = (self.level + decay_increment(r, counter)).min(MAX_LEVEL);
    }

    /// A new output: a modulator's previous one moves to `prev`.
    pub fn push(&mut self, out: i16) {
        self.prev = self.out;
        self.out = out;
    }

    pub fn save(&self, w: &mut Writer) {
        w.u32(self.phase);
        w.u8(self.level);
        w.u8(self.state.to_u8());
        w.bool(self.key);
        w.u16(self.out as u16);
        w.u16(self.prev as u16);
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.phase = r.u32();
        self.level = r.u8();
        self.state = EgState::from_u8(r.u8());
        self.key = r.bool();
        self.out = r.u16() as i16;
        self.prev = r.u16() as i16;
    }
}

/// The KSL's attenuation at 6 dB/octave for block 7, by the F-number's top 4 bits, in envelope
/// steps: the application manual's KSL table (its 3 dB/octave block-7 row: 0, 9, 12, 13.875, 15,
/// 16.125, 16.875, 17.625, 18, 18.75, 19.125, 19.5, 19.875, 20.25, 20.625, 21 dB) in 0.375 dB
/// steps, doubled. Each block below takes 16 (6 dB) off, floored at 0 (measured 2015-12-16).
const KSL_BLOCK7: [u8; 16] = [0, 48, 64, 74, 80, 86, 90, 94, 96, 100, 102, 104, 106, 108, 110, 112];

/// The KSL's attenuation in envelope steps: KSL 0 none, 1, 2 and 3 are 1.5, 3 and 6 dB/octave
/// (the YM2413's order; the other OPL chips swap 1 and 2).
pub fn ksl(ksl: u8, block: u8, fnum: u16) -> u8 {
    let t = KSL_BLOCK7[(fnum >> 5 & 15) as usize] as i32 - 16 * (7 - (block & 7) as i32);
    if ksl & 3 == 0 || t <= 0 {
        0
    } else {
        (t >> (3 - (ksl & 3))) as u8
    }
}

/// An operator's 12-bit result at the phase position `p` (10 bits, wrapping), with the half sine
/// and the total attenuation `att` (0-127): the log-sine and exponent lookups, a one's complement
/// for the negative half.
pub fn operator_result(p: i32, half_sine: bool, att: u8) -> i32 {
    let t = tables();
    let p = p as u32 & 0x3FF;
    let negative = p & 0x200 != 0;
    let quarter = (p & 0xFF) as usize;
    let log_sin =
        if negative && half_sine { 0xFFF } else { t.log_sin[if p & 0x100 != 0 { quarter ^ 0xFF } else { quarter }] };
    let level = log_sin as u32 + 16 * att.min(MAX_LEVEL) as u32;
    let mag = ((t.exp[(level & 0xFF) as usize ^ 0xFF] as i32 | 1024) << 1) >> (level >> 8).min(31);
    if negative {
        !mag
    } else {
        mag
    }
}

/// A modulator's output (−2048 to 2047): its result >> 1, or +0 muted. `p` is its phase position
/// with its feedback added.
pub fn modulator_output(p: i32, half_sine: bool, att: u8, muted: bool) -> i16 {
    if muted {
        0
    } else {
        (operator_result(p, half_sine, att) >> 1) as i16
    }
}

/// A carrier's output (−256 to 255): its result >> 4, or +0 muted. `p` is its phase position with
/// the modulation added.
pub fn carrier_output(p: i32, half_sine: bool, att: u8, muted: bool) -> i16 {
    if muted {
        0
    } else {
        (operator_result(p, half_sine, att) >> 4) as i16
    }
}

/// A modulator's feedback, in phase positions: its last two outputs summed, >> (8 − FB); none at
/// FB 0.
pub fn feedback(last: i16, before: i16, fb: u8) -> i32 {
    if fb & 7 == 0 {
        0
    } else {
        (last as i32 + before as i32) >> (8 - (fb & 7))
    }
}

/// The total attenuation (clamped to 127) of an envelope level, the KSL's, the tremolo's and the
/// operator's own (2·TL or 8·volume).
pub fn total_attenuation(eg: u8, ksl: u8, am: u8, own: u8) -> u8 {
    (eg as u32 + ksl as u32 + am as u32 + own as u32).min(MAX_LEVEL as u32) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_double_with_each_block_and_follow_the_multiple() {
        // 2015-03-16's table: MULTI 0 (½), F-number 256: $80 at block 0, doubling to $4000 at 7
        for block in 0..8 {
            assert_eq!(phase_increment(256, block, 0, 0), 0x80 << block, "block {block}");
        }
        // block 7: MULTI 1 is $8000, 2 $10000, 3 $18000, ... 8 $40000 (two samples a period)
        for (mul, step) in [(1, 0x8000), (2, 0x10000), (3, 0x18000), (4, 0x20000), (7, 0x38000), (8, 0x40000)] {
            assert_eq!(phase_increment(256, 7, mul, 0), step, "MULTI {mul}");
        }
        // the 20-bit step of the top note at MULTI 15, $EF880, loses its top bit
        assert_eq!(phase_increment(511, 7, 15, 0), 0x6F880);
    }

    #[test]
    fn small_steps_lose_the_shifted_out_bit() {
        // MULTI 0 at block 0: F-number 1 doesn't move, 2 and 3 both step by 1, 4 by 2
        assert_eq!([0, 1, 2, 3, 4, 8].map(|f| phase_increment(f, 0, 0, 0)), [0, 0, 1, 1, 2, 4]);
        // block 1 or MULTI 1 keeps it: 3 steps by 3, so an entry lasts 512 / 3 samples
        assert_eq!(phase_increment(3, 1, 0, 0), 3);
        assert_eq!(phase_increment(3, 0, 1, 0), 3);
        assert_eq!(phase_increment(3, 1, 1, 0), 6);
    }

    #[test]
    fn the_multiples_are_the_manuals_table() {
        // ½, 1, 2, ..., 9, 10, 10, 12, 12, 15, 15 in units of MULTI 1
        let x2 = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
        for mul in 0..16 {
            assert_eq!(phase_increment(0x100, 4, mul, 0), (0x100 << 4) * x2[mul as usize] / 2, "MULTI {mul}");
        }
    }

    #[test]
    fn vibrato_moves_2f_by_the_rows_of_the_f_numbers_top_bits() {
        assert_eq!((0..8).map(|s| pm_offset(0x1C0, s)).collect::<Vec<_>>(), [0, 3, 7, 3, 0, -3, -7, -3]);
        assert_eq!((0..8).map(|s| pm_offset(0x0C0, s)).collect::<Vec<_>>(), [0, 1, 3, 1, 0, -1, -3, -1]);
        assert_eq!((0..8).map(|s| pm_offset(0x040, s)).collect::<Vec<_>>(), [0, 0, 1, 0, 0, 0, -1, 0]);
        assert!((0..8).all(|s| pm_offset(0x03F, s) == 0), "below $40 there's none");
        // 2015-12-01's example: F-number $1C0, block 6, MULTI 1 steps 28672 and 28896 at the peak,
        // 1.0078: about 14 cents
        assert_eq!(phase_increment(0x1C0, 6, 1, 0), 28672);
        assert_eq!(phase_increment(0x1C0, 6, 1, pm_offset(0x1C0, 2)), 28896);
        assert_eq!(phase_increment(0x1C0, 6, 1, pm_offset(0x1C0, 6)), 28448);
        assert_eq!(phase_increment(0x1C0, 6, 1, pm_offset(0x1C0, 1)), 28768);
    }

    #[test]
    fn the_phase_wraps_at_19_bits() {
        let mut s = Slot { phase: 0x7FFF0, ..Slot::default() };
        s.step_phase(0x20);
        assert_eq!(s.phase, 0x10);
        s.step_phase(0x6F880);
        assert_eq!(s.phase10(), 0x6F890 >> 9);
    }

    #[test]
    fn the_tables_run_between_the_documented_ends() {
        let t = tables();
        assert_eq!((t.log_sin[0], t.log_sin[255]), (2137, 0));
        assert!(t.log_sin.windows(2).all(|w| w[0] >= w[1]));
        assert_eq!((t.exp[0], t.exp[255]), (0, 1018));
        assert!(t.exp.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(t.exp[128], 424, "(2^½ − 1) · 1024");
    }

    #[test]
    fn a_carrier_follows_the_sine_from_255_to_minus_256() {
        // the peak: log-sine 0, exp[255] = 1018: (2042 << 1) >> 0 >> 4 = 255
        assert_eq!(carrier_output(256, false, 0, false), 255);
        // the negative peak: !4084 >> 4 = -256
        assert_eq!(carrier_output(768, false, 0, false), -256);
        // phase 0: log-sine 2137 is 8 halvings and 89/256: (exp[166] = 581 | 1024) << 1 >> 8 = 12,
        // >> 4 = +0; at 512 its one's complement is -0 (-1)
        assert_eq!(carrier_output(0, false, 0, false), 0);
        assert_eq!(carrier_output(512, false, 0, false), -1);
        // each volume step (8 levels, 128 of log) is 3 dB: the peaks 255, 180, 127, 90, ... of
        // 2015-04-09
        let peaks: Vec<i16> = (0..16).map(|v| carrier_output(256, false, 8 * v, false)).collect();
        assert_eq!(peaks, [255, 180, 127, 90, 63, 45, 31, 22, 15, 11, 7, 5, 3, 2, 1, 1]);
        // the half sine: the negative half is -0
        assert_eq!(carrier_output(768, true, 0, false), -1);
        assert_eq!(carrier_output(256, true, 0, false), 255);
        // muted: +0
        assert_eq!(carrier_output(256, false, 0, true), 0);
        // the attenuation is clamped to 127
        assert_eq!(operator_result(256, false, 200), operator_result(256, false, 127));
    }

    #[test]
    fn a_modulator_keeps_11_bits() {
        assert_eq!(modulator_output(256, false, 0, false), 2042);
        assert_eq!(modulator_output(768, false, 0, false), -2043);
        assert_eq!(modulator_output(512, true, 0, false), -1, "the half sine's -0");
        assert_eq!(modulator_output(256, false, 0, true), 0);
        // TL 1 is 2 levels, 32 of log: exp[255 − 32] = 849, ((849 | 1024) << 1) >> 1 = 1873
        assert_eq!(modulator_output(256, false, 2, false), 1873);
    }

    #[test]
    fn feedback_halves_with_each_step_down() {
        assert_eq!(feedback(2042, 2042, 0), 0);
        assert_eq!(feedback(2042, 2042, 7), 2042, "4π: two turns of 1024");
        assert_eq!([6, 5, 4, 3, 2, 1].map(|fb| feedback(2042, 2042, fb)), [1021, 510, 255, 127, 63, 31]);
        assert_eq!(feedback(-2043, -2043, 7), -2043);
    }

    #[test]
    fn the_ksl_matches_the_manuals_table() {
        // 2015-12-16's tables in envelope steps: KSL 3 (6 dB/octave), 2 (3) and 1 (1.5)
        assert_eq!((0..16).map(|f| ksl(3, 7, f << 5)).collect::<Vec<_>>(), KSL_BLOCK7);
        assert_eq!(
            (0..16).map(|f| ksl(3, 4, f << 5)).collect::<Vec<_>>(),
            [0, 0, 16, 26, 32, 38, 42, 46, 48, 52, 54, 56, 58, 60, 62, 64]
        );
        assert_eq!(
            (0..16).map(|f| ksl(2, 3, f << 5)).collect::<Vec<_>>(),
            [0, 0, 0, 5, 8, 11, 13, 15, 16, 18, 19, 20, 21, 22, 23, 24]
        );
        assert_eq!(
            (0..16).map(|f| ksl(1, 6, f << 5)).collect::<Vec<_>>(),
            [0, 8, 12, 14, 16, 17, 18, 19, 20, 21, 21, 22, 22, 23, 23, 24]
        );
        assert!((0..8).all(|b| (0..512).all(|f| ksl(0, b, f) == 0)));
        assert!((0..512).all(|f| ksl(3, 0, f) == 0), "block 0 has none");
    }

    #[test]
    fn the_key_scale_follows_the_manuals_table() {
        assert_eq!((0..8).map(|b| rks(false, b, 0x100)).collect::<Vec<_>>(), [0, 0, 1, 1, 2, 2, 3, 3]);
        assert_eq!((0..8).map(|b| rks(true, b, 0)).collect::<Vec<_>>(), [0, 2, 4, 6, 8, 10, 12, 14]);
        assert_eq!(rks(true, 7, 0x1FF), 15);
        // 2015-12-24's examples: 18 = 4·4 + 2 (KSR 0, block 4), 25 = 4·4 + 9 (KSR, block 4, F8)
        assert_eq!(rate(4, rks(false, 4, 0)), 18);
        assert_eq!(rate(4, rks(true, 4, 0x100)), 25);
        assert_eq!(rate(2, rks(true, 5, 0)), 18);
        assert_eq!(rate(15, 15), 63, "clamped");
        assert_eq!(rate(0, 15), 0);
    }

    /// Increments over `n` samples from counter `from`.
    fn incs(rate: u8, from: u16, n: u16) -> Vec<u8> {
        (from..from + n).map(|c| decay_increment(rate, c)).collect()
    }

    #[test]
    fn the_slow_decay_rates_update_every_power_of_2_samples() {
        // 2015-03-20: rate 4 steps every 8192 samples; 14 (pattern 2) waits 2048, 1024, 1024; 19
        // (pattern 3) 1024 then six of 512
        let at = |rate: u8, n: u32| (0..n).filter(|&c| decay_increment(rate, c as u16) != 0).collect::<Vec<_>>();
        assert_eq!(at(4, 32768), [4096, 12288, 20480, 28672]);
        assert_eq!(at(14, 8192), [1024, 2048, 3072, 5120, 6144, 7168]);
        assert_eq!(at(19, 4608), [512, 1024, 1536, 2048, 2560, 3072, 3584]);
        assert!((0..4).all(|r| at(r, 32768).is_empty()), "rates 0-3 never move");
        // rates 48-51: 12-0 is 4 4 4 4, 12-1 4 4 4 2 2 (five steps in 16 samples)
        assert_eq!(incs(48, 0, 16).iter().sum::<u8>(), 4);
        assert_eq!(incs(49, 0, 16).iter().sum::<u8>(), 5);
        assert_eq!(incs(50, 0, 16).iter().sum::<u8>(), 6);
        assert_eq!(incs(51, 0, 16).iter().sum::<u8>(), 7);
    }

    #[test]
    fn the_fast_decay_rates_boost_in_quarters_of_16_samples() {
        // 2017-01-26 §3: steps per 16 samples. 13-0: 8; 13-1: 10 (2 2 2 2 2 2 1 1 1 1); 13-2: 12;
        // 13-3: 14; 14-0: 16; 14-1: 20 (four of 0.5); 14-2: 24; 14-3: 28; 15-x: 32
        let sums: Vec<u8> = (52..64).map(|r| incs(r, 0, 16).iter().sum()).collect();
        assert_eq!(sums, [8, 10, 12, 14, 16, 20, 24, 28, 32, 32, 32, 32]);
        // 13-1's boost is one run of 4 samples a step each
        assert_eq!(incs(53, 0, 16), [0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 0, 1, 0, 1]);
        assert_eq!(incs(58, 0, 16), [1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 2, 2, 2, 2]);
    }

    /// A slot run sample by sample: the key, the envelope at the global counter (counting from 0),
    /// one sample at a time.
    struct Run {
        slot: Slot,
        env: Envelope,
        counter: u16,
    }

    impl Run {
        fn new(env: Envelope) -> Run {
            Run { slot: Slot::default(), env, counter: 0 }
        }

        fn sample(&mut self, key: bool) {
            self.slot.clock_key(key);
            self.slot.clock_envelope(&self.env, self.counter, true);
            self.counter = self.counter.wrapping_add(1);
        }

        /// Samples with the key until `done`, up to `max`: how many.
        fn until(&mut self, key: bool, max: u32, done: impl Fn(&Slot) -> bool) -> Option<u32> {
            (1..=max).find(|_| {
                self.sample(key);
                done(&self.slot)
            })
        }

        /// The levels of the next `n` samples.
        fn levels(&mut self, key: bool, n: usize) -> Vec<u8> {
            (0..n)
                .map(|_| {
                    self.sample(key);
                    self.slot.level
                })
                .collect()
        }
    }

    fn env(ar: u8, dr: u8, sl: u8, rr: u8) -> Envelope {
        Envelope { ar, dr, sl, rr, rks: 0, sustained: true, sus: false, releases: true }
    }

    #[test]
    fn attack_rate_12_runs_the_f4_curve_every_sample() {
        // 2017-01-26: from 127, x − (x >> 4) − 1 each sample: 127 119 111 104 97 90 84 78 73 68 63
        // 59 55 51 47 44 41 38 35 32 29 27 25 23 21 19 17 15 14 13 ... 1 0: 42 samples, the damp
        // ending in the key on's sample (the level is already 127)
        let mut r = Run::new(env(12, 0, 0, 0));
        let levels = r.levels(true, 16);
        assert_eq!(levels, [119, 111, 104, 97, 90, 84, 78, 73, 68, 63, 59, 55, 51, 47, 44, 41]);
        assert_eq!(r.slot.state, EgState::Attack);
        let mut r = Run::new(env(12, 0, 0, 0));
        assert_eq!(r.until(true, 1000, |s| s.level == 0), Some(42));
        r.sample(true);
        assert_eq!(r.slot.state, EgState::Sustain, "decay then at once sustain, SL 0");
    }

    #[test]
    fn slow_attacks_move_in_runs_of_4_samples() {
        // AR 10 (rate 40): the counter's bits 2-0 below 4 are the updates and every other 8 of
        // them updates (pattern 0, 1, 0, 1): 4 steps of the curve every 16 samples
        let mut r = Run::new(env(10, 0, 0, 0));
        assert_eq!(r.levels(true, 16), [127, 127, 127, 127, 127, 127, 127, 127, 119, 111, 104, 97, 97, 97, 97, 97]);
        let mut r = Run::new(env(10, 0, 0, 0));
        r.counter = 8;
        assert_eq!(r.levels(true, 16), [119, 111, 104, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97, 97]);
        assert_eq!(r.levels(true, 4), [90, 84, 78, 73]);
        // the whole attack: 11 runs of 4 (the last one ends early at 0), 16 samples apart
        let mut r = Run::new(env(10, 0, 0, 0));
        r.counter = 8;
        assert_eq!(r.until(true, 10_000, |s| s.level == 0), Some(10 * 16 + 2));
    }

    #[test]
    fn ar_0_and_15_hold_an_attack_and_15_is_instant_from_the_damp() {
        let mut r = Run::new(env(15, 0, 0, 0));
        r.slot.phase = 0x1234;
        r.sample(true);
        assert_eq!((r.slot.level, r.slot.state, r.slot.phase), (0, EgState::Sustain, 0), "the phase reset too");
        let mut r = Run::new(env(0, 0, 0, 0));
        assert_eq!(r.levels(true, 100), [127; 100]);
        assert_eq!(r.slot.state, EgState::Attack);
        let mut r = Run::new(env(12, 0, 0, 0));
        r.levels(true, 5);
        r.env.ar = 15;
        let held = r.slot.level;
        assert_eq!(r.levels(true, 20), [held; 20], "15 mid-attack holds it");
    }

    #[test]
    fn the_damp_falls_at_rate_12_to_124_then_attacks() {
        // from 0: rate 48 adds 1 every 4 samples (the counter's even values, pattern 0, 1, 0, 1):
        // 124 steps, about 496 samples, 10 ms
        let mut r = Run::new(env(15, 0, 0, 15));
        r.sample(true);
        assert_eq!(r.slot.level, 0);
        r.sample(false);
        r.slot.level = 0;
        r.counter = 0;
        r.slot.clock_key(true);
        assert_eq!(r.slot.state, EgState::Damp);
        r.slot.phase = 0x4000;
        r.env.ar = 12;
        let n = r.until(true, 1000, |s| s.state == EgState::Attack).unwrap();
        // the steps come at the counter's values 2 mod 4: the 124th at 494, the attack at 495
        assert_eq!(n, 496);
        assert_eq!((r.slot.phase, r.slot.level), (0, 116), "the phase reset; one f4 step from 124");
    }

    #[test]
    fn decay_stops_at_the_sustain_level_and_a_percussive_one_goes_on_at_rr() {
        // DR 13 (rate 52): a step at every odd counter, to SL 2 = 16
        let mut r = Run::new(env(15, 13, 2, 4));
        r.sample(true);
        assert_eq!((r.slot.level, r.slot.state), (0, EgState::Decay));
        assert_eq!(r.until(true, 100, |s| s.level == 16), Some(31));
        r.sample(true);
        assert_eq!(r.slot.state, EgState::Sustain);
        assert_eq!(r.levels(true, 50), [16; 50], "a sustained tone holds");
        // percussive: the sustain decays at RR (4: rate 16, a step every 1024 samples)
        r.env.sustained = false;
        let n = r.until(true, 5000, |s| s.level == 17).unwrap();
        assert!(n <= 1024, "{n}");
        assert_eq!(r.until(true, 5000, |s| s.level == 18), Some(1024));
    }

    #[test]
    fn the_sustain_check_ignores_the_low_3_bits() {
        // 2015-12-31 b3: a decay reaching 9 at SL 1 sticks at 9
        let mut r = Run::new(env(15, 15, 1, 0));
        r.sample(true);
        r.slot.level = 7;
        r.slot.state = EgState::Decay;
        r.counter = 0x10; // rate 60: 2 a sample
        r.sample(true);
        assert_eq!(r.slot.level, 9);
        r.sample(true);
        assert_eq!((r.slot.level, r.slot.state), (9, EgState::Sustain));
    }

    #[test]
    fn the_release_rate_follows_the_sustain_bit_and_the_eg_type() {
        let e = |sustained, sus| Envelope { sustained, sus, ..env(15, 0, 0, 9) };
        assert_eq!(e(true, false).release_rate(), 9);
        assert_eq!(e(false, false).release_rate(), 7);
        assert_eq!(e(true, true).release_rate(), 5);
        assert_eq!(e(false, true).release_rate(), 5);
        // RR 15 (rate 60): 2 a sample from 0 to 127 in 64 samples
        let mut r = Run::new(env(15, 0, 0, 15));
        r.sample(true);
        assert_eq!(r.slot.eg_phase(&r.env), EgPhase::Sustain);
        assert_eq!(r.until(false, 100, |s| s.level == MAX_LEVEL), Some(64));
        assert_eq!(r.slot.eg_phase(&r.env), EgPhase::Release);
        assert!(r.slot.muted());
    }

    #[test]
    fn a_modulator_ignores_the_key_going_off() {
        let mut r = Run::new(Envelope { releases: false, ..env(15, 0, 3, 15) });
        r.sample(true);
        assert_eq!(r.levels(false, 50), [0; 50]);
        assert_eq!(r.slot.eg_phase(&r.env), EgPhase::Decay);
        // a key on again damps it
        r.sample(true);
        assert_eq!(r.slot.state, EgState::Damp);
    }

    #[test]
    fn a_slot_saves_and_restores() {
        let s = Slot { phase: 0x5ABCD, level: 77, state: EgState::Attack, key: true, out: -2043, prev: 1500 };
        let mut w = Writer::new();
        s.save(&mut w);
        let mut t = Slot::default();
        let mut r = Reader::new(&w.buf);
        t.restore(&mut r);
        assert!(r.done());
        assert_eq!(s, t);
    }
}
