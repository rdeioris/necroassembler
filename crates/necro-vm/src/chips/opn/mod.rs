//! The FM core of Yamaha's OPN family, as the YM2612 (the Mega Drive's OPN2) and the YM2610 (the Neo
//! Geo's OPNB) have it: its registers, the write path, the busy flag, timers A and B, the status
//! and channel 3's CSM key-on. Written from Yamaha's OPN/OPN2 application manuals and the sound
//! chapter of Sega's Genesis Software Manual. What differs between the chips is in [`Config`]:
//! the machine's ticks a slot, the busy times, the pans at power-on and the channels fitted. The
//! YM2610 has four of the six: its channels 1 and 4 (key codes 0 and 4) take their slots but do
//! nothing. The rest of each chip (the YM2612's DAC, the YM2610's SSG and ADPCM) is its owner's.
//! The names below are the YM2612's.
//!
//! [`Opn::tick`] is called once per tick of the machine. [`Config::ticks_per_slot`] of them are
//! one internal cycle, which runs one of the [`SLOTS`]
//! operator slots (6 channels × 4 operators), so a sample takes 24 times that. As the
//! pipeline passes each slot ([`Opn::slot_order`]) its operator latches its key (a key on or
//! off is an edge of [`Opn::key`] seen there, so a $28 write mid-sample affects only the slots
//! after it, and CSM's one-sample key on is an edge each way), clocks its envelope, computes its
//! output and steps its phase ([`slot`]). Every register is read as the slot runs, so any write
//! mid-sample changes only the slots after it. The LFO ([`lfo`]) steps at the end of each sample,
//! and the envelope generator's global counter once every third sample. The key edges of the
//! sample in progress are kept ([`Opn::key_edges`]) for the lanes.
//!
//! The pipeline, from Sauraen's reading of the OPN die (SpritesMind, "New Documentation: An
//! authoritative reference on the YM2612", p=29471, p=29477 and p=29480, April 2016): the slots
//! run operator 1 of channels 1 to 6, then operator 3, operator 2 and operator 4 of each ("later
//! confirmed to be 1324", "later confirmed to be 123456"), and an operator's result takes two
//! phases (12 slots) to leave the pipeline; an operator always reads "the most recent result of
//! the required operator", the last one out. So no algorithm has special cases: the delays fall out
//! of the order and the 12-slot latency ([`OUTPUT_LATENCY`]). Operator 2 reads operator 1 of the
//! same sample (begun 12 slots before it, "the just-finished value of operator 1"), operator 4
//! reads operators 1 and 3 of the same sample but operator 2 of the previous one (begun 6 slots
//! before it, not yet out: "the result of operator 2 which was calculated 5 phases ago"), operator
//! 3 reads operators 1 and 2 of the previous sample, and operator 1's feedback its own last two.
//!
//! A channel's output ([`Opn::channel_output`]) is the sum of the carriers its operators
//! computed in a sample, clamped to the chip's limit (14 bits on the YM2612), made available at the sample's end for the DAC and
//! the mixing.
//! ESTIMATE: the sum is of the carriers begun in the sample, where the chip's accumulator takes
//! each result as it leaves the pipeline 12 slots later (operator 4's in the next sample). Two
//! cases, both with a key on or TL change written between slots, compared sample by sample: the
//! chip groups the carriers by the sample they began in, and its output is this one a sample later
//! (a uniform delay); or it groups them by the sample they finish in, clearing its accumulator at
//! a fixed slot, so one sample's output mixes operators 1 and 3 of sample N with operators 2 and 4
//! of sample N − 1, and a mid-sample write shows differently from here. Also ESTIMATE: an
//! operator's phase is read before its step in the slot (so a key on's first output is at phase
//! 0) and its attenuation after the slot's envelope update. The references' recordings can't
//! settle these: they differ by a sample, and MAME's and BlastEm's recordings start at different
//! times and BlastEm's is resampled, so none places an event to a sample (`timing.rs`).
//!
//! The F-numbers: a write to $A4-$A6 (block and F-number bits 10-8) only latches the high byte;
//! the following write to $A0-$A2 (bits 7-0) sets the channel's frequency from both. Channel 3's
//! per-operator frequencies latch the same way, $AC-$AE then $A8-$AA, and in special and CSM mode
//! its operators 1, 2 and 3 take $A9, $AA and $A8 (operator 4 keeps $A2). Each high register is
//! its own latch, as Nemesis's hardware tests found ("[YM2612] Double-checking latching FNUM MSB",
//! SpritesMind, 2014: a separate latch for each FNUM register, channel 3's included). BlastEm 1.0
//! plays it so; MAME 0.276 shares one latch between the channels (tests/vm/genesis/sound_levels.s,
//! `timing.rs`), and differs when a program writes two high registers before their low ones.
//!
//! The chip has two ports, each an address register and a data register: an address write
//! selects one of the port's 256 registers, a data write sets it. Port 0 holds the global
//! registers $21-$2B (only there) and channels 1-3, port 1 channels 4-6. A data write makes the
//! chip busy for [`Config::busy_after_data`] ticks (the YM2612's 32 internal cycles); the chip doesn't refuse writes while
//! busy, they land all the same: programs are expected to poll the busy bit.
//!
//! The timers count at the end of each sample, while their load bit in $27 is set:
//!
//! - Timer A, 10 bits ($24 bits 7-0 are its high 8 bits, $25 bits 1-0 its low 2), counts once a
//!   sample from the value loaded up to 1024, so it overflows after `1024 − A` samples.
//! - Timer B, 8 bits ($26), counts once every 16 samples up to 256: `(256 − B) × 16` samples. Its
//!   divider of 16 runs whether B does or not, and a load doesn't restart it, so B's first count
//!   comes when the divider next turns (MAME 0.276 and BlastEm 1.0, `timing.rs`).
//!
//! Setting a load bit (0 → 1) loads the timer with its period and starts it; clearing it stops
//! it. At an overflow a timer reloads and, if its enable bit is set, raises its flag in the
//! status; a 1 in a reset bit of $27 clears that flag. $27's bits 7-6 are channel 3's mode:
//! normal (0), special (1 and 3, its operators take their own frequencies) or CSM (2 only): in CSM
//! mode each timer A overflow keys channel 3's four operators on for one sample and off again,
//! with only its load bit set (the enable bit only raises the flag; both references agree).
//!
//! The status, read from any of the four addresses (port 1's read the same as port 0's): bit 7
//! busy, bit 1 timer B's flag, bit 0 timer A's.
//! ESTIMATE: the busy length (MAME 0.276 and BlastEm 1.0 end it within 4 clocks either side of
//! this one) and the status read through port 1's addresses (BlastEm 1.0 as here, MAME 0.276
//! reads 0 there); `timing.rs` has the measurements.

pub mod lfo;
pub mod slot;
pub mod tables;
pub mod text;

use crate::{Component, Reader, Writer};
use lfo::Lfo;
use slot::{Envelope, Slot, CARRIERS, MODULATORS};

/// What differs between the chips that have this core. It isn't part of a snapshot: the owner makes the
/// chip with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// The machine's ticks per operator slot.
    pub ticks_per_slot: u8,
    /// Ticks an address write keeps the chip busy.
    pub busy_after_address: u16,
    /// Ticks a data write keeps the chip busy.
    pub busy_after_data: u16,
    /// $B4-$B6 of both ports at power-on.
    pub pan_power_on: u8,
    /// The channels fitted, bit n channel n + 1 of the six.
    pub channels: u8,
    /// The most a channel's output reaches ([`slot::clamp_channel`]).
    pub channel_limit: i16,
}

impl Config {
    /// The machine's ticks per sample.
    pub const fn sample_ticks(&self) -> u32 {
        self.ticks_per_slot as u32 * SLOTS as u32
    }

    /// Whether channel `ch` (0-5) is fitted.
    pub const fn fitted(&self, ch: usize) -> bool {
        self.channels >> ch & 1 != 0
    }
}

