//! The picture from the frame's raw bytes (`video.rs`): 560 × 192 RGB, a pixel per 14M clock. The
//! playground's view (`web/apple2-view.js`) draws the same way; this one is for the CLI's PPM and
//! the tests. It follows Sather's chapter 8.
//!
//! **The dots.** Each line becomes 560 dots, 14 for each of its 40 bytes, by its mode byte:
//! - **Text** (`MODE_GRAPHICS` clear): the character's row `line % 8` from the character generator,
//!   7 dots (bit 0 leftmost), each 2 wide. The code's bits 0-5 pick one of 64 characters: $00-$1F
//!   are `@A-Z[\]^_`, $20-$3F ` !"#...?` (with the stub, font8x8's glyphs of those ASCII codes; a
//!   2 KB character ROM is addressed by bits 6-7 too, `Apple2::glyph`). Whatever the ROM, codes
//!   $00-$3F are inverse, $40-$7F flash (inverse while `MODE_FLASH` is set), $80-$FF normal: the
//!   hardware inverts the ROM's dots.
//! - **Lo-res**: the low nibble on lines 0-3 of the 8 (VC clear), the high nibble on lines 4-7. The
//!   nibble is shifted out at 14M, so the dot at x shows its bit `x % 4` all over the block's 14
//!   dots (the hardware rotates the nibble on odd columns, since 14 isn't a multiple of 4).
//! - **Hi-res**: bits 0-6 are 7 dots, bit 0 leftmost, each 2 wide. Bit 7, the palette bit, delays
//!   the byte's dots half a dot (one 14M clock): the byte's first clock then shows the previous
//!   byte's last dot again, extending it, and its own last dot is cut to half by the next byte if
//!   that one isn't delayed (Sather, "Interference between adjacent delayed and undelayed HIRES
//!   patterns").
//!
//! **The colours.** A line whose TEXT switch is set is shown in white on black: the colour burst
//! is off in text mode, so a colour monitor shows no colour. On any other line (graphics, and the
//! text rows of the mixed mode, which show colour fringes) the dots are an NTSC signal whose colour
//! reference period is 4 dots: dot x has the phase `x % 4`. The colour at x is read from the four
//! dots x-1..x+2: the nibble with bit `p % 4` set for each lit dot p among them is a lo-res colour
//! number (`PALETTE`), a box filter of the signal over one colour period. So a lo-res block shows
//! its colour (fringed where it meets the next); a run of lit hi-res dots is white, with colour
//! fringes at its ends (two dots side by side are white at their middle only); a lone hi-res dot is
//! violet (3) or green (12) by its column, blue (6) or orange (9) when delayed.

use super::timing::{COLUMNS, DOTS, ROWS};
use super::video::{MODE_FLASH, MODE_GRAPHICS, MODE_OFFSET, MODE_SHOWS_HIRES, MODE_TEXT};

/// The 16 lo-res colours as RGB: black, magenta, dark blue, purple, dark green, grey, medium blue,
/// light blue, brown, orange, grey, pink, light green, yellow, aquamarine, white. The values are
/// the Apple IIgs's for the same colours (Apple IIgs Technical Note #63, 12-bit $0RGB values
/// widened to 8 bits).
pub const PALETTE: [[u8; 3]; 16] = {
    const C: [u16; 16] = [
        0x000, 0xD03, 0x009, 0xD2D, 0x072, 0x555, 0x22F, 0x6AF, 0x850, 0xF60, 0xAAA, 0xF98, 0x1D0, 0xFF0, 0x4F9, 0xFFF,
    ];
    let mut p = [[0; 3]; 16];
    let mut i = 0;
    while i < 16 {
        p[i] = [((C[i] >> 8) as u8 & 15) * 17, ((C[i] >> 4) as u8 & 15) * 17, (C[i] as u8 & 15) * 17];
        i += 1;
    }
    p
};

/// A text character's dots on row `row` of its cell, given the character generator's row of the
/// character `code & $3F` (bit 0 leftmost): inverse or flashing ones inverted.
pub fn text_dots(code: u8, glyph_row: u8, flash_on: bool) -> u8 {
    let dots = glyph_row & 0x7F;
    let inverse = match code {
        0x00..=0x3F => true,
        0x40..=0x7F => flash_on,
        _ => false,
    };
    if inverse {
        !dots & 0x7F
    } else {
        dots
    }
}

