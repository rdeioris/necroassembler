//! The SPU's noise generator (psx-spx, "SPU Noise Generator"): one 16-bit level for all voices,
//! clocked by SPUCNT bits 8-9 (step 4..7) and 10-13 (shift). Each tick the timer goes down by the
//! step; when it goes below 0 the level shifts left taking in bit 15 xor 12 xor 11 xor 10 xor 1,
//! and the timer goes up by 20000h >> shift (twice if needed). Starts at level 0, timer 0.

use crate::{Reader, Writer};

/// The noise level and its timer.
#[derive(Clone, Copy, Default, Debug)]
pub struct Noise {
    /// The current noise sample.
    pub level: i16,
    timer: i32,
}

impl Noise {
    /// One sample's worth of noise clocking, with the SPUCNT register's step and shift.
    pub fn tick(&mut self, spucnt: u16) {
        let step = 4 + ((spucnt >> 8) & 3) as i32;
        let shift = ((spucnt >> 10) & 15) as u32;
        self.timer -= step;
        if self.timer < 0 {
            let l = self.level as u16;
            let parity = ((l >> 15) ^ (l >> 12) ^ (l >> 11) ^ (l >> 10) ^ 1) & 1;
            self.level = ((l << 1) | parity) as i16;
            self.timer += 0x20000 >> shift;
            if self.timer < 0 {
                self.timer += 0x20000 >> shift;
            }
        }
    }

    /// Writes the state to a save state.
    pub fn save(&self, w: &mut Writer) {
        w.u16(self.level as u16);
        w.u32(self.timer as u32);
    }

    /// Reads the state back from a save state.
    pub fn restore(&mut self, r: &mut Reader) {
        self.level = r.u16() as i16;
        self.timer = r.u32() as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_shifts_in_the_parity_when_its_timer_runs_out() {
        // shift 15 (bits 10-13 = Fh), step 0 (4): the timer reloads with 20000h >> 15 = 4, so
        // each tick goes 0 - 4 < 0, shifts, and comes back to 0. Level 0 takes in parity 1.
        let mut n = Noise::default();
        let levels: Vec<i16> = (0..3).map(|_| { n.tick(0x3C00); n.level }).collect();
        assert_eq!(levels, vec![1, 3, 7]);
        // shift 14: reload 8, so it shifts every other tick
        let mut n = Noise::default();
        let levels: Vec<i16> = (0..4).map(|_| { n.tick(0x3800); n.level }).collect();
        assert_eq!(levels, vec![1, 1, 3, 3]);
    }
}