/// Operator slots per sample.
pub const SLOTS: u8 = 24;
/// Slots between an operator's computing its output and its result being readable by the others.
pub const OUTPUT_LATENCY: u8 = 12;
/// Samples per count of timer B.
pub const TIMER_B_DIVIDER: u8 = 16;

/// The register offset ($30 + offset + channel) of operators 1-4: the chip's order 1, 3, 2, 4.
pub const OP_OFFSET: [u8; 4] = [0, 8, 4, 12];

/// Status bits.
pub const STATUS_BUSY: u8 = 0x80;
pub const STATUS_TIMER_B: u8 = 0x02;
pub const STATUS_TIMER_A: u8 = 0x01;

/// Channel 3's mode, $27 bits 7-6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ch3Mode {
    Normal,
    /// Each operator takes its own frequency ($A8-$AA, $AC-$AE for operators 1-3).
    Special,
    /// As special, and timer A's overflows key the channel on.
    Csm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opn {
    config: Config,
    /// The register each port selected last.
    pub addr: [u8; 2],
    /// The registers, by port.
    pub regs: [[u8; 256]; 2],
    /// Ticks into the current slot.
    prescale: u8,
    /// The slot the pipeline is at (0-23); it wraps at the end of a sample.
    pub slot: u8,
    /// Ticks left of the busy flag.
    busy: u16,
    /// Timer A's counter (up to 1024) and timer B's (up to 256), and the samples towards B's next
    /// count.
    timer_a: u16,
    timer_b: u16,
    timer_b_div: u8,
    /// The timer flags of the status (bits 1-0).
    flags: u8,
    /// Each channel's key bits from $28: bit n is operator n + 1.
    key: [u8; 6],
    /// Channel 3 keyed on by a CSM overflow, until the end of the next sample.
    csm_key: bool,
    /// Each channel's frequency, block << 11 | F-number, set by its $A0-$A2 write.
    freq: [u16; 6],
    /// Channel 3's per-operator frequencies from $A8-$AA, in that order.
    freq3: [u16; 3],
    /// The operator slots, by channel × 4 + operator (0-3 for operators 1-4).
    pub slots: [Slot; 24],
    pub lfo: Lfo,
    /// The envelope generator's global counter, 12 bits with 4095 values (1-4095), counted once
    /// every third sample, and the samples towards its next count (0-2; the EG clocks in the
    /// samples where it is 0).
    pub eg_counter: u16,
    eg_div: u8,
    /// The key edges of the sample in progress, bit channel × 4 + operator: keyed on, keyed off.
    key_on_edges: u32,
    key_off_edges: u32,
    /// The timers that overflowed at the last sample's end: bit 0 A, bit 1 B.
    overflows: u8,
    /// Each channel's carriers summed so far in the sample in progress.
    ch_acc: [i32; 6],
    /// Each channel's output for the last sample finished.
    ch_out: [i16; 6],
}

impl Opn {
    /// Power-on: every register 0 but the pans, $B4-$B6 of both ports.
    pub fn new(config: Config) -> Opn {
        let mut regs = [[0; 256]; 2];
        for port in regs.iter_mut() {
            port[0xB4..=0xB6].fill(config.pan_power_on);
        }
        Opn {
            config,
            addr: [0; 2],
            regs,
            prescale: 0,
            slot: 0,
            busy: 0,
            timer_a: 0,
            timer_b: 0,
            timer_b_div: 0,
            flags: 0,
            key: [0; 6],
            csm_key: false,
            freq: [0; 6],
            freq3: [0; 3],
            slots: [Slot::default(); 24],
            lfo: Lfo::default(),
            eg_counter: 1,
            eg_div: 0,
            key_on_edges: 0,
            key_off_edges: 0,
            overflows: 0,
            ch_acc: [0; 6],
            ch_out: [0; 6],
        }
    }

    /// The reset line: as at power-on, but the pipeline keeps its place in the sample, as its clock never
    /// stops (a machine's samples stay a sample apart).
    pub fn reset(&mut self) {
        *self = Opn { prescale: self.prescale, slot: self.slot, ..Opn::new(self.config) };
    }

    /// The chip's configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// A byte written at address `port` (the low two bits of $4000-$4003): 0 and 2 select port 0's
    /// or port 1's register, 1 and 3 set it.
    pub fn write(&mut self, port: u8, v: u8) {
        let p = (port >> 1 & 1) as usize;
        if port & 1 == 0 {
            self.addr[p] = v;
            self.busy = self.busy.max(self.config.busy_after_address);
            return;
        }
        let reg = self.addr[p];
        self.busy = self.config.busy_after_data;
        if p == 0 {
            match reg {
                0x27 => self.write_timer_control(v),
                0x28 => {
                    // channels 1-3 are 0-2, 4-6 are 4-6; 3 and 7 are none
                    let ch = match v & 7 {
                        c @ 0..=2 => Some(c as usize),
                        c @ 4..=6 => Some(c as usize - 1),
                        _ => None,
                    };
                    if let Some(ch) = ch.filter(|&ch| self.config.fitted(ch)) {
                        self.key[ch] = v >> 4;
                    }
                }
                0xA8..=0xAA => self.freq3[reg as usize - 0xA8] = self.latched(0, reg, v),
                _ => {}
            }
        }
        if let 0xA0..=0xA2 = reg {
            self.freq[p * 3 + reg as usize - 0xA0] = self.latched(p, reg, v);
        }
        self.regs[p][reg as usize] = v;
    }

    /// The frequency a low F-number byte `v` written to `reg` sets, with the high byte latched 4
    /// registers above: block << 11 | F-number.
    fn latched(&self, p: usize, reg: u8, v: u8) -> u16 {
        ((self.regs[p][reg as usize + 4] & 0x3F) as u16) << 8 | v as u16
    }

    /// The frequency (block << 11 | F-number) operator `op` (0-3) of channel `ch` (0-5) plays.
    pub fn op_freq(&self, ch: usize, op: usize) -> u16 {
        if ch == 2 && op < 3 && self.ch3_mode() != Ch3Mode::Normal {
            self.freq3[[1, 2, 0][op]]
        } else {
            self.freq[ch]
        }
    }

    /// Operator `op`'s (0-3) phase increment in channel `ch` (0-5) now: its frequency, detune and
    /// multiple, with the LFO's PM by the channel's FMS.
    pub fn phase_increment(&self, ch: usize, op: usize) -> u32 {
        let (p, c) = (ch / 3, ch % 3);
        let f = self.op_freq(ch, op);
        let (fnum, block) = (f & 0x7FF, (f >> 11) as u8);
        let dt_mul = self.regs[p][0x30 + OP_OFFSET[op] as usize + c];
        let pm = self.lfo.pm(fnum, self.regs[p][0xB4 + c] & 7);
        slot::phase_increment(fnum, block, dt_mul >> 4, dt_mul & 15, pm)
    }

    /// The channel (0-5) and operator (0-3) pipeline slot `slot` runs: operator 1 of channels 1 to
    /// 6, then operator 3 of each, operator 2 and operator 4 (Sauraen's die reading).
    pub fn slot_order(slot: u8) -> (usize, usize) {
        (slot as usize % 6, [0, 2, 1, 3][slot as usize / 6])
    }

    /// Operator `op`'s (0-3) envelope registers in channel `ch` (0-5), with the key code of its
    /// frequency for the key scaling.
    pub fn envelope(&self, ch: usize, op: usize) -> Envelope {
        let (p, c) = (ch / 3, ch % 3);
        let r = |base: usize| self.regs[p][base + OP_OFFSET[op] as usize + c];
        let f = self.op_freq(ch, op);
        let kc = tables::key_code((f >> 11) as u8, f & 0x7FF);
        Envelope::from_regs(r(0x50), r(0x60), r(0x70), r(0x80), r(0x90), kc)
    }

