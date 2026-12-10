//! The YM2612 (OPN2): its registers, the write path, the busy flag, timers A and B, the status
//! and channel 3's CSM key-on. Written from Yamaha's OPN/OPN2 application manuals and the sound
//! chapter of Sega's Genesis Software Manual.
//!
//! The chip takes the 68000's clock and [`Ym2612::tick`] is called once per 68000 tick. Its
//! prescaler divides that by [`PRESCALER`]; each prescaled cycle runs one of the [`SLOTS`]
//! operator slots (6 channels × 4 operators), so a sample takes [`SAMPLE_TICKS`] ticks. The slot
//! pipeline itself (phase, envelope, operators) comes with later tasks; here the pipeline only
//! keeps its position, which the timers count from.
//!
//! The chip has two ports, each an address register and a data register: an address write
//! selects one of the port's 256 registers, a data write sets it. Port 0 holds the global
//! registers $21-$2B (only there) and channels 1-3, port 1 channels 4-6. A data write makes the
//! chip busy for [`BUSY_TICKS`] ticks (32 internal cycles); the chip doesn't refuse writes while
//! busy, they land all the same: programs are expected to poll the busy bit.
//!
//! The timers count at the end of each sample, while their load bit in $27 is set:
//!
//! - Timer A, 10 bits ($24 bits 7-0 are its high 8 bits, $25 bits 1-0 its low 2), counts once a
//!   sample from the value loaded up to 1024, so it overflows after `1024 − A` samples.
//! - Timer B, 8 bits ($26), counts once every 16 samples up to 256: `(256 − B) × 16` samples.
//!
//! Setting a load bit (0 → 1) loads the timer with its period and starts it; clearing it stops
//! it. At an overflow a timer reloads and, if its enable bit is set, raises its flag in the
//! status; a 1 in a reset bit of $27 clears that flag. $27's bits 7-6 are channel 3's mode:
//! normal (0), special (1 and 3, its operators take their own frequencies) or CSM (2 only): in CSM
//! mode each timer A overflow keys channel 3's four operators on for one sample and off again.
//!
//! The status, read from any of the four addresses (port 1's read the same as port 0's): bit 7
//! busy, bit 1 timer B's flag, bit 0 timer A's.
//! ESTIMATE: the busy length, timer B's divider phase (restarted by a load here) and the status
//! read through port 1's addresses are not settled by the documentation (reasons in `timing.rs`);
//! Task 14 checks them against MAME and BlastEm.

use crate::genesis::timing::YM_BUSY_TICKS;
use crate::{Component, Reader, Writer};

/// 68000 ticks per prescaled cycle: one operator slot.
pub const PRESCALER: u8 = 6;
/// Operator slots per sample.
pub const SLOTS: u8 = 24;
/// 68000 ticks per sample.
pub const SAMPLE_TICKS: u32 = PRESCALER as u32 * SLOTS as u32;
/// Ticks a data write keeps the chip busy: 32 internal cycles.
pub const BUSY_TICKS: u16 = YM_BUSY_TICKS;
/// Samples per count of timer B.
pub const TIMER_B_DIVIDER: u8 = 16;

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
pub struct Ym2612 {
    /// The register each port selected last.
    pub addr: [u8; 2],
    /// The registers, by port.
    pub regs: [[u8; 256]; 2],
    /// Ticks into the current prescaled cycle (0-5).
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
}

impl Default for Ym2612 {
    fn default() -> Ym2612 {
        Ym2612 {
            addr: [0; 2],
            regs: [[0; 256]; 2],
            prescale: 0,
            slot: 0,
            busy: 0,
            timer_a: 0,
            timer_b: 0,
            timer_b_div: 0,
            flags: 0,
            key: [0; 6],
            csm_key: false,
        }
    }
}