/// The ASCII code font8x8 draws for the Apple character `code`: $00-$1F are `@`-`_`, $20-$3F
/// themselves (bits 6-7 pick the look, not the character).
pub fn ascii(code: u8) -> u8 {
    match code & 0x3F {
        c @ 0x00..=0x1F => c + 0x40,
        c => c,
    }
}

/// Line `line`'s 560 dots, and whether it is in colour. `glyph(code, row)` is the character
/// generator: the row (0-7) of the character `code` (0-$FF), bit 0 the leftmost dot.
pub fn line_dots(frame: &[u8], line: usize, glyph: &dyn Fn(u8, usize) -> u8) -> ([bool; DOTS], bool) {
    let mode = frame[MODE_OFFSET + line];
    let bytes = &frame[line * COLUMNS..(line + 1) * COLUMNS];
    let mut d = [false; DOTS];
    if mode & MODE_GRAPHICS == 0 {
        for (col, &c) in bytes.iter().enumerate() {
            let dots = text_dots(c, glyph(c, line % 8), mode & MODE_FLASH != 0);
            for b in 0..7 {
                let on = dots >> b & 1 != 0;
                d[col * 14 + 2 * b] = on;
                d[col * 14 + 2 * b + 1] = on;
            }
        }
    } else if mode & MODE_SHOWS_HIRES == 0 {
        for (col, &c) in bytes.iter().enumerate() {
            let nibble = if line % 8 < 4 { c & 15 } else { c >> 4 };
            for (x, dot) in d.iter_mut().enumerate().skip(col * 14).take(14) {
                *dot = nibble >> (x % 4) & 1 != 0;
            }
        }
    } else {
        for (col, &c) in bytes.iter().enumerate() {
            let base = col * 14;
            if c & 0x80 == 0 {
                for b in 0..7 {
                    let on = c >> b & 1 != 0;
                    d[base + 2 * b] = on;
                    d[base + 2 * b + 1] = on;
                }
            } else {
                // the first clock holds the previous byte's last dot (none before column 0)
                d[base] = base > 0 && d[base - 1];
                for b in 0..7 {
                    let on = c >> b & 1 != 0;
                    d[base + 1 + 2 * b] = on;
                    if base + 2 + 2 * b < DOTS {
                        // the last half-dot spills into the next byte, which overwrites it
                        d[base + 2 + 2 * b] = on;
                    }
                }
            }
        }
    }
    (d, mode & MODE_TEXT == 0)
}

