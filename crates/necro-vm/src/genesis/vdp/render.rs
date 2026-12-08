//! The line renderer: planes A and B, the window and the background colour, drawn a line at a time
//! into the frame buffer.
//!
//! - **Patterns.** A tile is 8x8 pixels of 4 bits, 32 bytes in VRAM: 8 rows of 4 bytes, the left
//!   pixel in the high nibble. Colour 0 of every palette is transparent.
//! - **Name tables.** A plane is 32, 64 or 128 cells each way (register 16), a big-endian word per
//!   cell, row by row: bit 15 priority, 14-13 palette, 12 V flip, 11 H flip, 10-0 the tile. Plane A
//!   is at register 2 bits 5-3 (x 2000h), plane B at register 4 bits 2-0 (x 2000h), the window at
//!   register 3 bits 5-1 (x 800h; bit 1 is ignored in H40).
//! - **Horizontal scroll** (register 11 bits 1-0): one pair of words (A, then B) for the screen, one
//!   per 8 lines, or one per line, from the table at register 13 (x 400h). A plane moves right as
//!   its value grows: screen x shows plane x `x - scroll`.
//! - **Vertical scroll** (register 11 bit 2): VSRAM words 0 (A) and 1 (B) for the screen, or a pair
//!   per 2-cell column. The columns are those the VDP fetches, which follow the plane's horizontal
//!   scroll: with a fine scroll `f` (scroll mod 16), column `k` covers screen pixels
//!   `f + 16k ..= f + 16k + 15`, and the pixels left of `f` belong to a partial column -1.
//! - **The window** (registers 17 and 18) replaces plane A, priority and all, on the lines above
//!   (or from) register 18's row, and left of (or from) register 17's column (2 cells a unit). It
//!   does not scroll and is 32 cells wide in H32, 64 in H40.
//! - **Priority.** Per pixel, the first opaque one of: sprite high, A high, B high, sprite low,
//!   A low, B low; else the background colour (register 7). With the display off (register 1
//!   bit 6) the whole line is the background colour. Register 0 bit 5 blanks the left 8 pixels to
//!   the background colour.
//!
//! The frame buffer holds 320x240 big-endian words: bits 8-0 the colour as CRAM has it (BGR, 3 bits
//! each), bits 10-9 the shade (0 normal, 1 shadow, 2 highlight). Lines past the active height and
//! pixels past the active width are 0. Sprites and shadow/highlight come in Task 22: the sprite
//! layer is there, empty, and the shade is always 0.

use super::Vdp;
use crate::PagedMem;

pub const FB_W: usize = 320;
pub const FB_H: usize = 240;
/// The frame buffer's size in bytes.
pub const FB_BYTES: usize = FB_W * FB_H * 2;

/// A layer's pixel: bit 7 the priority, bits 5-0 the CRAM index; transparent when bits 3-0 are 0.
const PRI: u8 = 0x80;
/// A layer's line: pixel x at `PAD + x`, with room for whole cells either side, so a cell is always
/// written whole, at its place.
const PAD: usize = 8;
const LAYER: usize = PAD + FB_W + PAD;

