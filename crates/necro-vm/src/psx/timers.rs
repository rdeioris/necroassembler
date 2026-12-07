//! The 3 timers (1F801100h + 10h each: count, mode, target). Mode bits:
//! 0 sync enable, 1-2 sync mode, 3 reset at target (else after FFFFh), 4 IRQ at target,
//! 5 IRQ at FFFFh, 6 repeat (else one-shot), 7 toggle (else pulse), 8-9 clock source,
//! 10 IRQ line (0 = requesting), 11 reached target, 12 reached FFFFh (both cleared by reading).
//! Writing the mode resets the count to 0. Sources: timer 0 counts the CPU clock or the dot
//! clock, timer 1 the CPU clock or hblanks, timer 2 the CPU clock or the CPU clock / 8.
//! Sync: timers 0 and 1 against hblank and vblank (0 pause in blank, 1 reset at blank start,
//! 2 reset at blank start and run only in blank, 3 wait for a blank then run freely); timer 2:
//! modes 0 and 3 stop it.

use super::irq::{Irq, TIMER0};
use super::video::Video;
use crate::{Component, Lane, Reader, Trace, Writer};

#[derive(Default, Clone)]
pub struct Timer {
    pub value: u32,
    pub mode: u32,
    pub target: u32,
    fired: bool,
    div8: u32,
}

#[derive(Default, Clone)]
pub struct Timers {
    pub t: [Timer; 3],
}

const SOURCES: [[&str; 4]; 3] = [
    ["CPU clock", "dot clock", "CPU clock", "dot clock"],
    ["CPU clock", "hblank", "CPU clock", "hblank"],
    ["CPU clock", "CPU clock", "CPU clock / 8", "CPU clock / 8"],
];