/// The picture: 560 × 192 pixels, RGB, top to bottom.
pub fn rgb(frame: &[u8], glyph: &dyn Fn(u8, usize) -> u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(DOTS * ROWS * 3);
    for line in 0..ROWS {
        let (d, colour) = line_dots(frame, line, glyph);
        for x in 0..DOTS {
            let c = if colour {
                let from = x.saturating_sub(1);
                let window = d[from..(x + 3).min(DOTS)].iter().enumerate();
                window.filter(|&(_, &on)| on).fold(0, |n, (i, _)| n | 1 << ((from + i) % 4))
            } else if d[x] {
                15
            } else {
                0
            };
            out.extend(PALETTE[c]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apple2::video::{FRAME_SIZE, MODE_HIRES};

    fn frame(mode: u8, bytes: &[u8]) -> Vec<u8> {
        let mut f = vec![0; FRAME_SIZE];
        f[..bytes.len()].copy_from_slice(bytes);
        f[MODE_OFFSET] = mode;
        f
    }

    fn colours(f: &[u8]) -> Vec<usize> {
        let px = rgb(f, &|_, _| 0);
        (0..DOTS).map(|x| PALETTE.iter().position(|c| c[..] == px[x * 3..x * 3 + 3]).unwrap()).collect()
    }

    const HIRES: u8 = MODE_HIRES | MODE_GRAPHICS | MODE_SHOWS_HIRES;

    #[test]
    fn lores_blocks_show_their_colour() {
        let c = colours(&frame(MODE_GRAPHICS, &[0x09, 0x0D, 0x06]));
        assert!(c[1..12].iter().all(|&n| n == 9), "{:?}", &c[..14]);
        assert!(c[15..26].iter().all(|&n| n == 13), "{:?}", &c[14..28]);
        assert!(c[29..40].iter().all(|&n| n == 6));
        // lines 4-7 of the row show the high nibble
        let mut f = frame(MODE_GRAPHICS, &[]);
        f[5 * COLUMNS] = 0x90;
        f[MODE_OFFSET + 5] = MODE_GRAPHICS;
        let px = rgb(&f, &|_, _| 0);
        assert_eq!(&px[5 * DOTS * 3 + 15..5 * DOTS * 3 + 18], &PALETTE[9]);
    }

    #[test]
    fn hires_lone_dots_are_the_four_colours_and_pairs_white() {
        // a dot at column 0 (even): violet; at 1 (odd): green; delayed: blue, orange
        assert_eq!(colours(&frame(HIRES, &[0x01]))[1], 3);
        assert_eq!(colours(&frame(HIRES, &[0x02]))[3], 12);
        assert_eq!(colours(&frame(HIRES, &[0x81]))[2], 6);
        assert_eq!(colours(&frame(HIRES, &[0x82]))[4], 9);
        // $55: every even dot, a violet band; $2A then $55 at odd columns stay green
        let c = colours(&frame(HIRES, &[0x55, 0x2A]));
        assert!(c[1..13].iter().all(|&n| n == 3), "{:?}", &c[..14]);
        let c = colours(&frame(HIRES, &[0x2A, 0x55]));
        assert!(c[3..25].iter().all(|&n| n == 12), "{:?}", &c[..28]);
        // two dots side by side: white where all four of a window are lit, fringed at the ends
        assert_eq!(&colours(&frame(HIRES, &[0x03]))[0..4], &[7, 15, 14, 12]);
        let c = colours(&frame(HIRES, &[0x7F, 0x7F]));
        assert!(c[1..26].iter().all(|&n| n == 15), "{:?}", &c[..28]);
    }

    #[test]
    fn the_palette_bit_extends_the_last_dot_of_an_undelayed_byte() {
        let f = frame(HIRES, &[0x40, 0x80]);
        let (d, colour) = line_dots(&f, 0, &|_, _| 0);
        assert!(colour);
        assert_eq!(&d[12..16], &[true, true, true, false], "dot 6 held a clock into the next byte");
        let f = frame(HIRES, &[0xC0, 0x00]);
        let (d, _) = line_dots(&f, 0, &|_, _| 0);
        assert_eq!(&d[12..16], &[false, true, false, false], "a delayed dot 6 cut to half");
    }

    #[test]
    fn text_is_white_inverse_and_flashing() {
        let glyph = |c: u8, row: usize| if row == 0 && ascii(c) == b'A' { 0x0C } else { 0 };
        let f = frame(MODE_TEXT, &[0xC1, 0x01, 0x41, 0xA0]);
        let (d, colour) = line_dots(&f, 0, &glyph);
        assert!(!colour);
        let dots = |col: usize| (0..7).map(|b| d[col * 14 + 2 * b] as u8).collect::<Vec<_>>();
        assert_eq!(dots(0), [0, 0, 1, 1, 0, 0, 0]);
        assert_eq!(dots(1), [1, 1, 0, 0, 1, 1, 1], "inverse");
        assert_eq!(dots(2), [0, 0, 1, 1, 0, 0, 0], "flashing, shown normal");
        let mut f2 = f.clone();
        f2[MODE_OFFSET] |= MODE_FLASH;
        let (d2, _) = line_dots(&f2, 0, &glyph);
        assert!(!d2[2 * 14 + 4], "flashing, shown inverse");
        assert_eq!(ascii(0x00), b'@');
        assert_eq!(ascii(0xA1), b'!');
        let px = rgb(&f, &glyph);
        assert_eq!(&px[4 * 3..5 * 3], &PALETTE[15]);
    }
}