/// Draws line `y` (0-based within the active area) from the VDP's state now.
pub fn line(v: &Vdp, y: u16, out: &mut PagedMem) {
    let y = y as usize;
    if y >= FB_H {
        return;
    }
    let width = if v.h40() { 320 } else { 256 };
    let mut palette = [0u16; 64];
    for (p, w) in palette.iter_mut().zip(v.cram.bytes().as_chunks::<2>().0) {
        *p = cram_to_rgb9(u16::from_be_bytes(*w));
    }
    let bg = palette[(v.regs[7] & 0x3F) as usize];
    let mut row = [0u8; FB_W * 2];
    if v.regs[1] & 0x40 == 0 {
        for out in row.as_chunks_mut::<2>().0.iter_mut().take(width) {
            *out = bg.to_be_bytes();
        }
    } else {
        let mut a = [0u8; LAYER];
        let mut b = [0u8; LAYER];
        // Task 22: the sprites of this line go here, in the same form as the planes.
        let s = [0u8; LAYER];
        let (hs_a, hs_b) = hscroll(v, y);
        plane(v, 1, y, width, hs_b, &mut b);
        plane(v, 0, y, width, hs_a, &mut a);
        window(v, y, width, &mut a);
        let layers = s[PAD..].iter().zip(a[PAD..].iter()).zip(b[PAD..].iter());
        for (out, ((&s, &a), &b)) in row.as_chunks_mut::<2>().0.iter_mut().zip(layers).take(width) {
            let c = mix(s, a, b).map_or(bg, |i| palette[i as usize & 0x3F]);
            // Task 22: the shade goes in bits 10-9.
            *out = c.to_be_bytes();
        }
        if v.regs[0] & 0x20 != 0 {
            for out in row.as_chunks_mut::<2>().0.iter_mut().take(8) {
                *out = bg.to_be_bytes();
            }
        }
    }
    let at = y * FB_W * 2;
    if out.bytes()[at..at + FB_W * 2] != row {
        out.write_slice(at, &row);
    }
}

/// Clears lines `from..FB_H`, past the active height; writes only what isn't 0 already, so an
/// unchanged frame buffer stays clean for snapshots.
pub fn clear_below(from: usize, out: &mut PagedMem) {
    let at = from.min(FB_H) * FB_W * 2;
    if out.bytes()[at..].iter().any(|&b| b != 0) {
        out.write_slice(at, &vec![0; FB_BYTES - at]);
    }
}

/// A CRAM word `0000BBB0GGG0RRR0` as 9 bits `BBBGGGRRR`.
pub fn cram_to_rgb9(c: u16) -> u16 {
    ((c >> 3) & 0x1C0) | ((c >> 2) & 0x38) | ((c >> 1) & 0x07)
}

/// The winning layer's CRAM index, or None for the background.
#[inline]
fn mix(s: u8, a: u8, b: u8) -> Option<u8> {
    // each layer's rank: 0 transparent, else 1 + its place among the layers (B, A, sprite) + 3
    // for a high priority; the highest wins
    let rank = |p: u8, layer: u8| if p & 0x0F == 0 { 0 } else { 1 + layer + 3 * (p >> 7) };
    let (rs, ra, rb) = (rank(s, 2), rank(a, 1), rank(b, 0));
    if rs | ra | rb == 0 {
        None
    } else if rs > ra && rs > rb {
        Some(s & 0x3F)
    } else if ra > rb {
        Some(a & 0x3F)
    } else {
        Some(b & 0x3F)
    }
}

/// Register 16's size code as cells. UNVERIFIED: code 2 is prohibited; it is taken as 32 cells.
fn cells(code: u8) -> usize {
    match code & 3 {
        1 => 64,
        3 => 128,
        _ => 32,
    }
}

/// Planes A and B's horizontal scroll on line `y`, 10 bits each.
fn hscroll(v: &Vdp, y: usize) -> (u16, u16) {
    let base = (v.regs[13] as usize & 0x3F) << 10;
    let entry = match v.regs[11] & 3 {
        0 => 0,
        // UNVERIFIED: mode 1 is prohibited; it is taken as per line over the first 8 lines' entries
        1 => y & 7,
        2 => y & !7,
        _ => y,
    };
    let at = (base + entry * 4) & 0xFFFF;
    let vram = v.vram.bytes();
    let word = |a: usize| u16::from_be_bytes([vram[a & 0xFFFF], vram[(a + 1) & 0xFFFF]]) & 0x3FF;
    (word(at), word(at + 2))
}

/// Plane `p`'s (0 A, 1 B) vertical scroll for fetch column `col` (-1 for the partial column).
fn vscroll(v: &Vdp, p: usize, col: i32) -> u16 {
    // UNVERIFIED: the partial column -1 (a fine horizontal scroll) takes column 0's value; the
    // hardware's value there (notably in H40) is not in a public document.
    let col = if v.regs[11] & 4 == 0 { 0 } else { col.max(0) as usize };
    let at = (col * 2 + p) * 2;
    match v.vsram.bytes().get(at..at + 2) {
        Some(w) => u16::from_be_bytes([w[0], w[1]]) & 0x3FF,
        None => 0,
    }
}

