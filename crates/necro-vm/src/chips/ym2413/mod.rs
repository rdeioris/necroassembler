//! The YM2413 (OPLL), synthesised slot by slot: its registers, its instruments, and its 18
//! operator slots stepping one at a time. Written from Yamaha's YM2413 application manual and the
//! public findings on the chip (Wouter Vermaelen's measurements, SMS Power, "YM2413 Reverse
//! Engineering Notes", 2015-2018, github.com/andete/ym2413; the instrument ROM Nuke.YKT read out of
//! the chip, [`patches`]). No emulator's code is used.
//!
//! The chip takes the Z80's clock (3.579545 MHz on the Master System) and [`Ym2413::tick`] is
//! called once per Z80 T-state. Every 4 ticks the pipeline runs one of the 18 operator slots, so a
//! sample takes [`SAMPLE_TICKS`] = 72 ticks (49.7 kHz). The slots run in the chip's order
//! ([`Ym2413::slot_order`]): the modulators of channels 1-3, their carriers, the modulators of
//! channels 4-6, their carriers, then the same for 7-9 (Vermaelen, rhythm.md, 2018: "mod0 mod1
//! mod2 car0 car1 car2 mod3 ..."). Each slot reads the registers as they are when it runs, so a
//! write mid-sample changes only the slots after it.
//!
//! # Registers
//!
//! An address write selects a register, a data write sets it (on the Master System ports $F0 and
//! $F1). The manual asks for 12 cycles after an address write and 84 after a data write before the
//! next write; the chip takes the write anyway (the registers are rotating shift registers and the
//! value lands when its place comes round, Vermaelen 2015-12-16), so the waits are not enforced, but
//! [`Ym2413::write_addr`] and [`Ym2413::write_data`] say when a write came sooner, for the lanes.
//! ESTIMATE: every write takes effect at once (not up to a sample later, when its place in the
//! shift register comes round).
//!
//! - $00-$07: the user instrument, as a patch's eight bytes ([`patches`]).
//! - $0E: bit 5 rhythm mode, bits 4-0 the keys of the bass drum, snare, tom, top cymbal and hi-hat.
//! - $0F: the test register.
//! - $10-$18: channels 1-9's F-number bits 7-0.
//! - $20-$28: bit 5 sustain, bit 4 key, bits 3-1 block, bit 0 F-number bit 8.
//! - $30-$38: bits 7-4 the instrument (0 the user one, 1-15 the ROM's), bits 3-0 the volume
//!   (3 dB a step, 0 loudest).
//!
//! $19-$1F, $29-$2F and $39-$3F are the registers 9 below them (Vermaelen 2015-12-16: "R#19 is an
//! alias for R#10"); the others are ignored.
//!
//! # A slot
//!
//! As the pipeline passes a slot ([`slot`] has the details and their sources), its operator
//! latches its key (an edge to on starts the damp; the key edges of the sample in progress are
//! kept, [`Ym2413::key_edges`]), its envelope makes its transition and its update, it computes its
//! output from its phase as it stands (a modulator with its feedback, a carrier with its
//! modulator's output of the sample before) and the total attenuation now, and its phase advances
//! by a sample's step. A carrier's output goes to the DAC for its slot's 4 ticks; a modulator's
//! slot outputs +0. [`Ym2413::output`] is the sum of the 18 slots' DAC values over the last
//! sample, the chip's time-multiplexed output: divided by 18 it is the sample's average level.
//! ESTIMATE: that a modulator's slot gives the DAC +0 (the notes show no output there, rhythm.md's
//! table), and that a carrier's output reaches the DAC in its own slot (a pipeline delay would
//! shift every output alike).
//!
//! # The LFO
//!
//! - Tremolo: a position stepping every 64 samples through 210 steps (13,440 samples, 3.7 Hz,
//!   2015-11-28), whose level ([`am_level`]) is half of an up-down count from 0 to 26 and back
//!   (0 held 7 steps, 1-25 4 steps each way, 26 held 3), the low bit dropped: 14 levels, 0 held 15
//!   steps, 1-12 8 steps, 13 held 3 ("top 960, middle 512, bottom 192 samples" measured). It adds
//!   to an operator's attenuation with its AM bit: 13 steps of 0.375 dB, 4.875 dB at the most.
//! - Vibrato: a 13-bit count of samples, whose top 3 bits are the vibrato's position
//!   ([`slot::pm_offset`]), 8 positions of 1024 samples.
//!
//! ESTIMATE: both start at 0 at power on, the tremolo at the start of its 0 level's hold (the
//! measurements can't place the LFO against a key on).
//!
//! # Rhythm
//!
//! With $0E bit 5 channels 7-9 play the rhythm patches ([`patches::RHYTHM`]) as five sounds
//! (the manual; Vermaelen, rhythm.md, 2018, and the noise note results/lfsr/lfsr.txt with its 2020
//! update):
//!
//! | sound | slot | operator | key | volume |
//! |---|---|---|---|---|
//! | bass drum (BD) | 15 | channel 7's modulator and carrier, a normal 2-operator voice | $0E bit 4 | $36 bits 3-0 |
//! | hi-hat (HH) | 13 | channel 8's modulator | $0E bit 0 | $37 bits 7-4 |
//! | snare drum (SD) | 16 | channel 8's carrier | $0E bit 3 | $37 bits 3-0 |
//! | tom-tom (TOM) | 14 | channel 9's modulator | $0E bit 2 | $38 bits 7-4 |
//! | top cymbal (TCY) | 17 | channel 9's carrier | $0E bit 1 | $38 bits 3-0 |
//!
//! A sound's key is its $0E bit or its channel's $20 key bit ("as-if the corresponding bits are
//! OR'ed together"). The four single-operator sounds act as carriers: their volume × 8 is their
//! attenuation and their output is a carrier's, at a phase position made from phase bits of
//! channel 8's modulator (`m`, the hi-hat's) and channel 9's carrier (`c`, the top cymbal's),
//! bits of their 10-bit positions, and the noise bit `n`:
//!
//! - `r = (m2 ^ m7) | (m3 ^ c5) | (c3 ^ c5)`;
//! - HH: `r << 9 | (r ^ n ? $D0 : $34)`;
//! - SD: `m8 << 9 | (m8 ^ n) << 8` (+0, +max, −max or −0);
//! - TCY: `r << 9 | $100` (±max);
//! - TOM: its own phase, unmodulated.
//!
//! The noise is a 23-bit LFSR of the polynomial x^23 + x^9 + 1, stepping once a slot (18 times a
//! sample): the hi-hat (slot 13) reads its bit 0, and the snare (slot 16) the bit 3 steps later.
//!
//! Each rhythm sound reaches the DAC twice a sample (the manual: "the same percussion sounds are
//! output twice"); rhythm.md's table places them: HH, TOM and BD again in slots 0-2 of the next
//! sample and SD and TCY in slots 6-7, the value repeated, not recomputed; slots 8 and 12 output
//! +0. So a rhythm sound counts twice in [`Ym2413::output`], 6 dB above a melodic channel.
//!
//! ESTIMATE: which `r` of the 16 the measurements allow (this one makes HH and TCY match the
//! published die-derived formula); the snare's `m8` from the hi-hat's phase (the notes left open
//! whether it is channel 8's modulator's or carrier's); the noise read before the slot's step; the
//! LFSR's power-on value (1: the notes don't know it, only that it isn't 0); the bass drum's
//! modulator not releasing at key off (it is a modulator), the hi-hat and tom releasing (they act
//! as carriers); the repeated outputs in the next sample's early slots being whatever those slots
//! last computed, also just after rhythm mode is switched off; and what happens to the sounds when
//! rhythm mode is switched (nothing here: the slots carry on with the patches the mode gives).
//!
//! # The test register ($0F)
//!
//! From the findings published for the VRC VII's identical register (Silicon Pr0n, the YM2413
//! section) and the MSX tests that confirmed them on a YM2413 (openMSX issue 581):
//!
//! - bit 0: the envelope's output is 0 (loudest); the envelope still runs and still mutes;
//! - bit 1: the tremolo and vibrato counts are reset and held at 0;
//! - bit 2: the phase is reset before each step, so it holds the step itself (how the 4-bit PCM
//!   trick plays through an F-number);
//! - bit 3: the envelope doesn't step.
//!
//! Not implemented: the VRC VII's external envelope clock and LFO dividers bypassed with bit 3
//! (not seen on a YM2413), bits 4-7 (no documented effect), and bit 1's effect on the noise.
//! ESTIMATE: bit 1 takes hold at the sample's end, bit 2 at the slot's step.
//!
//! # Output
//!
//! [`Ym2413::output`] is the last sample's sum of the 18 slots' DAC values (−256 to 255 each, the
//! 9-bit DAC's levels with −0 as −1): 18 times its average level, at most ±4608. [`Ym2413::output_parts`]
//! splits it into the melody and the rhythm (the chip's MO and RO pins). [`Ym2413::take_sample`] is
//! the DAC's average over the ticks since the last take, on the same scale (each slot's value held
//! for its 4 ticks), for a mixer whose samples aren't aligned with the chip's.
pub mod patches;
pub mod slot;