impl Timers {
    pub fn read(&mut self, off: u32) -> u32 {
        let i = (off >> 4) as usize;
        if i > 2 {
            return 0;
        }
        let t = &mut self.t[i];
        match off & 0xF {
            0 => t.value,
            4 => {
                let m = t.mode;
                t.mode &= !(3 << 11);
                m
            }
            8 => t.target,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        let i = (off >> 4) as usize;
        if i > 2 {
            return;
        }
        let t = &mut self.t[i];
        match off & 0xF {
            0 => t.value = v & 0xFFFF,
            4 => {
                t.mode = (v & 0x3FF) | (1 << 10);
                t.value = 0;
                t.fired = false;
                t.div8 = 0;
            }
            8 => t.target = v & 0xFFFF,
            _ => {}
        }
    }

    pub fn tick(&mut self, v: &Video, irq: &mut Irq, c: u64, trace: &mut Trace) {
        for (i, t) in self.t.iter_mut().enumerate() {
            let m = t.mode;
            let (blank, start) = match i {
                0 => (v.hblank, v.hblank_start),
                1 => (v.vblank, v.vblank_start),
                _ => (false, false),
            };
            let mut run = true;
            if m & 1 != 0 {
                match (i, (m >> 1) & 3) {
                    (0 | 1, 0) => run = !blank,
                    (0 | 1, 1) => {
                        if start {
                            t.value = 0;
                        }
                    }
                    (0 | 1, 2) => {
                        if start {
                            t.value = 0;
                        }
                        run = blank;
                    }
                    (0 | 1, _) => {
                        if start {
                            t.mode &= !1;
                        } else {
                            run = false;
                        }
                    }
                    (_, 0 | 3) => run = false,
                    _ => {}
                }
            }
            if !run {
                continue;
            }
            let src = (m >> 8) & 3;
            let n = match (i, src) {
                (0, 1 | 3) => v.dots,
                (1, 1 | 3) => v.hblank_start as u32,
                (2, 2 | 3) => {
                    t.div8 += 1;
                    if t.div8 == 8 {
                        t.div8 = 0;
                        1
                    } else {
                        0
                    }
                }
                _ => 1,
            };
            if trace.enabled {
                let (value, target) = (t.value, t.target);
                trace.span(Lane::Timer(i as u8), c, "count", m as u64, || {
                    format!("timer {i}: {} from {value}, target {target}", SOURCES[i][src as usize])
                });
            }
            for _ in 0..n {
                t.count(i, irq, c, trace);
            }
        }
    }
}

impl Timer {
    fn count(&mut self, i: usize, irq: &mut Irq, c: u64, trace: &mut Trace) {
        self.value = (self.value + 1) & 0xFFFF;
        let mut hit = false;
        if self.value == self.target {
            self.mode |= 1 << 11;
            hit |= self.mode & (1 << 4) != 0;
            if self.mode & (1 << 3) != 0 {
                self.value = 0;
            }
        }
        if self.value == 0xFFFF {
            self.mode |= 1 << 12;
            hit |= self.mode & (1 << 5) != 0;
        }
        if hit && (self.mode & (1 << 6) != 0 || !self.fired) {
            self.fired = true;
            if self.mode & (1 << 7) != 0 {
                self.mode ^= 1 << 10;
            } else {
                self.mode &= !(1 << 10);
            }
            if self.mode & (1 << 10) == 0 {
                irq.raise(TIMER0 + i, c, trace);
            }
            if self.mode & (1 << 7) == 0 {
                self.mode |= 1 << 10; // a pulse: back at once
            }
        }
    }
}

impl Component for Timers {
    fn save(&self, w: &mut Writer) {
        for t in &self.t {
            w.u32(t.value);
            w.u32(t.mode);
            w.u32(t.target);
            w.bool(t.fired);
            w.u32(t.div8);
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        for t in &mut self.t {
            t.value = r.u32();
            t.mode = r.u32();
            t.target = r.u32();
            t.fired = r.bool();
            t.div8 = r.u32();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::irq::{Irq, TIMER0};
    use crate::Trace;

    /// Runs the timers for `cycles` cycles against a video timing that starts at line 0.
    fn run(ts: &mut Timers, irq: &mut Irq, cycles: u64) {
        let mut v = Video::default();
        let mut t = Trace::default();
        for c in 0..cycles {
            v.tick(8, (16, 256), c, &mut t);
            ts.tick(&v, irq, c, &mut t);
        }
    }

    #[test]
    fn timer2_counts_the_clock_divided_by_8_and_interrupts_at_its_target() {
        let mut ts = Timers::default();
        let mut irq = Irq::default();
        ts.write(0x28, 99); // target
        ts.write(0x24, (2 << 8) | (1 << 3) | (1 << 4) | (1 << 6)); // /8, reset at target, IRQ at target, repeat
        run(&mut ts, &mut irq, 8 * 99 - 1); // 98 counts
        assert_eq!(irq.stat, 0, "not yet");
        run(&mut ts, &mut irq, 1); // the 99th
        assert_eq!(irq.stat, 1 << (TIMER0 + 2));
        assert_eq!(ts.read(0x20), 0, "reset at the target");
        assert_ne!(ts.read(0x24) & (1 << 11), 0, "reached target");
        assert_eq!(ts.read(0x24) & (1 << 11), 0, "cleared by reading");
    }

    #[test]
    fn one_shot_fires_once() {
        let mut ts = Timers::default();
        let mut irq = Irq::default();
        ts.write(0x08, 10);
        ts.write(0x04, (1 << 3) | (1 << 4)); // reset at target, IRQ at target, one-shot
        run(&mut ts, &mut irq, 25);
        assert_eq!(irq.stat, 1 << TIMER0);
        irq.write(0, 0);
        run(&mut ts, &mut irq, 25);
        assert_eq!(irq.stat, 0);
    }

    #[test]
    fn timer1_can_count_hblanks() {
        let mut ts = Timers::default();
        let mut irq = Irq::default();
        ts.write(0x14, 1 << 8);
        run(&mut ts, &mut irq, 571_212);
        assert!((ts.read(0x10) as i64 - 263).abs() <= 1);
    }
}