/// The 8 layer pixels of name table entry `e`'s row `r` (0-7), left to right, flips applied.
#[inline]
fn cell_row(vram: &[u8], e: u16, r: usize) -> [u8; 8] {
    let r = if e & 0x1000 != 0 { 7 - r } else { r };
    let a = (e as usize & 0x7FF) * 32 + r * 4;
    let mut row = u32::from_be_bytes([vram[a], vram[a + 1], vram[a + 2], vram[a + 3]]);
    if e & 0x0800 != 0 {
        // H flip: the nibbles in reverse order
        row = row.swap_bytes();
        row = ((row >> 4) & 0x0F0F_0F0F) | ((row & 0x0F0F_0F0F) << 4);
    }
    let attr = if e & 0x8000 != 0 { PRI } else { 0 } | ((e >> 9) & 0x30) as u8;
    let mut px = [0u8; 8];
    for (c, p) in px.iter_mut().enumerate() {
        *p = attr | ((row >> (28 - 4 * c)) & 0xF) as u8;
    }
    px
}

/// Draws plane `p` (0 A, 1 B) on line `y`, a cell at a time.
fn plane(v: &Vdp, p: usize, y: usize, width: usize, hs: u16, out: &mut [u8; LAYER]) {
    let base = if p == 0 { (v.regs[2] as usize & 0x38) << 10 } else { (v.regs[4] as usize & 0x07) << 13 };
    let (w, h) = (cells(v.regs[16]), cells(v.regs[16] >> 4));
    let (wmask, hmask) = (w * 8 - 1, h * 8 - 1);
    let vram = v.vram.bytes();
    let hs = hs as usize;
    let fine = hs & 15;
    // the first cell starts left of the screen by the plane's x within it
    let mut sx = -((0usize.wrapping_sub(hs) & 7) as isize);
    while sx < width as isize {
        // a cell never straddles two columns: both begin where the plane's x is a multiple of 8
        let x = sx.max(0) as usize;
        let col = ((x + 16 - fine) / 16) as i32 - 1;
        let py = (y + vscroll(v, p, col) as usize) & hmask;
        let px = x.wrapping_sub(hs) & wmask;
        let cell = (py >> 3) * w + (px >> 3);
        // UNVERIFIED: the sizes past 8 KB (64x128, 128x64, 128x128) are prohibited; the table
        // wraps within 8 KB, the largest legal one.
        let e = u16::from_be_bytes([vram[base | ((cell * 2) & 0x1FFF)], vram[base | ((cell * 2 + 1) & 0x1FFF)]]);
        let at = (PAD as isize + sx) as usize;
        out[at..at + 8].copy_from_slice(&cell_row(vram, e, py & 7));
        sx += 8;
    }
}

