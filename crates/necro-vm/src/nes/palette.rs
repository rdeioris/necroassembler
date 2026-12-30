//! The 2C02's colours as RGB, generated from its NTSC signal as the NESdev wiki's "NTSC video"
//! describes it (not copied from a palette file). Only for showing the frame buffer (the CLI's PPM);
//! the machine's state is the palette indices.
//!
//! **The signal.** Colour $LH (level L = bits 5-4, hue H = bits 3-0) is a square wave over the 12
//! phases of the colour subcarrier: high for the 6 phases p with (H + p) mod 12 < 6, low for the
//! others, at the level's voltages (low/high: 0.228/0.616, 0.312/0.840, 0.552/1.100, 0.880/1.100 V).
//! Hue 0 is the high level only, hue $D the low level only, hues $E and $F the $1D level (black).
//! Each emphasis bit attenuates the signal during the phases wave $C (red), $4 (green) or $8
//! (blue) is high, to the wiki's attenuated levels (hues $E-$F aren't attenuated).
//!
//! **The decoding.** Y is the mean over the 12 phases; U and V are the means of the signal times
//! sin and cos of the phase, times 2 (the wiki's saturation correction), with the phase offset
//! that puts the colour burst (wave 8) on -U, the NTSC reference; then the wiki's YUV to RGB
//! matrix, and black (0.312 V) to white (1.100 V) scaled to 0-255.

use std::sync::OnceLock;

const LOW: [f64; 4] = [0.228, 0.312, 0.552, 0.880];
const HIGH: [f64; 4] = [0.616, 0.840, 1.100, 1.100];
const LOW_ATTENUATED: [f64; 4] = [0.192, 0.256, 0.448, 0.712];
const HIGH_ATTENUATED: [f64; 4] = [0.500, 0.676, 0.896, 0.896];
const BLACK: f64 = 0.312;
const WHITE: f64 = 1.100;

fn in_phase(hue: u16, p: u16) -> bool {
    (hue + p) % 12 < 6
}

/// The RGB of colour `index` (0-63) with emphasis bits `emphasis` (0-7: red, green, blue).
fn decode(index: u16, emphasis: u16) -> [u8; 3] {
    let (level, hue) = ((index >> 4) as usize & 3, index & 0x0F);
    let (mut y, mut u, mut v) = (0.0, 0.0, 0.0);
    for p in 0..12 {
        let high = match hue {
            0 => true,
            0x0D..=0x0F => false,
            h => in_phase(h, p),
        };
        let attenuated = hue < 0x0E
            && [(1, 0x0C), (2, 0x04), (4, 0x08)].iter().any(|&(bit, wave)| emphasis & bit != 0 && in_phase(wave, p));
        let s = match (hue >= 0x0E, high, attenuated) {
            (true, _, _) => LOW[1],
            (_, true, false) => HIGH[level],
            (_, false, false) => LOW[level],
            (_, true, true) => HIGH_ATTENUATED[level],
            (_, false, true) => LOW_ATTENUATED[level],
        };
        let angle = std::f64::consts::PI * (p as f64 + 2.5) / 6.0;
        y += s / 12.0;
        u += s / 12.0 * angle.sin() * 2.0;
        v += s / 12.0 * angle.cos() * 2.0;
    }
    let rgb = [y + 1.139883 * v, y - 0.394642 * u - 0.580622 * v, y + 2.032062 * u];
    rgb.map(|c| (((c - BLACK) / (WHITE - BLACK)).clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The RGB of a frame buffer pixel (`ppu::pixel`: the index in bits 0-5, emphasis in 6-8).
pub fn rgb(pixel: u16) -> [u8; 3] {
    static TABLE: OnceLock<Vec<[u8; 3]>> = OnceLock::new();
    TABLE.get_or_init(|| (0..512).map(|p| decode(p & 0x3F, p >> 6)).collect())[pixel as usize & 0x1FF]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greys_and_black_and_white() {
        assert_eq!(rgb(0x0F), [0, 0, 0]);
        assert_eq!(rgb(0x1D), [0, 0, 0]);
        assert_eq!(rgb(0x20), [255, 255, 255]);
        let g = rgb(0x10);
        assert!(g[0] == g[1] && g[1] == g[2] && g[0] > 100, "{g:?}");
    }

    #[test]
    fn the_hues_go_round_the_wheel() {
        // $x6 reds, $xA greens, $x2 blues
        let [r, g, b] = rgb(0x16);
        assert!(r > g && r > b, "{:?}", rgb(0x16));
        let [r, g, b] = rgb(0x2A);
        assert!(g > r && g > b, "{:?}", rgb(0x2A));
        let [r, g, b] = rgb(0x12);
        assert!(b > r && b > g, "{:?}", rgb(0x12));
        // emphasising red darkens green and blue more than red
        let [r0, g0, _] = rgb(0x30);
        let [r1, g1, _] = rgb(0x30 | 1 << 6);
        assert!(r0 - r1 < g0 - g1);
    }

    #[test]
    fn the_table_is_pinned() {
        // web/nes-view.js decodes the same 512 colours: its test hashes them the same way
        let h = (0..512).flat_map(rgb).fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
        assert_eq!(h, 1491597750);
    }
}
