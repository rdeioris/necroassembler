//! The NTSC colours of the TIA's colour byte, for pictures (the CLI's PPM, the debugger): the frame
//! buffer keeps the byte itself.
//!
//! The byte is HHHHLLL-: bits 7-4 the hue, bits 3-1 the luminance (the Stella Programmer's Guide's
//! colour table). Hue 0 is grey; hues 1-15 are the colour burst's phase delayed by a step each, so
//! hue 1 (gold) is the burst's own phase and the others go round the wheel through orange, red,
//! purple, blue, cyan and green to olive.
//!
//! The RGB is made from the YUV formula: Y from the luminance, U and V from the hue's phase. ESTIMATE:
//! the TIA's analogue levels aren't documented; the phase step (24°), the chroma's amplitude and the
//! luminance's range are chosen to look like the Stella guide's printed table.

/// The hue's phase step, degrees.
const HUE_STEP: f64 = 24.0;
/// Hue 1's phase: the colour burst's, -U (yellow), at 180°.
const HUE_1: f64 = 180.0;
/// The chroma's amplitude in U/V.
const CHROMA: f64 = 0.18;

/// The RGB of a TIA colour byte (bit 0 ignored).
pub fn rgb(colour: u8) -> [u8; 3] {
    let hue = colour >> 4;
    let lum = (colour >> 1) & 7;
    let y = 0.08 + 0.84 * lum as f64 / 7.0;
    let (u, v) = if hue == 0 {
        (0.0, 0.0)
    } else {
        let a = (HUE_1 - HUE_STEP * (hue - 1) as f64).to_radians();
        (CHROMA * a.cos(), CHROMA * a.sin())
    };
    let r = y + 1.140 * v;
    let g = y - 0.395 * u - 0.581 * v;
    let b = y + 2.032 * u;
    let c = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    if colour & 0xFE == 0 {
        return [0, 0, 0];
    }
    [c(r), c(g), c(b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hue_0_is_grey_and_the_hues_go_round_the_wheel() {
        assert_eq!(rgb(0x00), [0, 0, 0]);
        let w = rgb(0x0E);
        assert!(w[0] == w[1] && w[1] == w[2] && w[0] > 230, "{w:?}");
        let gold = rgb(0x1C);
        assert!(gold[0] > gold[2] && gold[1] > gold[2], "gold: {gold:?}");
        let red = rgb(0x46);
        assert!(red[0] > red[1] && red[0] > red[2], "red: {red:?}");
        let blue = rgb(0x86);
        assert!(blue[2] > blue[0] && blue[2] > blue[1], "blue: {blue:?}");
        let green = rgb(0xC6);
        assert!(green[1] > green[0] && green[1] > green[2], "green: {green:?}");
    }

    #[test]
    fn the_table_is_pinned() {
        // web/a26-view.js computes the same 256 colours: its test hashes them the same way
        let h = (0..=255).flat_map(rgb).fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
        assert_eq!(h, 654282144);
    }
}