impl Ym2612 {
    /// A byte written at address `port` (the low two bits of $4000-$4003): 0 and 2 select port 0's
    /// or port 1's register, 1 and 3 set it.
    pub fn write(&mut self, port: u8, v: u8) {
        let p = (port >> 1 & 1) as usize;
        if port & 1 == 0 {
            self.addr[p] = v;
            return;
        }
        let reg = self.addr[p];
        self.busy = BUSY_TICKS;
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
                    if let Some(ch) = ch {
                        self.key[ch] = v >> 4;
                    }
                }
                _ => {}
            }
        }
        self.regs[p][reg as usize] = v;
    }

    /// $27: a load bit going 0 → 1 loads its timer, a reset bit clears its flag.
    fn write_timer_control(&mut self, v: u8) {
        let old = self.regs[0][0x27];
        if v & 1 != 0 && old & 1 == 0 {
            self.timer_a = self.period_a();
        }
        if v & 2 != 0 && old & 2 == 0 {
            self.timer_b = self.period_b();
            self.timer_b_div = 0;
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

    /// One 68000 tick.
    pub fn tick(&mut self) {
        self.busy = self.busy.saturating_sub(1);
        self.prescale += 1;
        if self.prescale < PRESCALER {
            return;
        }
        self.prescale = 0;
        self.slot += 1;
        if self.slot == SLOTS {
            self.slot = 0;
            self.end_sample();
        }
    }

    /// A sample's end: CSM's key-on ends, the timers count.
    fn end_sample(&mut self) {
        self.csm_key = false;
        let control = self.regs[0][0x27];
        if control & 1 != 0 {
            self.timer_a += 1;
            if self.timer_a >= 1024 {
                self.timer_a = self.period_a();
                if control & 4 != 0 {
                    self.flags |= STATUS_TIMER_A;
                }
                if self.ch3_mode() == Ch3Mode::Csm {
                    self.csm_key = true;
                }
            }
        }
        if control & 2 != 0 {
            self.timer_b_div += 1;
            if self.timer_b_div == TIMER_B_DIVIDER {
                self.timer_b_div = 0;
                self.timer_b += 1;
                if self.timer_b >= 256 {
                    self.timer_b = self.period_b();
                    if control & 8 != 0 {
                        self.flags |= STATUS_TIMER_B;
                    }
                }
            }
        }
    }
}

impl Component for Ym2612 {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(y: &mut Ym2612, port: u8, reg: u8, v: u8) {
        y.write(port * 2, reg);
        y.write(port * 2 + 1, v);
    }

    fn samples(y: &mut Ym2612, n: u32) {
        for _ in 0..n * SAMPLE_TICKS {
            y.tick();
        }
    }

    /// Ticks until `status & bit` is set, up to `max`.
    fn ticks_until(y: &mut Ym2612, bit: u8, max: u32) -> Option<u32> {
        (1..=max).find(|_| {
            y.tick();
            y.status() & bit != 0
        })
    }

    fn timer_a(period: u16, control: u8) -> Ym2612 {
        let mut y = Ym2612::default();
        set(&mut y, 0, 0x24, (period >> 2) as u8);
        set(&mut y, 0, 0x25, (period & 3) as u8);
        set(&mut y, 0, 0x27, control);
        y
    }

    #[test]
    fn a_sample_is_24_slots_of_6_ticks() {
        assert_eq!(SAMPLE_TICKS, 144);
        let mut y = Ym2612::default();
        for _ in 0..6 * 5 + 2 {
            y.tick();
        }
        assert_eq!((y.slot, y.prescale), (5, 2));
        samples(&mut y, 1);
        assert_eq!((y.slot, y.prescale), (5, 2), "a sample later, the same place");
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
        let mut y = Ym2612::default();
        set(&mut y, 0, 0x26, 0xFF);
        set(&mut y, 0, 0x27, 0x0A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(16 * SAMPLE_TICKS));
        let mut y = Ym2612::default();
        set(&mut y, 0, 0x26, 0xFD); // three counts
        set(&mut y, 0, 0x27, 0x0A);
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 100 * SAMPLE_TICKS), Some(3 * 16 * SAMPLE_TICKS));
        assert_eq!(y.status() & STATUS_TIMER_A, 0);
        let mut y = Ym2612::default();
        set(&mut y, 0, 0x27, 0x0A); // 0: 256 counts
        assert_eq!(ticks_until(&mut y, STATUS_TIMER_B, 5000 * SAMPLE_TICKS), Some(256 * 16 * SAMPLE_TICKS));
    }

    #[test]
    fn the_reset_bits_clear_only_their_own_flag() {
        let mut y = Ym2612::default();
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
        let mut y = Ym2612::default();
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
        let mut y = Ym2612::default();
        set(&mut y, 0, 0x24, 0xFF);
        set(&mut y, 0, 0x25, 0x03);
        set(&mut y, 1, 0x27, 0x05);
        set(&mut y, 1, 0x28, 0xF0);
        samples(&mut y, 2);
        assert_eq!((y.status() & 3, y.key(0)), (0, 0));
    }

    #[test]
    fn key_on_sets_the_operators_of_the_channel() {
        let mut y = Ym2612::default();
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
        let mut a = Ym2612::default();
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
        let mut b = Ym2612::default();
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
}
