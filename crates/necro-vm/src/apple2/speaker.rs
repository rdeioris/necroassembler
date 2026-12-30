//! The Apple II's speaker (Apple II Reference Manual): one bit. Every access to $C030-$C03F, a
//! read or a write (a dummy cycle too), flips the cone; nothing else moves it. A tone is a program
//! clicking it every half period.
//!
//! **The sample**, every `timing::SAMPLE_CYCLES` cycles, is the cone's mean level over those
//! cycles (each cycle's level after its access), ±`SPEAKER_AMPLITUDE`, through a one-pole
//! DC-blocking high-pass, so a cone held at one side fades to silence as the real one does through
//! its capacitor. The filter's time constant is an ESTIMATE (`timing::DC_BLOCK_R`). It is integer
//! arithmetic, so every run (and every replay from a snapshot) is the same.

use super::timing::{DC_BLOCK_R, SAMPLE_CYCLES, SPEAKER_AMPLITUDE};
use crate::{Component, Reader, Writer};

/// The cone and the filter.
#[derive(Clone)]
pub struct Speaker {
    /// The cone's side: true = high (+).
    pub level: bool,
    /// Cycles high in the sample being made, and cycles counted in it.
    pub high: u32,
    pub counted: u32,
    /// The filter's last input and output.
    pub x: i32,
    pub y: i32,
    /// Toggles in the frame being drawn, and in the last complete one.
    pub toggles: u32,
    pub frame_toggles: u32,
    /// The cycle of the last toggle.
    pub last_toggle: Option<u64>,
    /// The sample the last cycle made, if it made one.
    pub sample: Option<(i16, i16)>,
}

impl Default for Speaker {
    fn default() -> Speaker {
        Speaker::new()
    }
}

impl Speaker {
    /// At power-on: the cone low, the filter settled there (silent).
    pub fn new() -> Speaker {
        Speaker {
            level: false,
            high: 0,
            counted: 0,
            x: -SPEAKER_AMPLITUDE,
            y: 0,
            toggles: 0,
            frame_toggles: 0,
            last_toggle: None,
            sample: None,
        }
    }

    /// An access to $C03x in cycle `cycle`.
    pub fn toggle(&mut self, cycle: u64) {
        self.level = !self.level;
        self.toggles += 1;
        self.last_toggle = Some(cycle);
    }

    /// The end of a cycle: count its level, and make a sample when one is due.
    pub fn step(&mut self) {
        self.high += self.level as u32;
        self.counted += 1;
        if self.counted as u64 == SAMPLE_CYCLES {
            let n = SAMPLE_CYCLES as i32;
            let x = (2 * self.high as i32 - n) * SPEAKER_AMPLITUDE / n;
            let y = x - self.x + ((self.y as i64 * DC_BLOCK_R as i64) >> 16) as i32;
            (self.x, self.y) = (x, y);
            let s = y.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            self.sample = Some((s, s));
            (self.high, self.counted) = (0, 0);
        }
    }

    /// A frame's picture is complete: its toggles are counted.
    pub fn end_frame(&mut self) {
        self.frame_toggles = self.toggles;
        self.toggles = 0;
    }

    /// The filter's output, the level the speaker is at now.
    pub fn output(&self) -> i32 {
        self.y
    }
}

impl Component for Speaker {
    fn save(&self, w: &mut Writer) {
        w.bool(self.level);
        w.u32(self.high);
        w.u32(self.counted);
        w.u32(self.x as u32);
        w.u32(self.y as u32);
        w.u32(self.toggles);
        w.u32(self.frame_toggles);
        w.bool(self.last_toggle.is_some());
        w.u64(self.last_toggle.unwrap_or(0));
    }

    fn restore(&mut self, r: &mut Reader) {
        self.level = r.bool();
        self.high = r.u32();
        self.counted = r.u32();
        self.x = r.u32() as i32;
        self.y = r.u32() as i32;
        self.toggles = r.u32();
        self.frame_toggles = r.u32();
        let some = r.bool();
        let c = r.u64();
        self.last_toggle = some.then_some(c);
        self.sample = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(s: &mut Speaker, cycles: u64, mut each: impl FnMut(u64, &mut Speaker)) -> Vec<i16> {
        let mut out = vec![];
        for c in 0..cycles {
            each(c, s);
            s.step();
            if let Some((l, r)) = s.sample.take() {
                assert_eq!(l, r);
                out.push(l);
            }
        }
        out
    }

    #[test]
    fn a_held_cone_fades_and_a_square_wave_swings_both_ways() {
        let mut s = Speaker::default();
        s.toggle(0);
        let held = samples(&mut s, 23 * 2000, |_, _| {});
        assert_eq!(held[0], SPEAKER_AMPLITUDE as i16 * 2, "the step: from -A to +A");
        assert!(held[443] < held[0] / 2 && held[443] > 0, "about e^-1 after 10 ms: {}", held[443]);
        assert!(held[1999].abs() < 50, "silent: {}", held[1999]);
        // a 1 kHz square wave: toggles every 510 cycles; the output is centred on 0
        let mut s = Speaker::default();
        let sq = samples(&mut s, 23 * 20_000, |c, s| {
            if c.is_multiple_of(510) {
                s.toggle(c)
            }
        });
        let tail = &sq[10_000..];
        let (lo, hi) = (*tail.iter().min().unwrap(), *tail.iter().max().unwrap());
        assert!(hi > 10_000 && lo < -10_000, "{lo}..{hi}");
        let mean: i64 = tail.iter().map(|&v| v as i64).sum::<i64>() / tail.len() as i64;
        assert!(mean.abs() < 300, "{mean}");
        assert_eq!(s.toggles, (23 * 20_000u64).div_ceil(510) as u32);
    }

    #[test]
    fn save_and_restore() {
        let mut a = Speaker::default();
        samples(&mut a, 1000, |c, s| {
            if c.is_multiple_of(37) {
                s.toggle(c)
            }
        });
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Speaker::default();
        b.restore(&mut Reader::new(&w.buf));
        let go = |c: u64, s: &mut Speaker| {
            if c.is_multiple_of(41) {
                s.toggle(c)
            }
        };
        assert_eq!(samples(&mut a, 5000, go), samples(&mut b, 5000, go));
    }
}
