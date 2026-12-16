//! The SID's filter and its routing (the 6581 datasheet: $D415-$D418).
//!
//! - $D415 bits 0-2 and $D416: FC, the 11-bit cutoff.
//! - $D417: bits 4-7 the resonance; bits 0-2 route voices 1-3 through the filter, bit 3 the
//!   external input (nothing is plugged in: 0).
//! - $D418: bit 4 low-pass, bit 5 band-pass, bit 6 high-pass (their outputs summed: LP + HP is a
//!   notch); bit 7 "3 OFF" takes voice 3 off the unfiltered path (it is still heard if routed
//!   through the filter); bits 0-3 the volume.
//!
//! **The filter** is a two-integrator state-variable filter, as the chip's is, stepped every cycle
//! (at 985,248 Hz the step is far below its cutoffs, so the plain form is stable):
//!
//! ```text
//! lp += f × bp;  hp = in - lp - q × bp;  bp += f × hp
//! ```
//!
//! with f = 2π × cutoff / 985,248 and q = 1 / Q. The arithmetic is f64 (exact IEEE operations, no
//! library functions), so every run is the same.
//!
//! **The cutoff** (`CUTOFF_CURVE`, ESTIMATE): the datasheet gives a range of 30 Hz to 12 kHz,
//! linear in FC for its capacitors, but the 6581's curve isn't: it is commonly described as near
//! 200 Hz over the lowest quarter of FC, then rising steeply to about 12 kHz, and as differing from
//! chip to chip by up to a factor of 2. The curve here is fitted by hand to that description, not
//! taken from any one publication's measurements.
//!
//! **The resonance** (ESTIMATE): Q from 0.707 (0) to 2.0 (15), linearly. The datasheet says only
//! that it peaks the cutoff; the 6581's real curve is not documented.

use super::super::timing::CPU_HZ;

/// ESTIMATE, hand-fitted (see above): the 6581's cutoff in Hz at FC = 0, 256, ..., 2048
/// (piecewise linear between).
pub const CUTOFF_CURVE: [f64; 9] = [220.0, 260.0, 400.0, 800.0, 1800.0, 3500.0, 6000.0, 9000.0, 12000.0];
/// ESTIMATE: Q at resonance 0 and 15.
pub const Q_MIN: f64 = 0.707;
pub const Q_MAX: f64 = 2.0;

/// The filter's settings and its two integrators.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    /// FC, 11 bits.
    pub fc: u16,
    /// $D417 and $D418 as written.
    pub res_filt: u8,
    pub mode_vol: u8,
    /// The integrators: the band-pass and low-pass outputs.
    pub bp: f64,
    pub lp: f64,
    /// The coefficients from FC and the resonance.
    f: f64,
    q: f64,
}

impl Default for Filter {
    fn default() -> Filter {
        let mut f = Filter { fc: 0, res_filt: 0, mode_vol: 0, bp: 0.0, lp: 0.0, f: 0.0, q: 0.0 };
        f.update();
        f
    }
}

/// The cutoff in Hz for an 11-bit FC.
pub fn cutoff_hz(fc: u16) -> f64 {
    let fc = fc.min(0x7FF) as usize;
    let (i, frac) = (fc >> 8, (fc & 0xFF) as f64 / 256.0);
    CUTOFF_CURVE[i] + (CUTOFF_CURVE[i + 1] - CUTOFF_CURVE[i]) * frac
}

impl Filter {
    /// FC's low 3 bits ($D415).
    pub fn set_fc_lo(&mut self, v: u8) {
        self.fc = (self.fc & 0x7F8) | (v & 7) as u16;
        self.update();
    }

    /// FC's high 8 bits ($D416).
    pub fn set_fc_hi(&mut self, v: u8) {
        self.fc = (self.fc & 7) | (v as u16) << 3;
        self.update();
    }

    /// $D417.
    pub fn set_res_filt(&mut self, v: u8) {
        self.res_filt = v;
        self.update();
    }

    /// The coefficients, from the settings.
    pub fn update(&mut self) {
        self.f = 2.0 * std::f64::consts::PI * cutoff_hz(self.fc) / CPU_HZ as f64;
        self.q = 1.0 / (Q_MIN + (Q_MAX - Q_MIN) * self.resonance() as f64 / 15.0);
    }

    pub fn resonance(&self) -> u8 {
        self.res_filt >> 4
    }

    /// Bits 0-2: voices 1-3 through the filter; bit 3: the external input.
    pub fn routing(&self) -> u8 {
        self.res_filt & 15
    }

    pub fn volume(&self) -> u8 {
        self.mode_vol & 15
    }

    /// Voice 3 is off the unfiltered path.
    pub fn voice3_off(&self) -> bool {
        self.mode_vol & 0x80 != 0
    }

    /// The modes on, "LP", "BP", "HP" joined with "+", or "none".
    pub fn mode_name(&self) -> String {
        let on: Vec<&str> = [(0x10, "LP"), (0x20, "BP"), (0x40, "HP")]
            .iter()
            .filter(|(b, _)| self.mode_vol & b != 0)
            .map(|(_, n)| *n)
            .collect();
        if on.is_empty() {
            "none".into()
        } else {
            on.join("+")
        }
    }

    /// One cycle with the routed voices' sum as the input: the selected outputs' sum.
    pub fn clock(&mut self, input: f64) -> f64 {
        self.lp += self.f * self.bp;
        let hp = input - self.lp - self.q * self.bp;
        self.bp += self.f * hp;
        let mut out = 0.0;
        if self.mode_vol & 0x10 != 0 {
            out += self.lp;
        }
        if self.mode_vol & 0x20 != 0 {
            out += self.bp;
        }
        if self.mode_vol & 0x40 != 0 {
            out += hp;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The amplitude out of the filter for a sine of `hz` (one cycle every `CPU_HZ / hz` cycles),
    /// after it has settled. The sine is from a recurrence (no library sin).
    fn gain(fl: &mut Filter, hz: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * hz / CPU_HZ as f64;
        let (mut s, mut c) = (0.0f64, 1.0f64);
        let mut peak: f64 = 0.0;
        for n in 0..CPU_HZ / 5 {
            (s, c) = (s + w * c, c - w * (s + w * c));
            let out = fl.clock(s);
            if n > CPU_HZ / 10 {
                peak = peak.max(out.abs());
            }
        }
        peak
    }

    #[test]
    fn the_cutoff_curve_and_the_low_and_high_pass() {
        assert_eq!(cutoff_hz(0), 220.0);
        assert_eq!(cutoff_hz(0x400), 1800.0);
        assert_eq!(cutoff_hz(0x7FF), 9000.0 + 3000.0 * 255.0 / 256.0);
        let mut f = Filter::default();
        f.set_fc_hi(0x80); // FC $400: 1800 Hz
        f.mode_vol = 0x1F;
        assert!(gain(&mut f, 100.0) > 0.95, "low-pass passes 100 Hz");
        let mut f2 = f.clone();
        assert!(gain(&mut f2, 15_000.0) < 0.05, "and stops 15 kHz");
        let mut hp = Filter { mode_vol: 0x4F, ..f.clone() };
        assert!(gain(&mut hp, 100.0) < 0.05, "high-pass stops 100 Hz");
        // resonance lifts the cutoff
        let mut flat = f.clone();
        let mut res = f.clone();
        res.set_res_filt(0xF0);
        assert!(gain(&mut res, 1800.0) > 1.5 * gain(&mut flat, 1800.0));
        assert_eq!((res.resonance(), f.mode_name(), hp.mode_name()), (15, "LP".to_string(), "HP".to_string()));
    }
}