/// The window over plane A on line `y`, where it covers.
fn window(v: &Vdp, y: usize, width: usize, a: &mut [u8; LAYER]) {
    let (h, vert) = (v.regs[17], v.regs[18]);
    let row_edge = (vert & 0x1F) as usize * 8;
    let covers_line = if vert & 0x80 != 0 { y >= row_edge } else { y < row_edge };
    let col_edge = ((h & 0x1F) as usize * 16).min(width);
    let span = if covers_line {
        0..width
    } else if h & 0x80 != 0 {
        col_edge..width
    } else {
        0..col_edge
    };
    if span.is_empty() {
        return;
    }
    // UNVERIFIED: plane A's column next to the window's edge, which the hardware is said to
    // draw wrongly with a fine horizontal scroll, is drawn as plane A.
    let (base, w) =
        if v.h40() { ((v.regs[3] as usize & 0x3C) << 10, 64) } else { ((v.regs[3] as usize & 0x3E) << 10, 32) };
    let vram = v.vram.bytes();
    let row_base = base + (y >> 3) * w * 2;
    // the edges are multiples of 16 pixels, so the span is whole cells
    for x in span.step_by(8) {
        let at = (row_base + (x >> 3) * 2) & 0xFFFF;
        let e = u16::from_be_bytes([vram[at], vram[(at + 1) & 0xFFFF]]);
        a[PAD + x..PAD + x + 8].copy_from_slice(&cell_row(vram, e, y & 7));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis::{be16, set_be16};

    /// H40, display on, plane A at C000h, B at E000h, window at B000h, sprites at F000h, H-scroll
    /// at F400h, 64x32-cell planes, auto-increment 2, background reg 7 = 0.
    fn test_vdp() -> Vdp {
        let mut v = Vdp::new();
        v.regs[0] = 0x04;
        v.regs[1] = 0x44;
        v.regs[2] = (0xC000 >> 10) as u8;
        v.regs[3] = (0xB000 >> 10) as u8;
        v.regs[4] = (0xE000 >> 13) as u8;
        v.regs[5] = (0xF000 >> 9) as u8;
        v.regs[7] = 0;
        v.regs[11] = 0;
        v.regs[12] = 0x81;
        v.regs[13] = (0xF400 >> 10) as u8;
        v.regs[15] = 2;
        v.regs[16] = 0x01;
        v
    }

    /// Tile `n`'s 8 rows of 8 nibbles, high nibble first.
    fn tile(v: &mut Vdp, n: usize, rows: [u32; 8]) {
        for (r, row) in rows.iter().enumerate() {
            v.vram.write_slice(n * 32 + r * 4, &row.to_be_bytes());
        }
    }

    /// The name-table entry of cell (x, y) of a 64-cell-wide plane at `base`.
    fn name(v: &mut Vdp, base: usize, x: usize, y: usize, word: u16) {
        set_be16(&mut v.vram, base + (y * 64 + x) * 2, word);
    }

    /// CRAM entry `pal * 16 + idx`, as a CRAM word.
    fn colour(v: &mut Vdp, pal: usize, idx: usize, bgr: u16) {
        set_be16(&mut v.cram, (pal * 16 + idx) * 2, bgr);
    }

    /// Entry `n` of the sprite attribute table (Task 22).
    #[allow(dead_code)]
    fn sprite(v: &mut Vdp, n: usize, y: u16, size: u8, link: u8, attr: u16, x: u16) {
        let at = 0xF000 + n * 8;
        set_be16(&mut v.vram, at, y);
        v.vram.write_slice(at + 2, &[size, link]);
        set_be16(&mut v.vram, at + 4, attr);
        set_be16(&mut v.vram, at + 6, x);
    }

    /// The background colour's CRAM word.
    fn bg(v: &Vdp) -> u16 {
        be16(&v.cram, (v.regs[7] & 0x3F) as usize * 2)
    }

    /// Draws line `y` into a fresh frame buffer and returns its 320 pixels, each the colour as a
    /// CRAM word (`0000BBB0GGG0RRR0`) with the shade in bits 13-12 (bits 10-9 would collide with
    /// the CRAM word's blue).
    fn render_line(v: &Vdp, y: u16) -> Vec<u16> {
        let mut fb = PagedMem::new(FB_BYTES);
        line(v, y, &mut fb);
        (0..FB_W)
            .map(|x| {
                let p = be16(&fb, (y as usize * FB_W + x) * 2);
                let c = p & 0x1FF;
                ((c & 0x1C0) << 3) | ((c & 0x38) << 2) | ((c & 7) << 1) | ((p >> 9) & 3) << 12
            })
            .collect()
    }

    const RED: u16 = 0x00E;
    const GREEN: u16 = 0x0E0;
    const BLUE: u16 = 0xE00;

    #[test]
    fn plane_a_shows_its_tile_with_its_palette() {
        let mut v = test_vdp(); // H40, display on, plane A at C000h, B at E000h, 64x32 planes
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 2, 1, 0x00E); // palette 2, colour 1 = red
        name(&mut v, 0xC000, 0, 0, 0x4001); // palette 2, tile 1
        let fb = render_line(&v, 0);
        assert_eq!(&fb[0..8], &[0x00E; 8]);
        assert_eq!(fb[8], bg(&v));
    }

    #[test]
    fn priority_and_the_background() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1111_1111; 8]);
        tile(&mut v, 2, [0x2222_2222; 8]);
        colour(&mut v, 0, 1, 0x00E);
        colour(&mut v, 0, 2, 0x0E0);
        colour(&mut v, 0, 0, 0xE00); // background: reg 7 = palette 0 colour 0
        name(&mut v, 0xC000, 0, 0, 0x0001); // A, low: red
        name(&mut v, 0xE000, 0, 0, 0x8002); // B, high: green
        name(&mut v, 0xC000, 1, 0, 0x8001); // A high over B high
        name(&mut v, 0xE000, 1, 0, 0x8002);
        let fb = render_line(&v, 0);
        assert_eq!(fb[0], 0x0E0, "B high over A low");
        assert_eq!(fb[8], 0x00E, "A high over B high");
        assert_eq!(fb[16], 0xE00, "nothing there: the background");
    }

    #[test]
    fn low_priority_layers_and_transparency() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1010_1010; 8]); // every other pixel transparent
        tile(&mut v, 2, [0x2222_2222; 8]);
        colour(&mut v, 0, 1, RED);
        colour(&mut v, 0, 2, GREEN);
        colour(&mut v, 0, 0, BLUE);
        name(&mut v, 0xC000, 0, 0, 0x0001); // A low over B low, B through A's holes
        name(&mut v, 0xE000, 0, 0, 0x0002);
        name(&mut v, 0xE000, 1, 0, 0x8001); // B high with holes over nothing
        let fb = render_line(&v, 0);
        assert_eq!(&fb[0..4], &[RED, GREEN, RED, GREEN]);
        assert_eq!(&fb[8..12], &[RED, BLUE, RED, BLUE]);
        // the background colour is any CRAM entry: palette 3 colour 5
        colour(&mut v, 3, 5, 0x246);
        v.regs[7] = 0x35;
        assert_eq!(render_line(&v, 0)[9], 0x246);
    }

    /// A column-marking setup: plane `base`'s cells in row `row` are tile 1 + (x mod 4), each a
    /// solid colour of palette 0 (1 red, 2 green, 3 blue, 4 white).
    fn stripes(v: &mut Vdp, base: usize, row: usize) {
        for (n, c) in [(1usize, 0x1111_1111u32), (2, 0x2222_2222), (3, 0x3333_3333), (4, 0x4444_4444)] {
            tile(v, n, [c; 8]);
        }
        colour(v, 0, 1, RED);
        colour(v, 0, 2, GREEN);
        colour(v, 0, 3, BLUE);
        colour(v, 0, 4, 0xEEE);
        for x in 0..64 {
            name(v, base, x, row, 1 + (x % 4) as u16);
        }
    }

    #[test]
    fn horizontal_scroll_modes() {
        const WHITE: u16 = 0xEEE;
        // full: the first entry of the table moves the whole plane, on every line
        let mut v = test_vdp();
        for row in 0..4 {
            stripes(&mut v, 0xC000, row);
        }
        set_be16(&mut v.vram, 0xF400, 3);
        let fb = render_line(&v, 0);
        assert_eq!(fb[0..3], [WHITE; 3], "plane x 61-63 is cell 63 (white)");
        assert_eq!(fb[3..11], [RED; 8]);
        assert_eq!(render_line(&v, 20)[3], RED, "the same scroll on every line");
        // a negative scroll moves it left, wrapping within the 512-pixel plane
        set_be16(&mut v.vram, 0xF400, 0x3FD);
        assert_eq!(render_line(&v, 0)[0..6], [RED, RED, RED, RED, RED, GREEN]);
        // B's word is the second
        let mut v = test_vdp();
        stripes(&mut v, 0xE000, 0);
        set_be16(&mut v.vram, 0xF402, 8);
        assert_eq!(render_line(&v, 0)[0..9], [WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, RED]);
        // per cell (8 lines): line 12 takes entry 8
        let mut v = test_vdp();
        for row in 0..4 {
            stripes(&mut v, 0xC000, row);
        }
        v.regs[11] = 2;
        set_be16(&mut v.vram, 0xF400 + 8 * 4, 8);
        set_be16(&mut v.vram, 0xF400 + 12 * 4, 16); // per line's entry: ignored
        assert_eq!(render_line(&v, 12)[8], RED, "scrolled one cell by entry 8");
        assert_eq!(render_line(&v, 7)[8], GREEN, "entry 0: unscrolled");
        // per line: line 12 takes entry 12
        v.regs[11] = 3;
        assert_eq!(render_line(&v, 12)[16], RED, "scrolled two cells by entry 12");
        assert_eq!(render_line(&v, 13)[16], BLUE);
        // the scroll is 10 bits
        v.regs[11] = 0;
        set_be16(&mut v.vram, 0xF400, 0xFC00 | 8);
        assert_eq!(render_line(&v, 0)[8], RED);
    }

    #[test]
    fn vertical_scroll_full_and_two_cell() {
        let mut v = test_vdp();
        // plane A: rows 0-3 each a single colour (row r is tile r + 1)
        for (n, c) in [(1usize, 0x1111_1111u32), (2, 0x2222_2222), (3, 0x3333_3333), (4, 0x4444_4444)] {
            tile(&mut v, n, [c; 8]);
        }
        colour(&mut v, 0, 1, RED);
        colour(&mut v, 0, 2, GREEN);
        colour(&mut v, 0, 3, BLUE);
        colour(&mut v, 0, 4, 0xEEE);
        for row in 0..4 {
            for x in 0..64 {
                name(&mut v, 0xC000, x, row, row as u16 + 1);
                name(&mut v, 0xE000, x, row, row as u16 + 1);
            }
        }
        // full: VSRAM 0 scrolls A (B, under it, is opaque low too and loses to A)
        set_be16(&mut v.vsram, 0, 8);
        assert_eq!(render_line(&v, 0)[100], GREEN, "line 0 shows plane line 8");
        assert_eq!(render_line(&v, 23)[0], 0xEEE);
        // wrapping in the 256-line plane: -8
        set_be16(&mut v.vsram, 0, 0x3F8);
        assert_eq!(render_line(&v, 8)[0], RED);
        assert_eq!(render_line(&v, 0)[0], RED, "A's plane row 31 is empty: B's row 0 shows");
        set_be16(&mut v.vsram, 0, 0);
        for x in 0..64 {
            name(&mut v, 0xC000, x, 0, 0);
        }
        set_be16(&mut v.vsram, 2, 16);
        assert_eq!(render_line(&v, 0)[50], BLUE, "B by VSRAM 1");
        // 2-cell: a pair per 16-pixel column
        let mut v2 = test_vdp();
        v2.vram = v.vram.clone();
        v2.cram = v.cram.clone();
        v2.regs[11] = 4;
        for x in 0..64 {
            name(&mut v2, 0xC000, x, 0, 1);
        }
        set_be16(&mut v2.vsram, (2 * 2) * 2, 8); // column 2, A: one row down
        let fb = render_line(&v2, 0);
        assert_eq!(fb[15], RED, "column 0: unscrolled");
        assert_eq!(fb[31], RED, "column 1");
        assert_eq!(fb[32..48], [GREEN; 16], "column 2 scrolled by 8");
        assert_eq!(fb[48], RED, "column 3");
        // in 2-cell mode VSRAM 0 and 1 are only column 0's
        set_be16(&mut v2.vsram, 0, 16);
        let fb = render_line(&v2, 0);
        assert_eq!((fb[0], fb[15], fb[16]), (BLUE, BLUE, RED));
    }

    #[test]
    fn two_cell_columns_follow_the_fine_horizontal_scroll() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1111_1111; 8]);
        tile(&mut v, 2, [0x2222_2222; 8]);
        colour(&mut v, 0, 1, RED);
        colour(&mut v, 0, 2, GREEN);
        for x in 0..64 {
            name(&mut v, 0xC000, x, 0, 1);
            name(&mut v, 0xC000, x, 1, 2);
        }
        v.regs[11] = 4;
        set_be16(&mut v.vram, 0xF400, 4); // fine scroll 4: column 0 covers pixels 4-19
        set_be16(&mut v.vsram, 4, 8); // column 1 (pixels 20-35): one row down
        let fb = render_line(&v, 0);
        assert_eq!(fb[19], RED);
        assert_eq!(fb[20..36], [GREEN; 16]);
        assert_eq!(fb[36], RED);
        // the partial column (pixels 0-3) takes column 0's value (UNVERIFIED)
        set_be16(&mut v.vsram, 0, 8);
        let fb = render_line(&v, 0);
        assert_eq!(fb[0..4], [GREEN; 4]);
    }

    #[test]
    fn plane_sizes() {
        // 32x64 cells: plane x wraps at 256, y at 512
        let mut v = test_vdp();
        v.regs[16] = 0x10;
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 0, 1, RED);
        set_be16(&mut v.vram, 0xC000 + (40 * 32 + 2) * 2, 1); // cell (2, 40) of a 32-wide plane
        set_be16(&mut v.vsram, 0, 40 * 8);
        let fb = render_line(&v, 0);
        assert_eq!(fb[16], RED);
        assert_eq!(fb[256 + 16], RED, "x wraps at 256");
        // 128x32: cell (100, 1)
        let mut v = test_vdp();
        v.regs[16] = 0x03;
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 0, 1, RED);
        set_be16(&mut v.vram, 0xC000 + (128 + 100) * 2, 1);
        set_be16(&mut v.vram, 0xF400, (1024 - 800) as u16);
        assert_eq!(render_line(&v, 8)[0], RED);
        assert_eq!(render_line(&v, 8)[8], bg(&v));
    }

    #[test]
    fn the_window_replaces_plane_a_where_it_covers() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1111_1111; 8]);
        tile(&mut v, 2, [0x2222_2222; 8]);
        tile(&mut v, 3, [0x3333_3333; 8]);
        colour(&mut v, 0, 1, RED);
        colour(&mut v, 0, 2, GREEN);
        colour(&mut v, 0, 3, BLUE);
        for y in 0..32 {
            for x in 0..64 {
                name(&mut v, 0xC000, x, y, 1); // A: red, low
                name(&mut v, 0xE000, x, y, 0x8003); // B: blue, high
                name(&mut v, 0xB000, x, y, 2); // window: green, low (64 cells wide in H40)
            }
        }
        // no window: A low under B high
        assert_eq!(render_line(&v, 0)[0], BLUE);
        // window entries with priority, so they show over B high
        for y in 0..32 {
            for x in 0..64 {
                name(&mut v, 0xB000, x, y, 0x8002);
            }
        }
        // left of column 3 (48 pixels)
        v.regs[17] = 3;
        let fb = render_line(&v, 0);
        assert_eq!((fb[47], fb[48]), (GREEN, BLUE));
        // from column 3 rightwards
        v.regs[17] = 0x83;
        let fb = render_line(&v, 0);
        assert_eq!((fb[47], fb[48], fb[319]), (BLUE, GREEN, GREEN));
        // above row 2 (16 lines), the whole line
        v.regs[17] = 0;
        v.regs[18] = 2;
        assert_eq!(render_line(&v, 15)[200], GREEN);
        assert_eq!(render_line(&v, 16)[200], BLUE);
        // from row 2 down
        v.regs[18] = 0x82;
        assert_eq!(render_line(&v, 15)[200], BLUE);
        assert_eq!(render_line(&v, 16)[200], GREEN);
        // the window does not scroll, and its low priority loses to B high like A's
        set_be16(&mut v.vram, 0xF400, 5);
        set_be16(&mut v.vsram, 0, 7);
        name(&mut v, 0xB000, 0, 2, 0x0001);
        let fb = render_line(&v, 16);
        assert_eq!((fb[0], fb[8]), (BLUE, GREEN));
        // the window's name table is 64 cells wide in H40: cell (1, 3)
        name(&mut v, 0xB000, 1, 3, 0x8003);
        assert_eq!(render_line(&v, 24)[8], BLUE);
        assert_eq!(render_line(&v, 24)[16], GREEN);
    }

    #[test]
    fn the_window_is_32_cells_wide_in_h32() {
        let mut v = test_vdp();
        v.regs[12] = 0;
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 0, 1, RED);
        v.regs[18] = 0x80; // the whole screen
        set_be16(&mut v.vram, 0xB000 + (32 + 5) * 2, 1); // cell (5, 1) of a 32-wide table
        let fb = render_line(&v, 8);
        assert_eq!((fb[39], fb[40], fb[47], fb[48]), (bg(&v), RED, RED, bg(&v)));
    }

    #[test]
    fn h32_is_256_pixels_wide() {
        let mut v = test_vdp();
        v.regs[12] = 0;
        colour(&mut v, 0, 0, RED);
        let fb = render_line(&v, 0);
        assert!(fb[..256].iter().all(|&p| p == RED));
        assert!(fb[256..].iter().all(|&p| p == 0));
        v.regs[1] = 0x04; // display off too
        let fb = render_line(&v, 0);
        assert!(fb[..256].iter().all(|&p| p == RED) && fb[256..].iter().all(|&p| p == 0));
    }

    #[test]
    fn display_off_shows_the_background_colour() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 0, 1, RED);
        colour(&mut v, 1, 7, GREEN);
        v.regs[7] = 0x17;
        for x in 0..64 {
            name(&mut v, 0xC000, x, 0, 0x8001);
        }
        assert_eq!(render_line(&v, 0)[100], RED);
        v.regs[1] = 0x04;
        assert!(render_line(&v, 0).iter().all(|&p| p == GREEN));
    }

    #[test]
    fn the_left_column_blank_shows_the_background() {
        let mut v = test_vdp();
        tile(&mut v, 1, [0x1111_1111; 8]);
        colour(&mut v, 0, 1, RED);
        name(&mut v, 0xC000, 0, 0, 1);
        name(&mut v, 0xC000, 1, 0, 1);
        v.regs[0] = 0x24;
        let fb = render_line(&v, 0);
        assert_eq!((fb[7], fb[8]), (bg(&v), RED));
    }

    #[test]
    fn tile_flips() {
        let mut v = test_vdp();
        // row 0: 1234 5678 ... colours 1-8 left to right; row 7: all 9
        let mut rows = [0x1234_5678u32; 8];
        rows[7] = 0x9999_9999;
        tile(&mut v, 1, rows);
        // colour i: red i mod 8, green i / 8, so each is its own CRAM word
        let word = |i: u16| ((i & 7) << 1) | ((i >> 3) << 5);
        for i in 1..10 {
            colour(&mut v, 0, i, word(i as u16));
        }
        let row = |fb: &[u16]| fb[0..8].iter().map(|c| ((c >> 1) & 7) | ((c >> 5) & 7) << 3).collect::<Vec<u16>>();
        name(&mut v, 0xC000, 0, 0, 0x0001);
        assert_eq!(row(&render_line(&v, 0)), [1, 2, 3, 4, 5, 6, 7, 8]);
        name(&mut v, 0xC000, 0, 0, 0x0801); // H flip
        assert_eq!(row(&render_line(&v, 0)), [8, 7, 6, 5, 4, 3, 2, 1]);
        name(&mut v, 0xC000, 0, 0, 0x1001); // V flip: row 0 shows row 7
        assert_eq!(row(&render_line(&v, 0)), [9; 8]);
        assert_eq!(row(&render_line(&v, 7)), [1, 2, 3, 4, 5, 6, 7, 8]);
        name(&mut v, 0xC000, 0, 0, 0x1801); // both
        assert_eq!(row(&render_line(&v, 7)), [8, 7, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn the_frame_buffer_holds_9_bit_colours_big_endian() {
        let mut v = test_vdp();
        colour(&mut v, 0, 0, 0x0A6C & 0x0EEE);
        let mut fb = PagedMem::new(FB_BYTES);
        line(&v, 3, &mut fb);
        let at = 3 * FB_W * 2;
        // B 101 G 011 R 110 = 1_0101_1110
        assert_eq!(fb.bytes()[at..at + 2], [0x01, 0x5E]);
        fb.clear_dirty();
        line(&v, 3, &mut fb);
        assert!(fb.dirty_pages().is_empty(), "an unchanged line leaves the page clean");
    }
}