    /// Operator `op`'s (0-3) total attenuation in channel `ch` (0-5) now, 10 bits: its envelope's
    /// output (with SSG-EG's inversion), its TL × 8 and, if its AM bit ($60 bit 7) is set, the
    /// LFO's AM by the channel's AMS ($B4 bits 5-4); saturating at $3FF.
    pub fn attenuation(&self, ch: usize, op: usize) -> u16 {
        let (p, c) = (ch / 3, ch % 3);
        let r = |base: usize| self.regs[p][base + OP_OFFSET[op] as usize + c];
        let am = if r(0x60) & 0x80 != 0 { self.lfo.am(self.regs[p][0xB4 + c] >> 4 & 3) } else { 0 };
        let eg = self.slots[ch * 4 + op].eg_output(&self.envelope(ch, op));
        slot::total_attenuation(eg, r(0x40), am)
    }

    /// Operator `op`'s (0-3) output in channel `ch` (0-5), 14 bits signed: the one it computed
    /// last.
    pub fn operator_output(&self, ch: usize, op: usize) -> i16 {
        self.slots[ch * 4 + op].out
    }

    /// Channel `ch`'s (0-5) output for the last sample finished: its carriers' sum, 14 bits
    /// signed. It changes only at a sample's end.
    pub fn channel_output(&self, ch: usize) -> i16 {
        self.ch_out[ch]
    }

    /// The key edges of the sample in progress (from its first slot; after the sample's last slot,
    /// the whole sample's until the next sample's first slot runs): the operators keyed on and
    /// those keyed off, each bit channel × 4 + operator (0-3 for operators 1-4).
    pub fn key_edges(&self) -> (u32, u32) {
        (self.key_on_edges, self.key_off_edges)
    }

    /// Run pipeline slot `slot`: the result begun [`OUTPUT_LATENCY`] slots before leaves the
    /// pipeline; the slot's operator latches its key (a key on or off at an edge), SSG-EG ends a
    /// cycle if it is at its end, the envelope steps if this sample is an EG clock, the operator
    /// computes its output (from the phase as it stands, with its modulators' last results out, or
    /// its feedback, and the attenuation now) and adds it to its channel if it is a carrier, and the
    /// phase advances by a sample's increment, unless SSG-EG holds it at 0 this sample.
    fn step_slot(&mut self, slot: u8) {
        if slot == 0 {
            self.key_on_edges = 0;
            self.key_off_edges = 0;
        }
        let (fch, fop) = Self::slot_order((slot + SLOTS - OUTPUT_LATENCY) % SLOTS);
        self.slots[fch * 4 + fop].finish();
        let (ch, op) = Self::slot_order(slot);
        if !self.config.fitted(ch) {
            return;
        }
        let env = self.envelope(ch, op);
        let key = self.key(ch) >> op & 1 != 0;
        let i = ch * 4 + op;
        match self.slots[i].clock_key(key, &env) {
            Some(true) => self.key_on_edges |= 1 << i,
            Some(false) => self.key_off_edges |= 1 << i,
            None => {}
        }
        let held = self.slots[i].ssg_cycle(&env);
        if self.eg_div == 0 {
            self.slots[i].clock_envelope(&env, self.eg_counter);
        }
        self.run_operator(ch, op);
        if !held {
            let inc = self.phase_increment(ch, op);
            self.slots[i].step_phase(inc);
        }
    }

    /// Operator `op` (0-3) of channel `ch` (0-5) computes its output, by the channel's algorithm and
    /// feedback ($B0) as they are now.
    fn run_operator(&mut self, ch: usize, op: usize) {
        let (p, c) = (ch / 3, ch % 3);
        let b0 = self.regs[p][0xB0 + c];
        let (alg, fb) = ((b0 & 7) as usize, b0 >> 3 & 7);
        let ops = &self.slots[ch * 4..ch * 4 + 4];
        let m = if op == 0 {
            slot::feedback(ops[0].done, ops[0].done_prev, fb)
        } else {
            let sum = (0..4).filter(|&k| MODULATORS[alg][op] >> k & 1 != 0).map(|k| ops[k].done as i32).sum();
            slot::modulation(sum)
        };
        let out = slot::output(ops[op].phase, m, self.attenuation(ch, op));
        self.slots[ch * 4 + op].out = out;
        if op == 0 {
            // operator 1 runs first in a sample: the channel's sum starts again
            self.ch_acc[ch] = 0;
        }
        if CARRIERS[alg] >> op & 1 != 0 {
            self.ch_acc[ch] += out as i32;
        }
    }

    /// $27: a load bit going 0 → 1 loads its timer, a reset bit clears its flag.
    fn write_timer_control(&mut self, v: u8) {
        let old = self.regs[0][0x27];
        if v & 1 != 0 && old & 1 == 0 {
            self.timer_a = self.period_a();
        }
        if v & 2 != 0 && old & 2 == 0 {
            self.timer_b = self.period_b();
        }
        if v & 0x10 != 0 {
            self.flags &= !STATUS_TIMER_A;
        }
        if v & 0x20 != 0 {
            self.flags &= !STATUS_TIMER_B;
        }
    }

    /// Timer A's period: $24 bits 7-0 above $25 bits 1-0.
    pub fn period_a(&self) -> u16 {
        (self.regs[0][0x24] as u16) << 2 | (self.regs[0][0x25] & 3) as u16
    }

    /// Timer B's period: $26.
    pub fn period_b(&self) -> u16 {
        self.regs[0][0x26] as u16
    }

    /// The status byte, the same at every address.
    pub fn status(&self) -> u8 {
        (if self.busy > 0 { STATUS_BUSY } else { 0 }) | self.flags
    }

    /// Whether a data write's busy time is still running.
    pub fn busy(&self) -> bool {
        self.busy > 0
    }

    /// Channel 3's mode.
    pub fn ch3_mode(&self) -> Ch3Mode {
        match self.regs[0][0x27] >> 6 {
            0 => Ch3Mode::Normal,
            2 => Ch3Mode::Csm,
            _ => Ch3Mode::Special,
        }
    }

    /// Channel `ch`'s (0-5) operators keyed on, bit n operator n + 1: its $28 bits, and for
    /// channel 3 all four for the sample after a CSM overflow.
    pub fn key(&self, ch: usize) -> u8 {
        self.key[ch] | if ch == 2 && self.csm_key { 0xF } else { 0 }
    }

    /// One tick of the machine; true if it ended a sample (the channel outputs, key edges and overflows
    /// are then that sample's).
    pub fn tick(&mut self) -> bool {
        self.busy = self.busy.saturating_sub(1);
        self.prescale += 1;
        if self.prescale < self.config.ticks_per_slot {
            return false;
        }
        self.prescale = 0;
        self.step_slot(self.slot);
        self.slot += 1;
        if self.slot == SLOTS {
            self.slot = 0;
            self.end_sample();
            return true;
        }
        false
    }

    /// The timers that overflowed at the last sample's end: bit 0 timer A, bit 1 timer B.
    pub fn overflows(&self) -> u8 {
        self.overflows
    }

    /// Timer A's counter (counting up to 1024) and timer B's (up to 256).
    pub fn timer_counters(&self) -> (u16, u16) {
        (self.timer_a, self.timer_b)
    }