use crate::{Component, Reader, Writer};
use patches::Operator;
use slot::{EgPhase, Envelope, Slot};

/// Z80 ticks per slot.
pub const SLOT_TICKS: u8 = 4;
/// Operator slots per sample.
pub const SLOTS: u8 = 18;
/// Z80 ticks per sample.
pub const SAMPLE_TICKS: u32 = SLOT_TICKS as u32 * SLOTS as u32;
/// Ticks the manual asks for after an address write, and after a data write.
pub const ADDR_WAIT: u16 = 12;
pub const DATA_WAIT: u16 = 84;
/// The tremolo's steps, and the samples per step.
pub const AM_STEPS: u8 = 210;
pub const AM_DIVIDER: u8 = 64;

/// The tremolo's level (0-13, in envelope steps of 0.375 dB) at position `pos` (0-209): half of
/// an up-down count, 0 for 7 steps, 1 to 25 for 4 steps each, 26 for 3, 25 down to 1 for 4 each.
pub fn am_level(pos: u8) -> u8 {
    let p = pos as i32 % AM_STEPS as i32;
    let count = match p {
        0..=6 => 0,
        7..=106 => 1 + (p - 7) / 4,
        107..=109 => 26,
        _ => 25 - (p - 110) / 4,
    };
    (count >> 1) as u8
}

/// The 9 channels' bits in the key edges (bit n channel n + 1).
pub const KEY_CHANNELS: u16 = 0x1FF;

/// The rhythm sounds in the order of $0E's bits 4 to 0; in the key edges, bits 9-13 in this order.
pub const RHYTHM_NAMES: [&str; 5] = ["BD", "SD", "TOM", "TCY", "HH"];

/// The rhythm channels' names in rhythm mode (channels 7-9).
pub const RHYTHM_CHANNELS: [&str; 3] = ["bass drum", "hi-hat / snare drum", "tom-tom / top cymbal"];

/// The noise LFSR's power-on value (ESTIMATE: not documented, only that it isn't 0).
pub const NOISE_START: u32 = 1;

/// One step of the noise: the 23-bit LFSR of x^23 + x^9 + 1, shifting right, its new bit 22 the
/// XOR of bits 0 and 14.
pub fn noise_step(n: u32) -> u32 {
    let bit = (n ^ n >> 14) & 1;
    (n >> 1 | bit << 22) & 0x7F_FFFF
}

/// The rhythm sound (an index into [`RHYTHM_NAMES`]) a slot plays in rhythm mode: BD is channel
/// 7's carrier (its modulator is BD's too, no sound of its own), HH channel 8's modulator, SD its
/// carrier, TOM channel 9's modulator, TCY its carrier.
pub fn rhythm_sound(ch: usize, car: bool) -> Option<usize> {
    match (ch, car) {
        (6, true) => Some(0),
        (7, false) => Some(4),
        (7, true) => Some(1),
        (8, false) => Some(2),
        (8, true) => Some(3),
        _ => None,
    }
}

/// The slots that output a rhythm sound again, and the operator (channel × 2 + carrier) whose
/// last output they repeat: HH, TOM and BD in slots 0-2, SD and TCY in 6-7.
fn repeat_of(slot: u8) -> Option<usize> {
    match slot {
        0 => Some(7 * 2),
        1 => Some(8 * 2),
        2 => Some(6 * 2 + 1),
        6 => Some(7 * 2 + 1),
        7 => Some(8 * 2 + 1),
        _ => None,
    }
}

/// One operator's state, for the debugger.
#[derive(Clone, Debug, PartialEq)]
pub struct OperatorInfo {
    /// The envelope's phase.
    pub phase: EgPhase,
    /// The envelope's level, 0 loudest to 127.
    pub level: u8,
    /// The total attenuation now (0-127, 0.375 dB a step).
    pub attenuation: u8,
    /// The phase's position in the sine (0-1023).
    pub position: u16,
}

/// One channel's state, for the debugger.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelInfo {
    pub instrument: u8,
    pub name: &'static str,
    pub volume: u8,
    pub fnum: u16,
    pub block: u8,
    pub key: bool,
    pub sustain: bool,
    /// The modulator and the carrier.
    pub ops: [OperatorInfo; 2],
}

/// The frequency in Hz of a 9-bit F-number at a block with MULTI 1, for a chip clock in Hz: a step
/// of `F << block` per sample of the 2^19-step phase, a sample every 72 clocks.
pub fn hz(fnum: u16, block: u8, clock: f64) -> f64 {
    (fnum as f64) * (1u32 << block) as f64 * clock / 72.0 / (1u32 << 19) as f64
}

