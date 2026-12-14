//! The frame counter (the NESdev wiki's "APU Frame Counter"): it clocks the envelopes and the
//! triangle's linear counter on quarter frames, the length counters and sweeps on half frames, and
//! raises the frame IRQ at the end of the 4-step sequence unless inhibited. The steps are in
//! `timing.rs`, in CPU cycles after the counter is reset.
//!
//! $4017 `MI-- ----`: the 5-step mode, the IRQ inhibit. Setting the inhibit clears the IRQ flag at
//! once; the mode change and the counter's reset come 4 or 3 cycles later, on a get cycle
//! (`timing::FRAME_WRITE_DELAY`), and with the 5-step mode they clock a quarter and a half frame
//! then. Reading $4015 clears the flag.
//!
//! At power-on the counter runs the 4-step sequence with the IRQ allowed, reset on cycle 0.
//! ESTIMATE: the wiki's "CPU power up state" gives $4017 = $00 at power-on, the counter "as if"
//! written a few cycles before the first instruction; when exactly is not settled. MAME 0.276 and
//! Mesen2 2.1.1 agree only as far as tests/vm/nes/power.s looks: the flag reads set after the second
//! vertical blank.

use crate::nes::timing::{
    FRAME_IRQ_4, FRAME_PERIOD_4, FRAME_PERIOD_5, FRAME_STEPS_4, FRAME_STEPS_5, FRAME_WRITE_DELAY, GET_PARITY,
};
use crate::{Component, Reader, Writer};

/// What a cycle of the frame counter clocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clocks {
    pub quarter: bool,
    pub half: bool,
}

/// The frame counter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameCounter {
    pub five_step: bool,
    pub inhibit: bool,
    pub irq: bool,
    /// CPU cycles since the counter was reset.
    pub counter: u32,
    /// A $4017 write waiting to take effect: its value and the cycle it does.
    pub pending: Option<(u8, u64)>,
}

impl FrameCounter {
    /// A $4017 write in CPU cycle `cycle`.
    pub fn write(&mut self, v: u8, cycle: u64) {
        self.inhibit = v & 0x40 != 0;
        if self.inhibit {
            self.irq = false;
        }
        // the reset is made at the end of the cycle before its cycle 0 (see `tick`)
        let delay = FRAME_WRITE_DELAY[(cycle % 2 != GET_PARITY) as usize];
        self.pending = Some((v, cycle + delay - 1));
    }

    /// The end of CPU cycle `cycle`: what it clocks. The APU runs after the CPU's access in a cycle,
    /// and what the counter does on its cycle n is seen by the CPU's access in that cycle (a $4015
    /// read in the cycle the IRQ flag sets reads it set: Mesen2 2.1.1, tests/vm/nes/frameirq.s), so
    /// the counter works a cycle ahead: here it makes cycle `cycle + 1`'s step.
    pub fn tick(&mut self, cycle: u64) -> Clocks {
        if let Some((v, at)) = self.pending {
            if at == cycle {
                self.pending = None;
                self.five_step = v & 0x80 != 0;
                self.counter = 0;
                return Clocks { quarter: self.five_step, half: self.five_step };
            }
        }
        self.counter += 1;
        let (steps, period) =
            if self.five_step { (FRAME_STEPS_5, FRAME_PERIOD_5) } else { (FRAME_STEPS_4, FRAME_PERIOD_4) };
        let mut clocks = Clocks::default();
        if let Some(i) = steps.iter().position(|&s| s == self.counter) {
            clocks.quarter = true;
            clocks.half = i % 2 == 1;
        }
        if !self.five_step && !self.inhibit && FRAME_IRQ_4.contains(&self.counter) {
            self.irq = true;
        }
        if self.counter == period {
            self.counter = 0;
        }
        clocks
    }
}

impl Component for FrameCounter {
    fn save(&self, w: &mut Writer) {
        for b in [self.five_step, self.inhibit, self.irq, self.pending.is_some()] {
            w.bool(b);
        }
        w.u32(self.counter);
        let (v, at) = self.pending.unwrap_or((0, 0));
        w.u8(v);
        w.u64(at);
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in [&mut self.five_step, &mut self.inhibit, &mut self.irq] {
            *b = r.bool();
        }
        let has = r.bool();
        self.counter = r.u32();
        let (v, at) = (r.u8(), r.u64());
        self.pending = has.then_some((v, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cycles (from the reset) of each quarter and half clock and of the IRQ flag rising, over
    /// `cycles` cycles from a $4017 write of `v` in cycle 0.
    fn run(v: u8, cycles: u64) -> (Vec<u64>, Vec<u64>, Vec<u64>) {
        let mut f = FrameCounter::default();
        f.write(v, 0);
        // the tick that makes the sequence's cycle n is the n-th after this one
        let reset = FRAME_WRITE_DELAY[(GET_PARITY != 0) as usize] - 1;
        let (mut q, mut h, mut irq) = (vec![], vec![], vec![]);
        for c in 1..cycles {
            let was = f.irq;
            let k = f.tick(c);
            if c < reset {
                continue;
            }
            if k.quarter {
                q.push(c - reset);
            }
            if k.half {
                h.push(c - reset);
            }
            if f.irq && !was {
                irq.push(c - reset);
            }
            if f.irq && c - reset == 29830 {
                f.irq = false; // as a $4015 read would
            }
        }
        (q, h, irq)
    }

    #[test]
    fn the_4_step_sequence_and_its_irq() {
        let (q, h, irq) = run(0x00, 3 + 2 * 29830 + 10);
        assert_eq!(q, [7457, 14913, 22371, 29829, 29830 + 7457, 29830 + 14913, 29830 + 22371, 29830 + 29829]);
        assert_eq!(h, [14913, 29829, 29830 + 14913, 29830 + 29829]);
        assert_eq!(irq, [29828, 29830 + 29828]);
    }

    #[test]
    fn the_5_step_sequence_clocks_at_once_and_has_no_irq() {
        let (q, h, irq) = run(0x80, 3 + 37282 + 10);
        assert_eq!(q, [0, 7457, 14913, 22371, 37281]);
        assert_eq!(h, [0, 14913, 37281]);
        assert!(irq.is_empty());
    }

    #[test]
    fn the_write_takes_effect_4_or_3_cycles_later_and_the_inhibit_at_once() {
        let mut f = FrameCounter { irq: true, ..FrameCounter::default() };
        f.write(0xC0, 10);
        assert!(!f.irq);
        assert_eq!(f.pending, Some((0xC0, 10 + FRAME_WRITE_DELAY[(10 % 2 != GET_PARITY) as usize] - 1)));
        f.write(0x80, 11);
        assert_eq!(f.pending.unwrap().1, 11 + FRAME_WRITE_DELAY[(11 % 2 != GET_PARITY) as usize] - 1);
        assert_ne!(FRAME_WRITE_DELAY[0], FRAME_WRITE_DELAY[1]);
    }
}