    /// A sample's end: CSM's key-on ends, the LFO, the envelope generator's counter and the timers
    /// count.
    fn end_sample(&mut self) {
        self.csm_key = false;
        self.overflows = 0;
        for ch in 0..6 {
            self.ch_out[ch] = slot::clamp_channel(self.ch_acc[ch], self.config.channel_limit);
        }
        self.lfo.sample(self.regs[0][0x22]);
        if self.eg_div == 0 {
            self.eg_counter = self.eg_counter % 4095 + 1;
        }
        self.eg_div = (self.eg_div + 1) % 3;
        let control = self.regs[0][0x27];
        if control & 1 != 0 {
            self.timer_a += 1;
            if self.timer_a >= 1024 {
                self.timer_a = self.period_a();
                self.overflows |= 1;
                if control & 4 != 0 {
                    self.flags |= STATUS_TIMER_A;
                }
                if self.ch3_mode() == Ch3Mode::Csm {
                    self.csm_key = true;
                }
            }
        }
        // the divider runs whether timer B does or not, and a load doesn't restart it
        self.timer_b_div += 1;
        if self.timer_b_div == TIMER_B_DIVIDER {
            self.timer_b_div = 0;
            if control & 2 != 0 {
                self.timer_b += 1;
                if self.timer_b >= 256 {
                    self.timer_b = self.period_b();
                    self.overflows |= 2;
                    if control & 8 != 0 {
                        self.flags |= STATUS_TIMER_B;
                    }
                }
            }
        }
    }
}

