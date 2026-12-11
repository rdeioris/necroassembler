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

pub mod patches;
pub mod slot;

use crate::{Component, Reader, Writer};
use slot::Slot;

/// Z80 ticks per slot.
pub const SLOT_TICKS: u8 = 4;
/// Operator slots per sample.
pub const SLOTS: u8 = 18;
/// Z80 ticks per sample.
pub const SAMPLE_TICKS: u32 = SLOT_TICKS as u32 * SLOTS as u32;
/// Ticks the manual asks for after an address write, and after a data write.
pub const ADDR_WAIT: u16 = 12;
pub const DATA_WAIT: u16 = 84;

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
    /// The global counter: once a sample, at its end. The vibrato and the envelope read it.
    pub counter: u16,
    /// The operator slots, by channel × 2 + (0 modulator, 1 carrier).
    pub slots: [Slot; 18],
    /// Ticks since the last write (saturating), and whether it was a data write.
    since_write: u16,
    last_data: bool,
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

    /// The patch channel `ch` plays.
    pub fn patch(&self, ch: usize) -> [u8; 8] {
        match self.instrument(ch) {
            0 => self.user_patch(),
            i => patches::INSTRUMENTS[i as usize - 1],
        }
    }

    /// The LFO's vibrato position (0-7): the global counter's bits 12-10, a step every 1024
    /// samples.
    pub fn pm_step(&self) -> u8 {
        (self.counter >> 10 & 7) as u8
    }

    /// The phase step of channel `ch`'s operator (`car` the carrier) now: its channel's frequency,
    /// its MULTI and, with its VIB bit, the vibrato.
    pub fn phase_increment(&self, ch: usize, car: bool) -> u32 {
        let op = patches::operator(&self.patch(ch), car);
        let fnum = self.fnum(ch);
        let pm = if op.vib { slot::pm_offset(fnum, self.pm_step()) } else { 0 };
        slot::phase_increment(fnum, self.block(ch), op.mul, pm)
    }

    /// Run pipeline slot `slot`: its operator's phase advances by a sample's step.
    fn step_slot(&mut self, slot: u8) {
        let (ch, car) = Self::slot_order(slot);
        let inc = self.phase_increment(ch, car);
        self.slots[ch * 2 + car as usize].step_phase(inc);
    }

    /// One Z80 tick; true if it ended a sample.
    pub fn tick(&mut self) -> bool {
        self.since_write = self.since_write.saturating_add(1);
        self.prescale += 1;
        if self.prescale < SLOT_TICKS {
            return false;
        }
        self.prescale = 0;
        self.step_slot(self.slot);
        self.slot += 1;
        if self.slot == SLOTS {
            self.slot = 0;
            self.counter = self.counter.wrapping_add(1);
            return true;
        }
        false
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
        y.slots = [Slot::default(); 18];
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
        let at = |y: &mut Ym2413, counter: u16| {
            y.counter = counter;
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
}