/// The equal-tempered note nearest a frequency (A4 = 440 Hz), as "A4" or "C#5"; empty at 0 Hz.
pub fn note_name(hz: f64) -> String {
    if hz <= 0.0 {
        return String::new();
    }
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let n = (12.0 * (hz / 440.0).log2()).round() as i32 + 57; // semitones above C0
    format!("{}{}", NAMES[n.rem_euclid(12) as usize], n.div_euclid(12))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ym2413 {
    /// The register selected last.
    pub addr: u8,
    /// The registers $00-$3F (the aliases folded onto the registers they name).
    pub regs: [u8; 0x40],
    /// Ticks into the current slot (0-3).
    prescale: u8,
    /// The slot the pipeline runs next (0-17).
    pub slot: u8,
    /// The global counter: once a sample, at its end. The envelope reads it.
    pub counter: u16,
    /// The operator slots, by channel × 2 + (0 modulator, 1 carrier).
    pub slots: [Slot; 18],
    /// Ticks since the last write (saturating), and whether it was a data write.
    since_write: u16,
    last_data: bool,
    /// The tremolo's position (0-209) and the samples towards its next step (0-63).
    pub am_pos: u8,
    am_div: u8,
    /// The vibrato's 13-bit count of samples.
    pub vib: u16,
    /// The key edges of the sample in progress: keyed on, keyed off ([`Ym2413::key_edges`]).
    key_on_edges: u16,
    key_off_edges: u16,
    /// Each channel's last carrier output.
    ch_out: [i16; 9],
    /// The DAC values of the sample in progress, summed (the melody, the rhythm), and the last
    /// sample's sums.
    acc: [i32; 2],
    out: [i32; 2],
    /// The noise LFSR, 23 bits.
    pub noise: u32,
    /// The DAC's value now, and its values summed over the ticks since the last take, with the
    /// ticks counted.
    dac: i16,
    tick_sum: i64,
    tick_count: u32,
}

impl Default for Ym2413 {
    fn default() -> Ym2413 {
        Ym2413 {
            addr: 0,
            regs: [0; 0x40],
            prescale: 0,
            slot: 0,
            counter: 0,
            slots: [Slot::default(); 18],
            since_write: u16::MAX,
            last_data: false,
            am_pos: 0,
            am_div: 0,
            vib: 0,
            key_on_edges: 0,
            key_off_edges: 0,
            ch_out: [0; 9],
            acc: [0; 2],
            out: [0; 2],
            noise: NOISE_START,
            dac: 0,
            tick_sum: 0,
            tick_count: 0,
        }
    }
}

impl Ym2413 {
    /// The register an address names: $19-$1F, $29-$2F and $39-$3F are the ones 9 below; None
    /// for the addresses that are no register.
    pub fn register(addr: u8) -> Option<u8> {
        match addr {
            0x00..=0x07 | 0x0E | 0x0F => Some(addr),
            0x10..=0x3F => Some(if addr & 15 > 8 { addr - 9 } else { addr }),
            _ => None,
        }
    }

    /// Whether a write now comes sooner than the manual's wait after the last one.
    fn too_soon(&self) -> bool {
        self.since_write < if self.last_data { DATA_WAIT } else { ADDR_WAIT }
    }

    /// An address write: the register the next data writes set. True if it came sooner than the
    /// manual asks after the last write.
    pub fn write_addr(&mut self, v: u8) -> bool {
        let soon = self.too_soon();
        self.addr = v;
        self.since_write = 0;
        self.last_data = false;
        soon
    }

    /// A data write to the selected register. True if it came sooner than the manual asks.
    pub fn write_data(&mut self, v: u8) -> bool {
        let soon = self.too_soon();
        if let Some(r) = Self::register(self.addr) {
            self.regs[r as usize] = v;
        }
        self.since_write = 0;
        self.last_data = true;
        soon
    }

    /// The channel (0-8) and operator (false the modulator, true the carrier) slot `slot` (0-17)
    /// runs: in each third of the sample, the three channels' modulators, then their carriers.
    pub fn slot_order(slot: u8) -> (usize, bool) {
        let (third, i) = (slot as usize / 6, slot as usize % 6);
        (third * 3 + i % 3, i >= 3)
    }

    /// Channel `ch`'s (0-8) 9-bit F-number.
    pub fn fnum(&self, ch: usize) -> u16 {
        self.regs[0x10 + ch] as u16 | ((self.regs[0x20 + ch] & 1) as u16) << 8
    }

    /// Channel `ch`'s block.
    pub fn block(&self, ch: usize) -> u8 {
        self.regs[0x20 + ch] >> 1 & 7
    }

    /// Channel `ch`'s key bit ($20 bit 4).
    pub fn key_bit(&self, ch: usize) -> bool {
        self.regs[0x20 + ch] & 0x10 != 0
    }

    /// Channel `ch`'s sustain bit ($20 bit 5).
    pub fn sustain(&self, ch: usize) -> bool {
        self.regs[0x20 + ch] & 0x20 != 0
    }

    /// Channel `ch`'s instrument (0 the user one).
    pub fn instrument(&self, ch: usize) -> u8 {
        self.regs[0x30 + ch] >> 4
    }

    /// Channel `ch`'s volume (0 loudest, 3 dB a step).
    pub fn volume(&self, ch: usize) -> u8 {
        self.regs[0x30 + ch] & 15
    }

    /// The user instrument's eight bytes.
    pub fn user_patch(&self) -> [u8; 8] {
        self.regs[..8].try_into().unwrap()
    }

    /// Whether rhythm mode is on ($0E bit 5).
    pub fn rhythm(&self) -> bool {
        self.regs[0x0E] & 0x20 != 0
    }

    /// Whether channel `ch` (0-8) plays rhythm sounds now: channels 7-9 in rhythm mode.
    pub fn is_rhythm(&self, ch: usize) -> bool {
        ch >= 6 && self.rhythm()
    }

    /// The key channel `ch`'s operator latches: its channel's key bit, or in rhythm mode also its
    /// sound's $0E bit (BD's for both of channel 7's operators).
    pub fn slot_key(&self, ch: usize, car: bool) -> bool {
        if !self.is_rhythm(ch) {
            return self.key_bit(ch);
        }
        let sound = if ch == 6 { 0 } else { rhythm_sound(ch, car).unwrap() };
        self.key_bit(ch) || self.regs[0x0E] >> (4 - sound) & 1 != 0
    }

    /// The patch channel `ch` plays: in rhythm mode channels 7-9 play the rhythm patches.
    pub fn patch(&self, ch: usize) -> [u8; 8] {
        if self.is_rhythm(ch) {
            return patches::RHYTHM[ch - 6];
        }
        match self.instrument(ch) {
            0 => self.user_patch(),
            i => patches::INSTRUMENTS[i as usize - 1],
        }
    }

    /// The vibrato's position (0-7): its count's top 3 bits, a step every 1024 samples.
    pub fn pm_step(&self) -> u8 {
        (self.vib >> 10 & 7) as u8
    }

    /// The tremolo's level now (0-13).
    pub fn am(&self) -> u8 {
        am_level(self.am_pos)
    }

    /// Channel `ch`'s operator (`car` the carrier) settings, from the patch it plays.
    pub fn operator(&self, ch: usize, car: bool) -> Operator {
        patches::operator(&self.patch(ch), car)
    }

    /// What channel `ch`'s operator's envelope reads now.
    pub fn envelope(&self, ch: usize, car: bool) -> Envelope {
        let op = self.operator(ch, car);
        Envelope {
            ar: op.ar,
            dr: op.dr,
            sl: op.sl,
            rr: op.rr,
            rks: slot::rks(op.ksr, self.block(ch), self.fnum(ch)),
            sustained: op.sustained,
            sus: self.sustain(ch),
            releases: car || self.is_rhythm(ch) && ch != 6,
        }
    }

    /// The operator's own attenuation: a modulator's 2·TL, a carrier's 8·volume; in rhythm mode
    /// the hi-hat and the tom take 8 × their volume nibble ($37 and $38 bits 7-4).
    fn own_attenuation(&self, ch: usize, car: bool, op: &Operator) -> u8 {
        if car {
            8 * self.volume(ch)
        } else if self.is_rhythm(ch) && ch != 6 {
            8 * (self.regs[0x30 + ch] >> 4)
        } else {
            2 * op.tl
        }
    }

    /// Channel `ch`'s operator's total attenuation now (0-127): its envelope level (0 with the test
    /// register's bit 0), its KSL's, the tremolo's with its AM bit, and its own.
    pub fn attenuation(&self, ch: usize, car: bool) -> u8 {
        let op = self.operator(ch, car);
        let eg = if self.regs[0x0F] & 1 != 0 { 0 } else { self.slots[ch * 2 + car as usize].level };
        let ksl = slot::ksl(op.ksl, self.block(ch), self.fnum(ch));
        let am = if op.am { self.am() } else { 0 };
        slot::total_attenuation(eg, ksl, am, self.own_attenuation(ch, car, &op))
    }

    /// The key edges of the sample in progress (from its first slot; after the sample's last slot,
    /// the whole sample's until the next sample's first slot runs): the channels keyed on and those
    /// keyed off, bit n channel n + 1, each seen as its carrier's slot latched the key; in rhythm
    /// mode channels 7-9 give none and bits 9-13 are BD, SD, TOM, TCY and HH, seen at their slots.
    pub fn key_edges(&self) -> (u16, u16) {
        (self.key_on_edges, self.key_off_edges)
    }

    /// The sum of the 18 slots' DAC values (−256 to 255 each) over the last sample: the chip's
    /// output, 18 times its average level, rhythm sounds counted twice. It changes at a sample's
    /// end.
    pub fn output(&self) -> i32 {
        self.out[0] + self.out[1]
    }

    /// [`Ym2413::output`] as the melody's and the rhythm's parts.
    pub fn output_parts(&self) -> (i32, i32) {
        (self.out[0], self.out[1])
    }

    /// The DAC's average over the ticks since the last take, × 18 (the scale of
    /// [`Ym2413::output`]); the DAC's value × 18 if no tick has run since. The sum starts again.
    pub fn take_sample(&mut self) -> i32 {
        let avg = if self.tick_count == 0 {
            self.dac as i32 * 18
        } else {
            (self.tick_sum * 18 / self.tick_count as i64) as i32
        };
        self.tick_sum = 0;
        self.tick_count = 0;
        avg
    }

    /// The noise bit now.
    pub fn noise_bit(&self) -> u32 {
        self.noise & 1
    }

    /// Channel `ch`'s last carrier output (−256 to 255).
    pub fn channel_output(&self, ch: usize) -> i16 {
        self.ch_out[ch]
    }

    /// Channel `ch`'s state for the debugger.
    pub fn channel(&self, ch: usize) -> ChannelInfo {
        let op = |car: bool| {
            let s = &self.slots[ch * 2 + car as usize];
            OperatorInfo {
                phase: s.eg_phase(&self.envelope(ch, car)),
                level: s.level,
                attenuation: self.attenuation(ch, car),
                position: s.phase10() as u16,
            }
        };
        let instrument = self.instrument(ch);
        ChannelInfo {
            instrument,
            name: if self.is_rhythm(ch) { RHYTHM_CHANNELS[ch - 6] } else { patches::NAMES[instrument as usize] },
            volume: self.volume(ch),
            fnum: self.fnum(ch),
            block: self.block(ch),
            key: self.key_bit(ch),
            sustain: self.sustain(ch),
            ops: [op(false), op(true)],
        }
    }

    /// The user instrument decoded: its modulator and carrier.
    pub fn user_instrument(&self) -> [Operator; 2] {
        let p = self.user_patch();
        [patches::operator(&p, false), patches::operator(&p, true)]
    }

    /// A data write of `v` to register `reg` (an address, aliases allowed) in words, for the FM
    /// lane: "ch3 instrument 4 (flute) volume 2", "ch1 key on, block 4, F-number 122h", "rhythm on:
    /// BD SD", ... Channels count from 1.
    pub fn describe(&self, reg: u8, v: u8) -> String {
        let Some(r) = Self::register(reg) else {
            return format!("{reg:02X}h = {v:02X}h: no register");
        };
        let ch = (r & 15) as usize;
        let rhythm = self.regs[0x0E] & 0x20 != 0;
        match r {
            0x00..=0x07 => {
                let which = if r & 1 == 0 { "modulator" } else { "carrier" };
                let what = match r {
                    0 | 1 => format!(
                        "multiple {}{}{}{}{}",
                        v & 15,
                        if v & 0x80 != 0 { ", tremolo" } else { "" },
                        if v & 0x40 != 0 { ", vibrato" } else { "" },
                        if v & 0x20 != 0 { ", sustained" } else { ", percussive" },
                        if v & 0x10 != 0 { ", KSR" } else { "" }
                    ),
                    2 => format!("KSL {}, TL {}", v >> 6, v & 0x3F),
                    3 => format!(
                        "carrier KSL {}, {}{}feedback {}",
                        v >> 6,
                        if v & 0x10 != 0 { "carrier half sine, " } else { "" },
                        if v & 0x08 != 0 { "modulator half sine, " } else { "" },
                        v & 7
                    ),
                    4 | 5 => format!("attack {}, decay {}", v >> 4, v & 15),
                    _ => format!("sustain level {}, release {}", v >> 4, v & 15),
                };
                if r == 3 {
                    format!("user instrument: {what}")
                } else {
                    format!("user {which}: {what}")
                }
            }
            0x0E => {
                let keys: Vec<&str> =
                    RHYTHM_NAMES.iter().enumerate().filter(|(i, _)| v >> (4 - i) & 1 != 0).map(|(_, n)| *n).collect();
                format!(
                    "rhythm {}{}{}",
                    if v & 0x20 != 0 { "on" } else { "off" },
                    if keys.is_empty() { "" } else { ": " },
                    keys.join(" ")
                )
            }
            0x0F => format!("test = {v:02X}h"),
            0x10..=0x18 => {
                let fnum = v as u16 | ((self.regs[0x20 + ch] & 1) as u16) << 8;
                format!("ch{} F-number {fnum:03X}h", ch + 1)
            }
            0x20..=0x28 => format!(
                "ch{} key {}, block {}, F-number {:03X}h{}",
                ch + 1,
                if v & 0x10 != 0 { "on" } else { "off" },
                v >> 1 & 7,
                self.regs[0x10 + ch] as u16 | ((v & 1) as u16) << 8,
                if v & 0x20 != 0 { ", sustain" } else { "" }
            ),
            _ if rhythm && ch == 6 => format!("BD volume {}", v & 15),
            _ if rhythm && ch == 7 => format!("HH volume {}, SD volume {}", v >> 4, v & 15),
            _ if rhythm && ch == 8 => format!("TOM volume {}, TCY volume {}", v >> 4, v & 15),
            _ => {
                format!("ch{} instrument {} ({}) volume {}", ch + 1, v >> 4, patches::NAMES[(v >> 4) as usize], v & 15)
            }
        }
    }

    /// The phase step of channel `ch`'s operator (`car` the carrier) now: its channel's frequency,
    /// its MULTI and, with its VIB bit, the vibrato.
    pub fn phase_increment(&self, ch: usize, car: bool) -> u32 {
        let op = patches::operator(&self.patch(ch), car);
        let fnum = self.fnum(ch);
        let pm = if op.vib { slot::pm_offset(fnum, self.pm_step()) } else { 0 };
        slot::phase_increment(fnum, self.block(ch), op.mul, pm)
    }

    /// The rhythm phase bits' `r`: from the hi-hat's (channel 8's modulator's) position bits 2, 3
    /// and 7 and the top cymbal's (channel 9's carrier's) bits 3 and 5.
    fn rhythm_bit(&self) -> u32 {
        let (m, c) = (self.slots[7 * 2].phase10(), self.slots[8 * 2 + 1].phase10());
        let b = |v: u32, n: u32| v >> n & 1;
        (b(m, 2) ^ b(m, 7)) | (b(m, 3) ^ b(c, 5)) | (b(c, 3) ^ b(c, 5))
    }

    /// Run pipeline slot `slot`: its operator latches its key, its envelope steps, it computes its
    /// output (a carrier's or a rhythm sound's into the DAC, with a rhythm sound repeated in the
    /// early slots), its phase advances by a sample's step, and the noise steps.
    fn step_slot(&mut self, slot: u8) {
        if slot == 0 {
            self.key_on_edges = 0;
            self.key_off_edges = 0;
        }
        let (ch, car) = Self::slot_order(slot);
        let i = ch * 2 + car as usize;
        let op = self.operator(ch, car);
        let rhythm = self.is_rhythm(ch);
        let sound = if rhythm { rhythm_sound(ch, car) } else { None };
        let edge_bit = match sound {
            Some(k) => Some(9 + k),
            None if car && !rhythm => Some(ch),
            None => None,
        };
        let key = self.slot_key(ch, car);
        match (self.slots[i].clock_key(key), edge_bit) {
            (Some(true), Some(b)) => self.key_on_edges |= 1 << b,
            (Some(false), Some(b)) => self.key_off_edges |= 1 << b,
            _ => {}
        }
        let env = self.envelope(ch, car);
        self.slots[i].clock_envelope(&env, self.counter, self.regs[0x0F] & 8 == 0);
        let att = self.attenuation(ch, car);
        let s = self.slots[i];
        let p = s.phase10() as i32;
        let n = self.noise_bit() as i32;
        let out = match (sound, car) {
            // the hi-hat, the snare, the tom and the top cymbal: carriers at their own positions
            (Some(4), _) => {
                let r = self.rhythm_bit() as i32;
                slot::carrier_output(r << 9 | if r ^ n != 0 { 0xD0 } else { 0x34 }, op.half_sine, att, s.muted())
            }
            (Some(1), _) => {
                let m8 = (self.slots[7 * 2].phase10() >> 8 & 1) as i32;
                slot::carrier_output(m8 << 9 | (m8 ^ n) << 8, op.half_sine, att, s.muted())
            }
            (Some(2), _) => slot::carrier_output(p, op.half_sine, att, s.muted()),
            (Some(3), _) => slot::carrier_output((self.rhythm_bit() as i32) << 9 | 0x100, op.half_sine, att, s.muted()),
            (_, true) => {
                let m = self.slots[ch * 2].prev as i32;
                slot::carrier_output(p + 2 * m, op.half_sine, att, s.muted())
            }
            (_, false) => {
                slot::modulator_output(p + slot::feedback(s.out, s.prev, op.fb), op.half_sine, att, s.muted())
            }
        };
        self.slots[i].push(out);
        if car && !rhythm {
            self.ch_out[ch] = out;
        }
        // the DAC: a melodic carrier, a rhythm sound, or a rhythm sound's repeat
        self.dac = 0;
        if sound.is_some() {
            self.dac = out;
            self.acc[1] += out as i32;
        } else if car && !rhythm {
            self.dac = out;
            self.acc[0] += out as i32;
        } else if let Some(r) = repeat_of(slot).filter(|_| self.rhythm()) {
            self.dac = self.slots[r].out;
            self.acc[1] += self.dac as i32;
        }
        let inc = self.phase_increment(ch, car);
        if self.regs[0x0F] & 4 != 0 {
            self.slots[i].phase = 0;
        }
        self.slots[i].step_phase(inc);
        self.noise = noise_step(self.noise);
    }

    /// A sample's end: its output is the DAC's sum, the global counter and the LFO count.
    fn end_sample(&mut self) {
        self.out = self.acc;
        self.acc = [0; 2];
        self.counter = self.counter.wrapping_add(1);
        if self.regs[0x0F] & 2 != 0 {
            // the test register's bit 1: the LFO's counts reset and held
            self.vib = 0;
            self.am_div = 0;
            self.am_pos = 0;
            return;
        }
        self.vib = (self.vib + 1) & 0x1FFF;
        self.am_div += 1;
        if self.am_div == AM_DIVIDER {
            self.am_div = 0;
            self.am_pos = (self.am_pos + 1) % AM_STEPS;
        }
    }

    /// One Z80 tick; true if it ended a sample.
    pub fn tick(&mut self) -> bool {
        self.since_write = self.since_write.saturating_add(1);
        self.prescale += 1;
        let mut ended = false;
        if self.prescale == SLOT_TICKS {
            self.prescale = 0;
            self.step_slot(self.slot);
            self.slot += 1;
            if self.slot == SLOTS {
                self.slot = 0;
                self.end_sample();
                ended = true;
            }
        }
        self.tick_sum += self.dac as i64;
        self.tick_count += 1;
        ended
    }
}

impl Component for Ym2413 {
    fn save(&self, w: &mut Writer) {
        w.u8(self.addr);
        w.bytes(&self.regs);
        w.u8(self.prescale);
        w.u8(self.slot);
        w.u16(self.counter);
        for s in &self.slots {
            s.save(w);
        }
        w.u16(self.since_write);
        w.bool(self.last_data);
        w.u8(self.am_pos);
        w.u8(self.am_div);
        w.u16(self.vib);
        w.u16(self.key_on_edges);
        w.u16(self.key_off_edges);
        for o in self.ch_out {
            w.u16(o as u16);
        }
        for v in self.acc.iter().chain(&self.out) {
            w.u32(*v as u32);
        }
        w.u32(self.noise);
        w.u16(self.dac as u16);
        w.u64(self.tick_sum as u64);
        w.u32(self.tick_count);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.addr = r.u8();
        self.regs.copy_from_slice(r.bytes());
        self.prescale = r.u8();
        self.slot = r.u8();
        self.counter = r.u16();
        for s in self.slots.iter_mut() {
            s.restore(r);
        }
        self.since_write = r.u16();
        self.last_data = r.bool();
        self.am_pos = r.u8();
        self.am_div = r.u8();
        self.vib = r.u16();
        self.key_on_edges = r.u16();
        self.key_off_edges = r.u16();
        for o in self.ch_out.iter_mut() {
            *o = r.u16() as i16;
        }
        for v in self.acc.iter_mut().chain(self.out.iter_mut()) {
            *v = r.u32() as i32;
        }
        self.noise = r.u32();
        self.dac = r.u16() as i16;
        self.tick_sum = r.u64() as i64;
        self.tick_count = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(y: &mut Ym2413, reg: u8, v: u8) {
        y.write_addr(reg);
        y.write_data(v);
    }

    fn samples(y: &mut Ym2413, n: u32) {
        for _ in 0..n * SAMPLE_TICKS {
            y.tick();
        }
    }

    #[test]
    fn the_slots_run_in_the_chips_order() {
        // rhythm.md's table: mod0 mod1 mod2 car0 car1 car2 mod3 mod4 mod5 car3 car4 car5 mod6
        // mod7 mod8 car6 car7 car8
        let order: Vec<_> = (0..SLOTS).map(Ym2413::slot_order).collect();
        assert_eq!(
            order,
            [
                (0, false),
                (1, false),
                (2, false),
                (0, true),
                (1, true),
                (2, true),
                (3, false),
                (4, false),
                (5, false),
                (3, true),
                (4, true),
                (5, true),
                (6, false),
                (7, false),
                (8, false),
                (6, true),
                (7, true),
                (8, true),
            ]
        );
    }

    #[test]
    fn a_sample_is_18_slots_of_4_ticks() {
        assert_eq!(SAMPLE_TICKS, 72);
        let mut y = Ym2413::default();
        let ends: Vec<u32> = (1..=3 * SAMPLE_TICKS).filter(|_| y.tick()).collect();
        assert_eq!(ends, [72, 144, 216]);
        assert_eq!(y.counter, 3);
        for _ in 0..4 * 5 + 2 {
            y.tick();
        }
        assert_eq!((y.slot, y.prescale), (5, 2));
    }

    #[test]
    fn the_aliases_name_the_registers_9_below() {
        assert_eq!(Ym2413::register(0x19), Some(0x10));
        assert_eq!(Ym2413::register(0x1F), Some(0x16));
        assert_eq!(Ym2413::register(0x2C), Some(0x23));
        assert_eq!(Ym2413::register(0x3F), Some(0x36));
        assert_eq!(Ym2413::register(0x38), Some(0x38));
        assert_eq!([0x08, 0x0D, 0x40, 0xFF].map(Ym2413::register), [None; 4]);
        let mut y = Ym2413::default();
        set(&mut y, 0x1A, 0x55);
        assert_eq!(y.regs[0x11], 0x55);
        set(&mut y, 0x08, 0x77);
        assert!(y.regs.iter().all(|&r| r == 0 || r == 0x55), "an address that is no register");
    }

    #[test]
    fn the_channel_registers_decode() {
        let mut y = Ym2413::default();
        set(&mut y, 0x12, 0x22);
        set(&mut y, 0x22, 0x3B); // sustain, key, block 5, F-number bit 8
        set(&mut y, 0x32, 0x4A); // instrument 4, volume 10
        assert_eq!((y.fnum(2), y.block(2), y.key_bit(2), y.sustain(2)), (0x122, 5, true, true));
        assert_eq!((y.instrument(2), y.volume(2)), (4, 10));
        assert_eq!(y.patch(2), patches::INSTRUMENTS[3]);
        set(&mut y, 0x05, 0xAB);
        assert_eq!(y.patch(0), [0, 0, 0, 0, 0, 0xAB, 0, 0], "instrument 0 is the user one");
    }

    #[test]
    fn writes_sooner_than_the_manuals_waits_are_reported() {
        let mut y = Ym2413::default();
        assert!(!y.write_addr(0x10), "the first write");
        for _ in 0..ADDR_WAIT - 1 {
            y.tick();
        }
        assert!(y.write_data(0x20), "11 ticks after the address");
        for _ in 0..DATA_WAIT {
            y.tick();
        }
        assert!(!y.write_addr(0x20), "84 after the data");
        for _ in 0..ADDR_WAIT {
            y.tick();
        }
        assert!(!y.write_data(0x10));
        assert!(y.write_addr(0x30), "at once after the data");
        assert_eq!(y.regs[0x10], 0x20, "the writes land all the same");
    }

    #[test]
    fn each_slot_advances_by_its_step_once_a_sample() {
        let mut y = Ym2413::default();
        set(&mut y, 0x00, 0x02); // the user instrument: modulator MULTI 2, carrier MULTI 1
        set(&mut y, 0x01, 0x01);
        set(&mut y, 0x13, 0x00);
        set(&mut y, 0x23, 0x0B); // block 5, F-number $100
        assert_eq!(y.fnum(3), 0x100);
        samples(&mut y, 3);
        // (F × ML) << block >> 1: MULTI 1 is 256 << 5 = 8192 a sample, MULTI 2 twice that
        assert_eq!(y.slots[3 * 2 + 1].phase, 3 * 8192);
        assert_eq!(y.slots[3 * 2].phase, 3 * 16384);
        assert_eq!(y.slots[0].phase, 0, "F-number 0 doesn't move");
        // a slot runs at its place: channel 4's carrier is slot 9, after 40 ticks
        let mut y = Ym2413 { counter: 0, ..y };
        for s in y.slots.iter_mut() {
            s.phase = 0;
        }
        for _ in 0..39 {
            y.tick();
        }
        assert_eq!(y.slots[7].phase, 0);
        y.tick();
        assert_eq!(y.slots[7].phase, 8192);
    }

    #[test]
    fn vibrato_follows_the_counter_every_1024_samples() {
        let mut y = Ym2413::default();
        set(&mut y, 0x01, 0x41); // carrier VIB, MULTI 1
        set(&mut y, 0x10, 0xC0);
        set(&mut y, 0x20, 0x0D); // block 6, F-number $1C0
        let at = |y: &mut Ym2413, count: u16| {
            y.vib = count;
            y.phase_increment(0, true)
        };
        assert_eq!(at(&mut y, 0), 28672);
        assert_eq!(at(&mut y, 1023), 28672);
        assert_eq!(at(&mut y, 1024), 28768);
        assert_eq!(at(&mut y, 2048), 28896);
        assert_eq!(at(&mut y, 6 * 1024), 28448);
        assert_eq!(at(&mut y, 8 * 1024), 28672, "a period of 8192 samples");
        assert_eq!(y.phase_increment(0, false), 28672 / 2, "the modulator has no VIB, MULTI 0");
    }

    #[test]
    fn it_saves_and_restores_mid_sample() {
        let mut y = Ym2413::default();
        set(&mut y, 0x01, 0x41);
        set(&mut y, 0x10, 0xC0);
        set(&mut y, 0x20, 0x0D);
        for _ in 0..1000 {
            y.tick();
        }
        let mut w = Writer::new();
        y.save(&mut w);
        let mut z = Ym2413::default();
        let mut r = Reader::new(&w.buf);
        z.restore(&mut r);
        assert!(r.done());
        assert_eq!(y, z);
        for _ in 0..5000 {
            y.tick();
            z.tick();
        }
        assert_eq!(y, z);
    }

    /// The user instrument as a plain sine on the carrier: the modulator never attacks (AR 0, so
    /// it stays at 127, muted), the carrier attacks at once and holds (AR 15, DR 0, SL 0,
    /// sustained), MULTI 1 for both.
    fn sine(y: &mut Ym2413) {
        set(y, 0x00, 0x01);
        set(y, 0x01, 0x21);
        set(y, 0x02, 0x00);
        set(y, 0x03, 0x00);
        set(y, 0x04, 0x00);
        set(y, 0x05, 0xF0);
        set(y, 0x06, 0x00);
        set(y, 0x07, 0x00);
    }

    /// The outputs of the next `n` samples.
    fn outputs(y: &mut Ym2413, n: usize) -> Vec<i32> {
        (0..n)
            .map(|_| {
                samples(y, 1);
                y.output()
            })
            .collect()
    }

    #[test]
    fn a_keyed_sine_gives_the_tables_values_from_the_first_sample() {
        // F-number $100, block 7, MULTI 1 (ML 2): ((256 × 2) << 7) >> 1 = 32768 a sample, 64
        // positions of the sine. The key on's sample: the carrier's damp ends at once (its level is
        // 127), AR 15 puts it at 0 and resets the phase, so it outputs position 0, then 64, 128...
        // Worked from the formulas:
        //   position 0: log-sine 2137 = 8 halvings + 89/256: exp[166] = round((2^(166/256) − 1) ·
        //     1024) = 581; ((581 | 1024) << 1) >> 8 = 12; >> 4 = 0
        //   64: log-sine round(−log2(sin(64.5π/512)) · 256) = 352 = 1 + 96/256: exp[159] = 551;
        //     (1575 << 1) >> 1 = 1575; >> 4 = 98
        //   128: 127: exp[128] = 424; 1448 << 1 = 2896; >> 4 = 181
        //   192: 29: exp[226] = 864; 1888 << 1 = 3776; >> 4 = 236
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x10, 0x00);
        set(&mut y, 0x20, 0x1F); // key on, block 7, F-number $100
        let out = outputs(&mut y, 17);
        assert_eq!(out[..3], [0, 98, 181]);
        // the whole period: the peak 255 at 256, -0 (-1) at 512, -256 at 768, and back to +0
        assert_eq!(out, [0, 98, 181, 236, 255, 235, 180, 96, -1, -99, -182, -237, -256, -236, -181, -97, 0]);
        // volume 2: 16 levels more, 6 dB: half
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x30, 0x02);
        set(&mut y, 0x20, 0x1F);
        assert_eq!(outputs(&mut y, 6), [0, 49, 90, 118, 127, 117]);
    }

    #[test]
    fn the_key_edges_are_the_carriers() {
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x22, 0x10);
        // channel 3's carrier is slot 5: its edge is there from tick 24
        for _ in 0..23 {
            y.tick();
        }
        assert_eq!(y.key_edges(), (0, 0));
        y.tick();
        assert_eq!(y.key_edges(), (1 << 2, 0));
        samples(&mut y, 1);
        assert_eq!(y.key_edges(), (0, 0), "the next sample's first slot cleared them");
        set(&mut y, 0x22, 0x00);
        let mut seen = 0;
        for _ in 0..2 * SAMPLE_TICKS {
            if y.tick() {
                seen |= y.key_edges().1;
            }
        }
        assert_eq!(seen, 1 << 2);
        assert_eq!(y.channel(2).ops[1].phase, EgPhase::Release);
        assert_eq!(y.channel(2).ops[0].phase, EgPhase::Attack, "the modulator (AR 0: held) doesn't release");
    }

    #[test]
    fn the_modulator_moves_the_carriers_phase_a_sample_late() {
        // the same sine with the modulator on: TL 0, AR 15, the same frequency
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x04, 0xF0);
        set(&mut y, 0x20, 0x1F);
        let out = outputs(&mut y, 4);
        // the key on's sample: the modulator's sample before was +0, so the carrier is unmoved
        assert_eq!(out[0], 0);
        // the next: the modulator's first output (position 0: 12 >> 1 = 6) moves the carrier by
        // twice that, 12 positions: position 76
        let expect = slot::carrier_output(64 + 2 * 6, false, 0, false) as i32;
        assert_eq!(out[1], expect);
        assert_ne!(out[1], 98, "differs from the plain sine");
        // the modulator's second output (position 64, feedback 0: 1575 >> 1 = 787) moves the third
        assert_eq!(out[2], slot::carrier_output(128 + 2 * 787, false, 0, false) as i32);
    }

    #[test]
    fn the_tremolo_counts_up_and_down_over_210_steps() {
        let levels: Vec<u8> = (0..AM_STEPS).map(am_level).collect();
        // runs: 0 for 15 (7 here and 8 at the end), 1-12 for 8 each way, 13 for 3
        let mut runs: Vec<(u8, usize)> = vec![];
        for &l in levels.iter().chain(levels.iter()) {
            match runs.last_mut() {
                Some((v, n)) if *v == l => *n += 1,
                _ => runs.push((l, 1)),
            }
        }
        let period = &runs[1..runs.len() - 1];
        let zero = period.iter().find(|(v, _)| *v == 0).unwrap().1;
        assert_eq!(zero, 15);
        assert!(period.iter().filter(|(v, _)| (1..=12).contains(v)).all(|(_, n)| *n == 8));
        assert_eq!(period.iter().find(|(v, _)| *v == 13).unwrap().1, 3);
        assert_eq!(*levels.iter().max().unwrap(), 13);
        // it steps every 64 samples
        let mut y = Ym2413::default();
        samples(&mut y, 63);
        assert_eq!(y.am_pos, 0);
        samples(&mut y, 1);
        assert_eq!(y.am_pos, 1);
        samples(&mut y, 64 * 209);
        assert_eq!(y.am_pos, 0, "13,440 samples a period");
    }

    #[test]
    fn the_attenuation_adds_the_volume_ksl_tremolo_and_level() {
        let mut y = Ym2413::default();
        set(&mut y, 0x01, 0x80); // carrier AM
        set(&mut y, 0x03, 0xC0); // carrier KSL 3
        set(&mut y, 0x02, 0x05); // modulator TL 5
        set(&mut y, 0x30, 0x03);
        set(&mut y, 0x10, 0x00);
        set(&mut y, 0x20, 0x09); // block 4, F-number $100: KSL 3 is 48 at block 4
        y.slots[1].level = 10;
        y.slots[0].level = 20;
        y.am_pos = 110; // the tremolo's top: 12
        assert_eq!(y.attenuation(0, true), 10 + 48 + 12 + 24);
        assert_eq!(y.attenuation(0, false), 20 + 10, "TL 5 is 10 levels; no KSL, no AM");
        y.slots[1].level = 100;
        assert_eq!(y.attenuation(0, true), 127, "clamped");
        set(&mut y, 0x0F, 0x01);
        assert_eq!(y.attenuation(0, true), 48 + 12 + 24, "test bit 0: the envelope at 0");
    }

    #[test]
    fn the_writes_read_as_words() {
        let mut y = Ym2413::default();
        assert_eq!(y.describe(0x32, 0x42), "ch3 instrument 4 (flute) volume 2");
        assert_eq!(y.describe(0x3B, 0x10), "ch3 instrument 1 (violin) volume 0", "an alias");
        set(&mut y, 0x10, 0x22);
        assert_eq!(y.describe(0x20, 0x39), "ch1 key on, block 4, F-number 122h, sustain");
        assert_eq!(y.describe(0x20, 0x08), "ch1 key off, block 4, F-number 022h");
        assert_eq!(y.describe(0x11, 0x80), "ch2 F-number 080h");
        assert_eq!(y.describe(0x0E, 0x30), "rhythm on: BD");
        assert_eq!(y.describe(0x0E, 0x2B), "rhythm on: SD TCY HH");
        assert_eq!(y.describe(0x0E, 0x00), "rhythm off");
        assert_eq!(y.describe(0x00, 0x61), "user modulator: multiple 1, vibrato, sustained");
        assert_eq!(y.describe(0x03, 0x4F), "user instrument: carrier KSL 1, modulator half sine, feedback 7");
        assert_eq!(y.describe(0x05, 0xF2), "user carrier: attack 15, decay 2");
        assert_eq!(y.describe(0x40, 0x00), "40h = 00h: no register");
        set(&mut y, 0x0E, 0x20);
        assert_eq!(y.describe(0x37, 0x12), "HH volume 1, SD volume 2");
    }

    #[test]
    fn the_channel_state_names_the_note() {
        let mut y = Ym2413::default();
        set(&mut y, 0x14, 0x22);
        set(&mut y, 0x24, 0x19); // key on, block 4, F-number $122
        set(&mut y, 0x34, 0x2C);
        let c = y.channel(4);
        assert_eq!((c.instrument, c.name, c.volume, c.fnum, c.block, c.key), (2, "guitar", 12, 0x122, 4, true));
        // $122 at block 4: 290 · 16 · 3579545 / 72 / 2^19 = 440.0 Hz
        let f = hz(c.fnum, c.block, 3_579_545.0);
        assert!((f - 440.0).abs() < 0.1, "{f}");
        assert_eq!(note_name(f), "A4");
        assert_eq!(note_name(261.6), "C4");
        assert_eq!(note_name(277.2), "C#4");
        assert_eq!(note_name(0.0), "");
        assert_eq!(y.user_instrument()[1], patches::Operator::default());
    }

    /// The manual's recommended rhythm frequencies ($16-$18, $26-$28), the volumes loudest.
    fn rhythm_setup(y: &mut Ym2413) {
        for (r, v) in [(0x16, 0x20), (0x17, 0x50), (0x18, 0xC0), (0x26, 0x05), (0x27, 0x05), (0x28, 0x01)] {
            set(y, r, v);
        }
        for r in 0x36..=0x38 {
            set(y, r, 0x00);
        }
    }

    #[test]
    fn each_rhythm_key_sounds_and_counts_as_an_edge() {
        for (k, name) in RHYTHM_NAMES.iter().enumerate() {
            let mut y = Ym2413::default();
            rhythm_setup(&mut y);
            set(&mut y, 0x0E, 0x20 | 0x10 >> k);
            let mut edges = 0;
            let mut parts = vec![];
            for _ in 0..400 {
                samples(&mut y, 1);
                edges |= y.key_edges().0;
                parts.push(y.output_parts());
            }
            assert_eq!(edges, 1 << (9 + k), "{name}'s edge");
            assert!(parts.iter().any(|p| p.1 != 0), "{name} sounds");
            assert!(parts.iter().all(|p| p.0 == 0), "{name}: no melody");
        }
        // without rhythm mode the bits do nothing
        let mut y = Ym2413::default();
        rhythm_setup(&mut y);
        set(&mut y, 0x0E, 0x1F);
        let out = outputs(&mut y, 200);
        assert!(out.iter().all(|&o| o == 0));
        assert_eq!(y.key_edges(), (0, 0));
    }

    #[test]
    fn a_rhythm_key_is_also_its_channels_key_bit() {
        // the snare through $27's key bit, with $0E's bits clear
        let mut y = Ym2413::default();
        rhythm_setup(&mut y);
        set(&mut y, 0x0E, 0x20);
        set(&mut y, 0x27, 0x15);
        let mut edges = 0;
        for _ in 0..100 {
            samples(&mut y, 1);
            edges |= y.key_edges().0;
        }
        assert_eq!(edges, 1 << 10 | 1 << 13, "SD and HH, channel 8's two sounds");
    }

    #[test]
    fn a_rhythm_sound_reaches_the_dac_twice_a_sample() {
        // the tom alone: computed at slot 14, repeated at slot 1 of the next sample
        let mut y = Ym2413::default();
        rhythm_setup(&mut y);
        set(&mut y, 0x0E, 0x24);
        let mut tom = vec![0i32];
        let mut sums = vec![];
        for _ in 0..300 {
            samples(&mut y, 1);
            tom.push(y.slots[8 * 2].out as i32);
            sums.push(y.output_parts().1);
        }
        for k in 0..300 {
            assert_eq!(sums[k], tom[k] + tom[k + 1], "sample {k}");
        }
        assert!(tom.iter().any(|&t| t > 100), "it's loud");
    }

    #[test]
    fn the_melody_is_the_sum_of_the_carriers() {
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x31, 0x04);
        set(&mut y, 0x11, 0x80);
        set(&mut y, 0x20, 0x1F);
        set(&mut y, 0x21, 0x1D);
        for _ in 0..100 {
            samples(&mut y, 1);
            assert_eq!(y.output(), y.channel_output(0) as i32 + y.channel_output(1) as i32);
        }
        assert_ne!(y.channel_output(1), 0);
    }

    #[test]
    fn take_sample_averages_the_dac_over_the_ticks() {
        // channel 1's carrier alone (slot 3): its value is on the DAC for 4 of the sample's 72
        // ticks, so the average × 18 is that value
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x20, 0x1F);
        y.take_sample();
        for _ in 0..50 {
            samples(&mut y, 1);
            assert_eq!(y.take_sample(), y.output());
        }
        assert_eq!(y.take_sample(), y.dac as i32 * 18, "no tick since");
    }

    #[test]
    fn the_noise_is_the_23_bit_lfsr_stepping_every_slot() {
        // x^23 + x^9 + 1 is maximal: 2^23 − 1 steps
        let mut n = NOISE_START;
        let mut steps = 0u32;
        loop {
            n = noise_step(n);
            steps += 1;
            if n == NOISE_START {
                break;
            }
        }
        assert_eq!(steps, (1 << 23) - 1);
        let mut y = Ym2413::default();
        samples(&mut y, 1);
        assert_eq!(y.noise, (0..18).fold(NOISE_START, |n, _| noise_step(n)));
    }

    #[test]
    fn the_test_register_holds_the_phase_lfo_and_envelope() {
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x20, 0x1F);
        set(&mut y, 0x0F, 0x04);
        samples(&mut y, 5);
        assert_eq!(y.slots[1].phase, 32768, "bit 2: the phase is its step");
        set(&mut y, 0x0F, 0x02);
        samples(&mut y, 100);
        assert_eq!((y.am_pos, y.vib), (0, 0), "bit 1: the LFO held");
        set(&mut y, 0x0F, 0x00);
        samples(&mut y, 100);
        assert_eq!((y.am_pos, y.vib), (1, 100));
        // bit 3: an attack frozen
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x05, 0x80); // carrier AR 8: rate 35 at block 7, about 400 samples to 0
        set(&mut y, 0x20, 0x1F);
        samples(&mut y, 150);
        let level = y.slots[1].level;
        assert!(level > 0 && level < 127, "{level}");
        set(&mut y, 0x0F, 0x08);
        samples(&mut y, 3000);
        assert_eq!(y.slots[1].level, level);
    }

    #[test]
    fn a_save_mid_sample_replays_the_same_samples() {
        let mut y = Ym2413::default();
        sine(&mut y);
        set(&mut y, 0x04, 0xF4);
        set(&mut y, 0x03, 0x05);
        set(&mut y, 0x20, 0x1F);
        set(&mut y, 0x31, 0x55);
        set(&mut y, 0x21, 0x17);
        rhythm_setup(&mut y);
        set(&mut y, 0x0E, 0x3F);
        for _ in 0..12_345 {
            y.tick();
        }
        assert_ne!(y.prescale, 0);
        assert_ne!(y.slot, 0, "mid-sample");
        let mut w = Writer::new();
        y.save(&mut w);
        let mut z = Ym2413::default();
        let mut r = Reader::new(&w.buf);
        z.restore(&mut r);
        assert!(r.done());
        assert_eq!(y, z);
        let run = |y: &mut Ym2413| {
            let mut out = vec![];
            for t in 0..200 * SAMPLE_TICKS {
                if t == 3000 {
                    set(y, 0x0E, 0x21);
                }
                if y.tick() {
                    out.push((y.output_parts(), y.key_edges(), y.take_sample()));
                }
            }
            out
        };
        let (a, b) = (run(&mut y), run(&mut z));
        assert!(a.iter().any(|s| s.0 .1 != 0));
        assert_eq!(a, b);
        assert_eq!(y, z);
    }
}