impl Component for Opn {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.addr);
        for port in &self.regs {
            w.bytes(port);
        }
        w.u8(self.prescale);
        w.u8(self.slot);
        w.u16(self.busy);
        w.u16(self.timer_a);
        w.u16(self.timer_b);
        w.u8(self.timer_b_div);
        w.u8(self.flags);
        w.bytes(&self.key);
        w.bool(self.csm_key);
        for f in self.freq.iter().chain(&self.freq3) {
            w.u16(*f);
        }
        for s in &self.slots {
            s.save(w);
        }
        self.lfo.save(w);
        w.u16(self.eg_counter);
        w.u8(self.eg_div);
        w.u32(self.key_on_edges);
        w.u32(self.key_off_edges);
        w.u8(self.overflows);
        for ch in 0..6 {
            w.u32(self.ch_acc[ch] as u32);
            w.u16(self.ch_out[ch] as u16);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.addr.copy_from_slice(r.bytes());
        for port in self.regs.iter_mut() {
            port.copy_from_slice(r.bytes());
        }
        self.prescale = r.u8();
        self.slot = r.u8();
        self.busy = r.u16();
        self.timer_a = r.u16();
        self.timer_b = r.u16();
        self.timer_b_div = r.u8();
        self.flags = r.u8();
        self.key.copy_from_slice(r.bytes());
        self.csm_key = r.bool();
        for f in self.freq.iter_mut().chain(self.freq3.iter_mut()) {
            *f = r.u16();
        }
        for s in self.slots.iter_mut() {
            s.restore(r);
        }
        self.lfo.restore(r);
        self.eg_counter = r.u16();
        self.eg_div = r.u8();
        self.key_on_edges = r.u32();
        self.key_off_edges = r.u32();
        self.overflows = r.u8();
        for ch in 0..6 {
            self.ch_acc[ch] = r.u32() as i32;
            self.ch_out[ch] = r.u16() as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRESCALER: u8 = 6;
    const SAMPLE_TICKS: u32 = 144;
    const BUSY_TICKS: u16 = 32 * 6;

    /// The YM2612 as the Mega Drive has it.
    fn ym2612() -> Opn {
        Opn::new(Config {
            ticks_per_slot: PRESCALER,
            busy_after_address: 0,
            busy_after_data: BUSY_TICKS,
            pan_power_on: 0xC0,
            channels: 0x3F,
            channel_limit: slot::LIMIT_14,
        })
    }

    /// The YM2610 as the Neo Geo has it: 9 ticks a slot, channels 2, 3, 5 and 6.
    fn ym2610() -> Opn {
        Opn::new(Config {
            ticks_per_slot: 9,
            busy_after_address: 26,
            busy_after_data: 125,
            pan_power_on: 0xC0,
            channels: 0b110110,
            channel_limit: i16::MAX,
        })
    }

    #[test]
    fn a_ym2610_s_sample_is_216_ticks() {
        let mut y = ym2610();
        let ends: Vec<u32> = (1..=432).filter(|_| y.tick()).collect();
        assert_eq!(ends, [216, 432]);
    }

    #[test]
    fn channels_not_fitted_take_no_key_and_give_nothing() {
        let mut y = ym2610();
        for port in 0..2 {
            for c in 0..3 {
                set(&mut y, port, 0xB0 + c, 7);
                set(&mut y, port, 0xA4 + c, 4 << 3 | 4);
                set(&mut y, port, 0xA0 + c, 0x3B);
                set(&mut y, port, 0x3C + c, 1);
                set(&mut y, port, 0x5C + c, 0x1F);
            }
        }
        for code in 0..8 {
            set(&mut y, 0, 0x28, 0xF0 | code);
        }
        assert_eq!(y.key, [0, 0xF, 0xF, 0, 0xF, 0xF]);
        let mut peak = [0; 6];
        for _ in 0..216 * 200 {
            if y.tick() {
                for (ch, p) in peak.iter_mut().enumerate() {
                    *p = (*p).max(y.channel_output(ch));
                }
            }
        }
        assert_eq!(peak.map(|p| p > 4000), [false, true, true, false, true, true], "{peak:?}");
        assert_eq!((peak[0], peak[3]), (0, 0));
    }

    #[test]
    fn an_address_write_is_busy_on_the_ym2610_and_never_cuts_a_data_write_s_time() {
        let mut y = ym2610();
        y.write(0, 0x30);
        assert!(y.busy());
        (0..26).for_each(|_| { y.tick(); });
        assert!(!y.busy());
        y.write(1, 0);
        y.write(0, 0x31);
        (0..124).for_each(|_| { y.tick(); });
        assert!(y.busy());
        y.tick();
        assert!(!y.busy());
    }

    fn set(y: &mut Opn, port: u8, reg: u8, v: u8) {
        y.write(port * 2, reg);
        y.write(port * 2 + 1, v);
    }

    fn samples(y: &mut Opn, n: u32) {
        for _ in 0..n * SAMPLE_TICKS {
            y.tick();
        }
    }

    /// Ticks until `status & bit` is set, up to `max`.
    fn ticks_until(y: &mut Opn, bit: u8, max: u32) -> Option<u32> {
        (1..=max).find(|_| {
            y.tick();
            y.status() & bit != 0
        })
    }

    fn timer_a(period: u16, control: u8) -> Opn {
        let mut y = ym2612();
        set(&mut y, 0, 0x24, (period >> 2) as u8);
        set(&mut y, 0, 0x25, (period & 3) as u8);
        set(&mut y, 0, 0x27, control);
        y
    }

    #[test]
    fn a_sample_is_24_slots_of_6_ticks() {
        assert_eq!(SAMPLE_TICKS, 144);
        let mut y = ym2612();
        for _ in 0..6 * 5 + 2 {
            y.tick();
        }
        assert_eq!((y.slot, y.prescale), (5, 2));
        samples(&mut y, 1);
        assert_eq!((y.slot, y.prescale), (5, 2), "a sample later, the same place");
        let ends: Vec<u32> = (1..=3 * SAMPLE_TICKS).filter(|_| y.tick()).collect();
        assert_eq!(ends, [SAMPLE_TICKS - 6 * 5 - 2, 2 * SAMPLE_TICKS - 32, 3 * SAMPLE_TICKS - 32]);
    }

    #[test]
    fn the_overflows_of_the_sample_just_ended_are_reported() {
        // A every sample (1023), B never in 3 samples
        let mut y = timer_a(1023, 0);
        set(&mut y, 0, 0x26, 0xFF);
        set(&mut y, 0, 0x27, 0x03);
        let mut seen = vec![];
        for _ in 0..3 * SAMPLE_TICKS {
            if y.tick() {
                seen.push(y.overflows());
            }
        }
        assert_eq!(seen, [1, 1, 1], "without the enable bits too");
        samples(&mut y, 13);
        assert_eq!(y.overflows(), 3, "B after 16 samples, with A");
        set(&mut y, 0, 0x27, 0x02);
        samples(&mut y, 1);
        assert_eq!(y.overflows(), 0);
        assert_eq!(y.timer_counters(), (1023, 0xFF));
    }

    #[test]
    fn timer_a_loaded_with_1023_overflows_after_one_sample() {
        let mut y = timer_a(1023, 0x05);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_A, 10_000), Some(SAMPLE_TICKS));
        // it reloads: again a sample later
        set(&mut y, 0, 0x27, 0x15); // reset A, keep it loaded and enabled
        assert_eq!(y.status() & STATUS_TIMER_A, 0);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_A, 10_000), Some(SAMPLE_TICKS));
    }

    #[test]
    fn timer_a_loaded_with_0_overflows_after_1024_samples() {
        let mut y = timer_a(0, 0x05);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_A, 2_000 * SAMPLE_TICKS), Some(1024 * SAMPLE_TICKS));
    }

    #[test]
    fn timer_a_is_stopped_without_its_load_bit_and_silent_without_its_enable_bit() {
        let mut y = timer_a(1023, 0x04); // enabled, never loaded
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_A, 10 * SAMPLE_TICKS), None);
        let mut y = timer_a(1020, 0x01); // loaded, not enabled: it runs, its flag stays clear
        samples(&mut y, 4);
        assert_eq!(y.timer_a, 1020, "overflowed and reloaded");
        assert_eq!(y.status(), 0);
        // enabling it now (no new load: the bit was already set) flags the next overflow
        set(&mut y, 0, 0x27, 0x05);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_A, 10 * SAMPLE_TICKS), Some(4 * SAMPLE_TICKS));
    }

    #[test]
    fn timer_b_counts_once_every_16_samples() {
        let mut y = ym2612();
        set(&mut y, 0, 0x26, 0xFF);
        set(&mut y, 0, 0x27, 0x0A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(16 * SAMPLE_TICKS));
        let mut y = ym2612();
        set(&mut y, 0, 0x26, 0xFD); // three counts
        set(&mut y, 0, 0x27, 0x0A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(3 * 16 * SAMPLE_TICKS));
        assert_eq!(y.status() & STATUS_TIMER_A, 0);
        let mut y = ym2612();
        set(&mut y, 0, 0x27, 0x0A); // 0: 256 counts
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 5000 * SAMPLE_TICKS), Some(256 * 16 * SAMPLE_TICKS));
    }

    #[test]
    fn timer_bs_divider_runs_freely_and_a_load_does_not_restart_it() {
        // MAME 0.276 and BlastEm 1.0 (tests/vm/genesis/ym_timers.s): loaded 5 samples into the
        // divider's 16, timer B's first count comes 11 samples later, not 16
        let mut y = ym2612();
        set(&mut y, 0, 0x26, 0xFF);
        samples(&mut y, 5);
        set(&mut y, 0, 0x27, 0x0A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(11 * SAMPLE_TICKS));
        // stopped and loaded again 3 samples after that overflow: 13 more, then 16 a count
        samples(&mut y, 3);
        set(&mut y, 0, 0x27, 0x28);
        set(&mut y, 0, 0x27, 0x2A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(13 * SAMPLE_TICKS));
        set(&mut y, 0, 0x27, 0x2A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(16 * SAMPLE_TICKS));
    }

    #[test]
    fn the_reset_bits_clear_only_their_own_flag() {
        let mut y = ym2612();
        set(&mut y, 0, 0x26, 0xFF);
        set(&mut y, 0, 0x24, 0xFF);
        set(&mut y, 0, 0x25, 0x03);
        set(&mut y, 0, 0x27, 0x0F);
        samples(&mut y, 16);
        assert_eq!(y.status(), STATUS_TIMER_A | STATUS_TIMER_B);
        set(&mut y, 0, 0x27, 0x0F | 0x20);
        assert_eq!(y.status() & 3, STATUS_TIMER_A, "reset B");
        set(&mut y, 0, 0x27, 0x0F | 0x10);
        assert_eq!(y.status() & 3, 0, "reset A");
        // clearing the enable bits doesn't clear the flags; the flags come back while enabled
        samples(&mut y, 1);
        set(&mut y, 0, 0x27, 0x03);
        assert_eq!(y.status() & 3, STATUS_TIMER_A);
    }

    #[test]
    fn a_data_write_is_busy_for_32_internal_cycles_and_still_lands() {
        assert_eq!(BUSY_TICKS, 32 * 6);
        let mut y = ym2612();
        y.write(0, 0x30);
        assert_eq!(y.status(), 0, "an address write isn't busy");
        y.write(1, 0x71);
        assert_eq!(y.status(), STATUS_BUSY);
        for _ in 0..BUSY_TICKS - 1 {
            y.tick();
        }
        assert_eq!(y.status(), STATUS_BUSY);
        y.write(3, 0x42); // while busy: it lands anyway, and restarts the busy time
        assert_eq!(y.regs[1][0], 0x42);
        assert_eq!(y.regs[0][0x30], 0x71);
        for _ in 0..BUSY_TICKS - 1 {
            y.tick();
        }
        assert!(y.busy());
        y.tick();
        assert_eq!(y.status(), 0);
    }

    #[test]
    fn the_status_reads_the_same_through_port_1() {
        // only the chip's state matters, not the address; port 1's data writes are busy too
        let mut y = timer_a(1023, 0x05);
        samples(&mut y, 1);
        y.write(2, 0x30);
        y.write(3, 0x01);
        assert_eq!(y.status(), STATUS_BUSY | STATUS_TIMER_A);
    }

    #[test]
    fn port_1_has_no_global_registers() {
        let mut y = ym2612();
        set(&mut y, 0, 0x24, 0xFF);
        set(&mut y, 0, 0x25, 0x03);
        set(&mut y, 1, 0x27, 0x05);
        set(&mut y, 1, 0x28, 0xF0);
        samples(&mut y, 2);
        assert_eq!((y.status() & 3, y.key(0)), (0, 0));
    }

    #[test]
    fn key_on_sets_the_operators_of_the_channel() {
        let mut y = ym2612();
        set(&mut y, 0, 0x28, 0xF0);
        set(&mut y, 0, 0x28, 0x35); // ch5 ops 1 2
        set(&mut y, 0, 0x28, 0xF3); // not a channel
        set(&mut y, 0, 0x28, 0xF7); // not a channel
        assert_eq!(y.key, [0xF, 0, 0, 0, 3, 0]);
    }

    #[test]
    fn csm_keys_channel_3_on_at_timer_a_overflow_for_one_sample() {
        let mut y = timer_a(1022, 0x80 | 0x01); // CSM, timer A loaded, its flag not enabled
        set(&mut y, 0, 0x28, 0x02 | 0x10); // ch3 op1 keyed on by the program
        assert_eq!(y.ch3_mode(), Ch3Mode::Csm);
        samples(&mut y, 1);
        assert_eq!(y.key(2), 0x1, "no overflow yet");
        samples(&mut y, 1);
        assert_eq!(y.key(2), 0xF, "the overflow keys all four on");
        assert_eq!(y.key(1), 0, "channel 3 only");
        assert_eq!(y.status(), 0, "the flag needs the enable bit; CSM doesn't");
        for _ in 0..SAMPLE_TICKS - 1 {
            y.tick();
        }
        assert_eq!(y.key(2), 0xF, "for the whole sample");
        y.tick();
        assert_eq!(y.key(2), 0x1, "then off again, back to the program's keys");
        samples(&mut y, 1);
        assert_eq!(y.key(2), 0xF, "the next overflow");
        // outside CSM an overflow keys nothing on
        let mut y = timer_a(1023, 0x40 | 0x01);
        assert_eq!(y.ch3_mode(), Ch3Mode::Special);
        samples(&mut y, 1);
        assert_eq!(y.key(2), 0);
        // %11 is special mode, not CSM: no key on at the overflow
        let mut y = timer_a(1023, 0xC0 | 0x01);
        assert_eq!(y.ch3_mode(), Ch3Mode::Special);
        samples(&mut y, 1);
        assert_eq!(y.key(2), 0, "%11 doesn't key on");
    }

    #[test]
    fn save_and_restore_mid_sample_replay_identically() {
        let mut a = ym2612();
        set(&mut a, 0, 0x26, 0xFE);
        set(&mut a, 0, 0x24, 250); // timer A 1000
        set(&mut a, 0, 0x27, 0x8F);
        set(&mut a, 0, 0x28, 0x16);
        for _ in 0..40 * SAMPLE_TICKS + 77 {
            a.tick();
        }
        a.write(3, 0x55); // busy mid-sample
        a.tick();
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = ym2612();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(a, b);
        for _ in 0..20 * SAMPLE_TICKS + 5 {
            a.tick();
            b.tick();
            assert_eq!(a.status(), b.status());
            assert_eq!(a.key(2), b.key(2));
        }
        assert_eq!(a, b);
    }

    /// Channel `ch` (0-5) at block and F-number, high byte first.
    fn freq(y: &mut Opn, ch: u8, block: u8, fnum: u16) {
        let (p, c) = (ch / 3, ch % 3);
        set(y, p, 0xA4 + c, block << 3 | (fnum >> 8) as u8);
        set(y, p, 0xA0 + c, fnum as u8);
    }

    #[test]
    fn the_high_fnum_byte_waits_for_the_low_one() {
        let mut y = ym2612();
        freq(&mut y, 4, 4, 1081);
        assert_eq!(y.op_freq(4, 0), 4 << 11 | 1081);
        set(&mut y, 1, 0xA5, 0x3F); // latched only
        assert_eq!(y.op_freq(4, 0), 4 << 11 | 1081);
        set(&mut y, 1, 0xA1, 0x12);
        assert_eq!(y.op_freq(4, 0), 0x3F12);
        assert_eq!(y.op_freq(1, 0), 0, "port 0's channel 2 untouched");
    }

    #[test]
    fn each_slot_advances_its_phase_once_a_sample() {
        let mut y = ym2612();
        freq(&mut y, 0, 4, 1081);
        freq(&mut y, 5, 4, 1081);
        set(&mut y, 0, 0x30, 0x01); // ch1 op1: MUL 1
        set(&mut y, 0, 0x34, 0x32); // ch1 op3: DT 3, MUL 2
        set(&mut y, 1, 0x3E, 0x00); // ch6 op4: MUL 0
        samples(&mut y, 3);
        assert_eq!(y.slots[0].phase, 3 * 8648);
        assert_eq!(y.slots[2].phase, 3 * (8648 + 9) * 2);
        assert_eq!(y.slots[5 * 4 + 3].phase, 3 * 4324);
        assert_eq!(y.slots[4].phase, 0, "channel 2 has no frequency");
        // a slot steps when the pipeline passes it: ch1 op1 is slot 0, within the first 6 ticks
        let mut y = ym2612();
        freq(&mut y, 0, 4, 1081);
        set(&mut y, 0, 0x30, 0x01);
        for _ in 0..PRESCALER - 1 {
            y.tick();
        }
        assert_eq!(y.slots[0].phase, 0);
        y.tick();
        assert_eq!(y.slots[0].phase, 8648);
    }

    #[test]
    fn channel_3_special_and_csm_modes_give_operators_1_to_3_their_own_frequencies() {
        let mut y = ym2612();
        freq(&mut y, 2, 4, 1081); // $A2: operator 4's in special mode
        for (lo, hi, f) in [(0xA9, 0xAD, 0x100), (0xAA, 0xAE, 0x200), (0xA8, 0xAC, 0x300)] {
            set(&mut y, 0, hi, 1 << 3 | (f >> 8) as u8);
            set(&mut y, 0, lo, f as u8);
        }
        assert_eq!([0, 1, 2, 3].map(|op| y.op_freq(2, op)), [4 << 11 | 1081; 4], "normal mode");
        for mode in [0x40, 0x80, 0xC0] {
            set(&mut y, 0, 0x27, mode);
            assert_eq!([0, 1, 2, 3].map(|op| y.op_freq(2, op)), [0x900, 0xA00, 0xB00, 4 << 11 | 1081]);
            assert_eq!(y.op_freq(1, 0), 0, "channel 3 only");
        }
        // port 1's $A8-$AE are no frequencies
        set(&mut y, 1, 0xAC, 0x0F);
        set(&mut y, 1, 0xA8, 0xFF);
        assert_eq!(y.op_freq(5, 2), 0);
        assert_eq!(y.op_freq(2, 2), 0xB00);
        // the operators' phases follow
        set(&mut y, 0, 0x27, 0x40);
        for op in 0..4 {
            set(&mut y, 0, 0x32 + OP_OFFSET[op], 0x01);
        }
        samples(&mut y, 1);
        assert_eq!(y.slots[8].phase, (0x100 << 1) >> 1);
        assert_eq!(y.slots[9].phase, (0x200 << 1) >> 1);
        assert_eq!(y.slots[10].phase, (0x300 << 1) >> 1);
        assert_eq!(y.slots[11].phase, 8648);
    }

    #[test]
    fn pm_reaches_the_phase_through_the_channels_fms() {
        let mut y = ym2612();
        freq(&mut y, 0, 0, 0x7FF);
        set(&mut y, 0, 0x30, 0x01);
        set(&mut y, 0, 0xB4, 0x07);
        y.lfo.counter = 7 << 2;
        assert_eq!(y.phase_increment(0, 0), 94 >> 1, "2047 + 95, wrapped at 11 bits");
        y.lfo.counter = 23 << 2;
        assert_eq!(y.phase_increment(0, 0), (0x7FF - 95) >> 1);
        set(&mut y, 0, 0xB4, 0x00);
        assert_eq!(y.phase_increment(0, 0), 0x7FF >> 1);
    }

    #[test]
    fn the_lfo_steps_at_the_end_of_each_sample() {
        let mut y = ym2612();
        set(&mut y, 0, 0x22, 0x08 | 7); // 5 samples a step
        samples(&mut y, 5 * 3);
        assert_eq!(y.lfo.counter, 3);
        for _ in 0..SAMPLE_TICKS - 1 {
            y.tick();
        }
        assert_eq!(y.lfo.counter, 3);
        set(&mut y, 0, 0x22, 0);
        y.tick();
        assert_eq!(y.lfo.counter, 0, "disabled: held at 0");
    }

    #[test]
    fn save_and_restore_mid_sample_replay_the_phases_and_lfo() {
        let mut a = ym2612();
        set(&mut a, 0, 0x22, 0x08 | 6);
        set(&mut a, 0, 0x27, 0x40);
        for ch in 0..6 {
            freq(&mut a, ch, ch, 600 + 211 * ch as u16);
            let (p, c) = (ch / 3, ch % 3);
            for op in 0..4 {
                set(&mut a, p, 0x30 + OP_OFFSET[op] + c, (op as u8 * 3 + ch) << 4 & 0x70 | (op as u8 + ch) & 15);
            }
            set(&mut a, p, 0xB4 + c, ch + 1 | 0x30);
            for op in 0..4 {
                let r = OP_OFFSET[op] + c;
                set(&mut a, p, 0x50 + r, (ch % 4) << 6 | (10 + ch * 3 + op as u8));
                set(&mut a, p, 0x60 + r, 0x80 | (8 + op as u8 * 2));
                set(&mut a, p, 0x70 + r, 4 + ch);
                set(&mut a, p, 0x80 + r, (op as u8 * 4) << 4 | (3 + ch));
                set(&mut a, p, 0x90 + r, if op == 1 { 8 + ch } else { 0 });
            }
            set(&mut a, 0, 0x28, [0, 1, 2, 4, 5, 6][ch as usize] | 0xF0);
        }
        set(&mut a, 0, 0xAD, 0x22);
        set(&mut a, 0, 0xA9, 0x45);
        set(&mut a, 0, 0xAE, 0x13);
        set(&mut a, 0, 0xAA, 0x9C);
        set(&mut a, 0, 0xAC, 0x1A); // latched, not yet applied
        for _ in 0..30 * SAMPLE_TICKS + 61 {
            a.tick();
        }
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = ym2612();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(a, b);
        set(&mut a, 0, 0xA8, 0x77);
        set(&mut b, 0, 0xA8, 0x77);
        for n in 0..400 * SAMPLE_TICKS + 3 {
            if n == 200 * SAMPLE_TICKS + 50 {
                set(&mut a, 0, 0x28, 0x01); // channel 2 keyed off mid-sample
                set(&mut b, 0, 0x28, 0x01);
            }
            a.tick();
            b.tick();
            assert_eq!(a.key_edges(), b.key_edges());
            assert_eq!(
                [0, 1, 2, 3, 4, 5].map(|ch| a.channel_output(ch)),
                [0, 1, 2, 3, 4, 5].map(|ch| b.channel_output(ch))
            );
        }
        assert_eq!(a, b);
        assert!(a.slots.iter().filter(|s| s.out != 0).count() >= 12, "operators sounding");
        assert!((0..6).filter(|&ch| a.channel_output(ch) != 0).count() >= 3, "channels sounding");
        assert!(a.slots.iter().any(|s| s.att != 0 && s.att != slot::MAX_ATT), "envelopes mid-way");
        assert_eq!(a.slots[4].eg, slot::EgPhase::Release);
        assert_ne!(a.lfo.counter, 0);
        // (SSG-EG modes 8 and 12 on operator 2 can hold a phase at 0 while a slow attack is above $200)
        assert!(a.slots.iter().filter(|s| s.phase != 0).count() >= 20);
    }

    #[test]
    fn the_eg_counter_counts_once_every_third_sample() {
        let mut y = ym2612();
        assert_eq!(y.eg_counter, 1);
        samples(&mut y, 1);
        assert_eq!(y.eg_counter, 2, "the first sample is an EG clock");
        samples(&mut y, 2);
        assert_eq!(y.eg_counter, 2);
        samples(&mut y, 1);
        assert_eq!(y.eg_counter, 3);
        samples(&mut y, 300);
        assert_eq!(y.eg_counter, 103);
        // 12 bits with 4095 values: from 4095 back to 1
        samples(&mut y, (4095 - 103) * 3);
        assert_eq!(y.eg_counter, 4095);
        samples(&mut y, 3);
        assert_eq!(y.eg_counter, 1);
    }

    #[test]
    fn a_key_write_mid_sample_keys_on_only_the_later_slots() {
        let mut y = ym2612();
        for op in 0..4 {
            set(&mut y, 0, 0x50 + OP_OFFSET[op], 0x1F); // AR 31: at 0 on key on
        }
        // channel 1's operators run at slots 0 (op 1), 6 (op 3), 12 (op 2) and 18 (op 4)
        for _ in 0..7 * PRESCALER as u32 {
            y.tick();
        }
        set(&mut y, 0, 0x28, 0xF0);
        for _ in 7 * PRESCALER as u32..SAMPLE_TICKS {
            y.tick();
        }
        assert_eq!(y.key_edges(), (0b1010, 0), "operators 2 and 4 this sample");
        assert_eq!([0, 1, 2, 3].map(|op| y.slots[op].att), [MAX, 0, MAX, 0]);
        samples(&mut y, 1);
        assert_eq!(y.key_edges(), (0b0101, 0), "operators 1 and 3 the next");
        assert!(y.slots[..4].iter().all(|s| s.att == 0 && s.key));
        samples(&mut y, 1);
        assert_eq!(y.key_edges(), (0, 0));
        // key off operator 3 alone: an off edge, and the release
        set(&mut y, 0, 0x28, 0xB0);
        samples(&mut y, 1);
        assert_eq!(y.key_edges(), (0, 0b0100));
        assert_eq!(y.slots[2].eg, slot::EgPhase::Release);
        // the edges of a channel on port 1: channel 5 is bits 16-19
        set(&mut y, 0, 0x28, 0x15);
        samples(&mut y, 1);
        assert_eq!(y.key_edges(), (1 << 16, 0));
    }

    const MAX: u16 = slot::MAX_ATT;

    #[test]
    fn csms_one_sample_key_on_is_an_edge_each_way() {
        // timer A at 1022 overflows at the end of every second sample
        let mut y = timer_a(1022, 0x80 | 0x01);
        for op in 0..4 {
            set(&mut y, 0, 0x52 + OP_OFFSET[op], 0x1F);
            set(&mut y, 0, 0x82 + OP_OFFSET[op], 0x0F); // RR 15
        }
        samples(&mut y, 2);
        assert_eq!(y.key(2), 0xF);
        assert_eq!(y.key_edges(), (0, 0), "the overflow is at the sample's end");
        for _ in 0..2 {
            samples(&mut y, 1);
            assert_eq!(y.key_edges(), (0xF << 8, 0), "keyed on for the sample after it");
            assert!(y.slots[8..12].iter().all(|s| s.att == 0));
            samples(&mut y, 1);
            assert_eq!(y.key_edges(), (0, 0xF << 8), "then off");
            assert!(y.slots[8..12].iter().all(|s| s.eg == slot::EgPhase::Release));
        }
        // with the program's key on as well, the overflows make no edges
        set(&mut y, 0, 0x28, 0xF2);
        samples(&mut y, 1);
        assert_eq!(y.key_edges(), (0xF << 8, 0));
        for _ in 0..4 {
            samples(&mut y, 1);
            assert_eq!(y.key_edges(), (0, 0));
        }
    }

    #[test]
    fn the_attenuation_combines_the_envelope_tl_and_am() {
        let mut y = ym2612();
        set(&mut y, 0, 0x22, 0x08);
        set(&mut y, 1, 0xB5, 0x30); // channel 5: AMS 3
        set(&mut y, 1, 0x51, 0x1F); // op 1: AR 31
        set(&mut y, 1, 0x41, 0x10); // TL 16
        set(&mut y, 0, 0x28, 0x15);
        assert_eq!(y.attenuation(4, 0), MAX, "not keyed on yet");
        samples(&mut y, 1);
        assert_eq!(y.attenuation(4, 0), 16 << 3);
        y.lfo.counter = 0x40;
        assert_eq!(y.attenuation(4, 0), 16 << 3, "AM off");
        set(&mut y, 1, 0x61, 0x80);
        assert_eq!(y.attenuation(4, 0), 16 << 3, "AM on, at the triangle's trough");
        set(&mut y, 1, 0x61, 0x00);
        y.lfo.counter = 0;
        set(&mut y, 1, 0x61, 0x80);
        assert_eq!(y.attenuation(4, 0), (16 << 3) + 126, "AM on, at AMS 3's peak");
        set(&mut y, 1, 0x41, 0x7F);
        assert_eq!(y.attenuation(4, 0), MAX, "saturated");
    }

    #[test]
    fn key_scaling_takes_channel_3s_operator_frequencies() {
        let mut y = ym2612();
        freq(&mut y, 2, 0, 0);
        set(&mut y, 0, 0xAD, 7 << 3 | 7); // operator 1's frequency in special mode: key code 31
        set(&mut y, 0, 0xA9, 0xFF);
        set(&mut y, 0, 0x52, 0xC1); // KS 3, AR 1
        assert_eq!(y.envelope(2, 0).rate(1), 2);
        set(&mut y, 0, 0x27, 0x40);
        assert_eq!(y.envelope(2, 0).rate(1), 2 + 31);
        assert_eq!(y.envelope(2, 3).kc, 0, "operator 4 keeps $A2");
    }

    /// Channel 1 with algorithm and feedback `b0`, its operators keyed on at once (AR 31, no decay)
    /// at TLs `tl`, no frequency, and then held at phases `phase` (top 10 bits): a sample after the
    /// key on, at a sample's start.
    fn held(b0: u8, tl: [u8; 4], phase: [u32; 4]) -> Opn {
        let mut y = ym2612();
        set(&mut y, 0, 0xB0, b0);
        for op in 0..4 {
            set(&mut y, 0, 0x50 + OP_OFFSET[op], 0x1F);
            set(&mut y, 0, 0x40 + OP_OFFSET[op], tl[op]);
        }
        set(&mut y, 0, 0x28, 0xF0);
        samples(&mut y, 1);
        for op in 0..4 {
            y.slots[op].phase = phase[op] << 10;
        }
        assert_eq!((y.slot, y.prescale), (0, 0));
        y
    }

    fn outputs(y: &Opn) -> [i16; 4] {
        [0, 1, 2, 3].map(|op| y.operator_output(0, op))
    }

    #[test]
    fn algorithm_7_sums_four_carriers_at_the_samples_end() {
        // peaks and troughs at 6 dB steps: 4084, 4084, -2042 and -1021
        let mut y = held(7, [8, 8, 16, 24], [256, 256, 768, 768]);
        let before = y.channel_output(0);
        for _ in 0..SAMPLE_TICKS - 1 {
            y.tick();
            assert_eq!(y.channel_output(0), before, "a sample's output, not a tick's");
        }
        y.tick();
        assert_eq!(outputs(&y), [4084, 4084, -2042, -1021]);
        assert_eq!(y.channel_output(0), 4084 + 4084 - 2042 - 1021);
        assert_eq!(y.channel_output(1), 0, "channel 2 silent");
        // four peaks clamp to 14 bits
        let mut y = held(7, [0; 4], [256; 4]);
        samples(&mut y, 1);
        assert_eq!(outputs(&y), [8168; 4]);
        assert_eq!(y.channel_output(0), 0x1FFF);
        let mut y = held(7, [0; 4], [768; 4]);
        samples(&mut y, 1);
        assert_eq!(y.channel_output(0), -0x2000);
    }

    #[test]
    fn algorithm_0s_chain_takes_operator_2_a_sample_late() {
        // 1 → 2 → 3 → 4, operators 1 and 2 silent to start with
        let mut y = held(0, [127, 127, 0, 0], [256, 0, 0, 0]);
        samples(&mut y, 2);
        let o3 = slot::output(0, 0, 0);
        let o4 = slot::output(0, slot::modulation(o3 as i32), 0);
        assert_eq!(outputs(&y), [0, 0, o3, o4]);
        assert_eq!(y.channel_output(0), o4, "operator 4 alone is heard");
        // operators 1 and 2 sound from this sample
        set(&mut y, 0, 0x40, 0);
        set(&mut y, 0, 0x48, 0);
        samples(&mut y, 1);
        // operator 2 reads operator 1 of this sample (12 slots before it)
        let o2 = slot::output(0, slot::modulation(8168), 0);
        // operator 3 (slot 6) reads operator 2 of the previous sample: still silent
        assert_eq!(outputs(&y), [8168, o2, o3, o4], "operator 3 not modulated yet");
        samples(&mut y, 1);
        // now it is, and operator 4 reads operator 3 of the same sample
        let o3 = slot::output(0, slot::modulation(o2 as i32), 0);
        let o4 = slot::output(0, slot::modulation(o3 as i32), 0);
        assert_ne!(o3, slot::output(0, 0, 0));
        assert_eq!(outputs(&y), [8168, o2, o3, o4]);
        assert_eq!(y.channel_output(0), o4);
    }

    #[test]
    fn algorithm_3s_operator_4_reads_operator_2_a_sample_late_and_operator_3_at_once() {
        // (1 → 2) + 3 → 4: all silent but operator 4, then 2 and 3 sound in the same sample
        let mut y = held(3, [127, 127, 127, 0], [0, 256, 256, 0]);
        samples(&mut y, 1);
        set(&mut y, 0, 0x48, 0);
        set(&mut y, 0, 0x44, 0);
        samples(&mut y, 1);
        let o2 = slot::output(256 << 10, 0, 0);
        assert_eq!(o2, 8168);
        // operator 3 (slot 6) is out at slot 18, operator 2 (slot 12) only at the next sample's 0
        assert_eq!(y.operator_output(0, 3), slot::output(0, slot::modulation(8168), 0));
        samples(&mut y, 1);
        assert_eq!(y.operator_output(0, 3), slot::output(0, slot::modulation(8168 + 8168), 0));
    }

    #[test]
    fn feedback_7_bends_operator_1s_sine_and_0_leaves_it() {
        for fb in [0, 7] {
            let mut y = ym2612();
            freq(&mut y, 0, 4, 1081);
            set(&mut y, 0, 0x30, 0x01);
            set(&mut y, 0, 0xB0, fb << 3 | 7);
            set(&mut y, 0, 0x50, 0x1F);
            for op in 1..4 {
                set(&mut y, 0, 0x40 + OP_OFFSET[op], 127);
            }
            set(&mut y, 0, 0x28, 0x10);
            let mut outs: Vec<i16> = vec![];
            let mut bent = 0;
            for _ in 0..200 {
                samples(&mut y, 1);
                // the phase the output used: before this sample's step
                let phase = y.slots[0].phase.wrapping_sub(8648) & 0xFFFFF;
                let n = outs.len();
                let last = |k: usize| if n >= k { outs[n - k] } else { 0 };
                let fbm = slot::feedback(last(1), last(2), fb);
                assert_eq!(y.operator_output(0, 0), slot::output(phase, fbm, 0), "fb {fb}, sample {n}");
                assert_eq!(y.channel_output(0), y.operator_output(0, 0));
                if y.operator_output(0, 0) != slot::output(phase, 0, 0) {
                    bent += 1;
                }
                outs.push(y.operator_output(0, 0));
            }
            if fb == 0 {
                assert_eq!(bent, 0, "a sine");
            } else {
                assert!(bent > 150, "bent in {bent} of 200 samples");
            }
            assert!(outs.iter().any(|&o| o > 8000) && outs.iter().any(|&o| o < -8000));
        }
    }

    #[test]
    fn a_write_between_two_slots_of_a_channel_changes_only_the_later_one() {
        // algorithm 7, operators 1 and 4 at their peaks, TL 8: 4084 each
        let mut y = held(7, [8, 127, 127, 8], [256, 0, 0, 256]);
        samples(&mut y, 1);
        assert_eq!(y.channel_output(0), 4084 * 2);
        // between slot 0 (operator 1) and slot 18 (operator 4): TL 16 for both
        for _ in 0..10 * PRESCALER as u32 {
            y.tick();
        }
        set(&mut y, 0, 0x40, 16);
        set(&mut y, 0, 0x4C, 16);
        for _ in 10 * PRESCALER as u32..SAMPLE_TICKS {
            y.tick();
        }
        assert_eq!((y.operator_output(0, 0), y.operator_output(0, 3)), (4084, 2042));
        assert_eq!(y.channel_output(0), 4084 + 2042);
        samples(&mut y, 1);
        assert_eq!(y.channel_output(0), 2042 * 2);
        // the algorithm too: a change to 4 (carriers 2 and 4) after operator 1 ran this sample
        let mut y = held(7, [8, 127, 127, 8], [256, 0, 0, 256]);
        for _ in 0..PRESCALER {
            y.tick();
        }
        set(&mut y, 0, 0xB0, 4);
        for _ in PRESCALER as u32..SAMPLE_TICKS {
            y.tick();
        }
        // operator 1 was still heard in this sample; operator 4 now reads operator 3 (silent)
        assert_eq!(y.channel_output(0), 4084 + 4084);
        samples(&mut y, 1);
        assert_eq!(y.channel_output(0), 4084, "operator 4 alone");
    }
}
