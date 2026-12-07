//! Rectangles (GP0(60h..7Fh)), fills (02h) and VRAM copies (80h). A rectangle's texture
//! coordinates step by one per pixel, backwards when E1h's flip bits are set; it is never
//! dithered. A fill ignores the drawing area and the mask bits: x is rounded down to 16 and the
//! width up to 16, and the colour is cut to 15 bits. A copy goes row by row, each row read
//! whole before it is written (so a copy shifted sideways onto itself is clean, while one shifted
//! down smears: ps1-tests' gpu/vram-to-vram-overlap), with the mask check and set. Every copy in
//! that reference is at most 16 pixels wide, so reading a row whole and reading it in 16-pixel
//! chunks look the same there; wider overlapping copies are not pinned by any reference.

use super::pixel::{plot, Env, Shade};
use super::vram;
use super::Work;
use crate::PagedMem;

/// GP0(60h..7Fh): a rectangle of w x h at (x, y) (offset already added), from texture
/// coordinate uv. Never dithered.
#[allow(clippy::too_many_arguments)]
pub fn rectangle(
    vram: &mut PagedMem, env: &Env, s: &Shade, x: i32, y: i32, w: i32, h: i32, rgb: [u8; 3], uv: (u8, u8),
) -> Work {
    let s = Shade { dither: false, ..*s };
    let mut work = Work::default();
    for r in 0..h {
        let py = y + r;
        if py < env.area.1 || py > env.area.3 {
            continue;
        }
        work.lines += 1;
        let v = if env.flip.1 { uv.1.wrapping_sub(r as u8) } else { uv.1.wrapping_add(r as u8) };
        for k in 0..w {
            let px = x + k;
            if px < env.area.0 || px > env.area.2 {
                continue;
            }
            let u = if env.flip.0 { uv.0.wrapping_sub(k as u8) } else { uv.0.wrapping_add(k as u8) };
            work.pixels += 1;
            plot(vram, env, &s, px, py, rgb, (u, v));
        }
    }
    work
}

/// GP0(02h): ignores the drawing area and the mask bits.
pub fn fill(vram: &mut PagedMem, words: &[u32]) -> Work {
    let (x0, y0) = ((words[1] & 0x3F0) as i32, ((words[1] >> 16) & 0x1FF) as i32);
    let (w, h) = ((((words[2] & 0x3FF) + 0xF) & !0xF) as i32, ((words[2] >> 16) & 0x1FF) as i32);
    let colour = super::command::rgb15(words[0]);
    for y in 0..h {
        for x in 0..w {
            vram::set(vram, x0 + x, y0 + y, colour);
        }
    }
    Work { lines: h as u32, pixels: (w * h) as u32 }
}

/// GP0(80h): with the mask check and set.
pub fn copy(vram: &mut PagedMem, env: &Env, words: &[u32]) -> Work {
    let (sx, sy) = ((words[1] & 0x3FF) as i32, ((words[1] >> 16) & 0x1FF) as i32);
    let (dx, dy) = ((words[2] & 0x3FF) as i32, ((words[2] >> 16) & 0x1FF) as i32);
    let w = (((words[3] & 0xFFFF).wrapping_sub(1) & 0x3FF) + 1) as i32;
    let h = (((words[3] >> 16).wrapping_sub(1) & 0x1FF) + 1) as i32;
    let set = if env.set_mask { 0x8000 } else { 0 };
    for y in 0..h {
        let mut row = [0u16; 1024];
        for x in 0..w {
            row[x as usize] = vram::get(vram, sx + x, sy + y);
        }
        for x in 0..w {
            let v = row[x as usize];
            if env.check_mask && vram::get(vram, dx + x, dy + y) & 0x8000 != 0 {
                continue;
            }
            vram::set(vram, dx + x, dy + y, v | set);
        }
    }
    Work { lines: h as u32, pixels: (w * h) as u32 }
}

#[cfg(test)]
mod tests {
    use crate::psx::gpu::{testing::feed, vram, Gpu};

    #[test]
    fn a_rectangle_is_clipped_to_the_drawing_area() {
        let mut g = Gpu::new();
        // area (2,2)-(5,5), offset (1,1), a 8x8 red rectangle at (0,0)
        feed(&mut g, &[0xE300_0000 | (2 << 10) | 2, 0xE400_0000 | (5 << 10) | 5, 0xE500_0000 | (1 << 11) | 1,
                       0x7000_00FF, 0x0000_0000]);
        assert_eq!(vram::get(&g.vram, 1, 1), 0, "outside the area");
        assert_eq!(vram::get(&g.vram, 2, 2), 0x1F);
        assert_eq!(vram::get(&g.vram, 5, 5), 0x1F, "the area's corner is inside");
        assert_eq!(vram::get(&g.vram, 6, 5), 0);
    }

    #[test]
    fn a_sprite_steps_its_texture_and_flips() {
        let mut g = Gpu::new();
        // a 15-bit texture row at (640,0): pixel k = k + 1
        let mut up = vec![0xA000_0000, 640, 0x0001_0004];
        up.extend([0x0002_0001, 0x0004_0003]);
        feed(&mut g, &up);
        // E1h: page 10 (640,0), 15-bit; area everything
        feed(&mut g, &[0xE100_010A, 0xE300_0000, 0xE400_0000 | (511 << 10) | 1023]);
        feed(&mut g, &[0x6500_0000, 0x0000_0000, 0x0000_0000, 0x0001_0004]); // raw textured, 4x1 at (0,0)
        assert_eq!([0, 1, 2, 3].map(|x| vram::get(&g.vram, x, 0)), [1, 2, 3, 4]);
        feed(&mut g, &[0xE100_110A]); // flip x
        feed(&mut g, &[0x6500_0000, 0x0001_0000, 0x0000_0003, 0x0001_0004]); // u from 3, backwards
        assert_eq!([0, 1, 2, 3].map(|x| vram::get(&g.vram, x, 1)), [4, 3, 2, 1]);
    }

    #[test]
    fn rectangles_ignore_dithering() {
        let mut g = Gpu::new();
        feed(&mut g, &[0xE100_0200, 0xE400_0000 | (511 << 10) | 1023, 0x6800_0009, 0x0000_0000]);
        assert_eq!(vram::get(&g.vram, 0, 0), 1, "9 >> 3, no -4");
    }

    #[test]
    fn a_fill_rounds_to_16_and_ignores_the_mask() {
        let mut g = Gpu::new();
        feed(&mut g, &[0xE600_0003]);
        vram::set(&mut g.vram, 20, 3, 0x8000);
        feed(&mut g, &[0x0200_00FF, 0x0003_0013, 0x0001_0011]); // x 19 -> 16, width 17 -> 32
        assert_eq!(vram::get(&g.vram, 15, 3), 0);
        assert_eq!(vram::get(&g.vram, 16, 3), 0x1F);
        assert_eq!(vram::get(&g.vram, 20, 3), 0x1F, "mask ignored, bit 15 not set");
        assert_eq!(vram::get(&g.vram, 47, 3), 0x1F);
        assert_eq!(vram::get(&g.vram, 48, 3), 0);
    }

    #[test]
    fn a_copy_reads_a_row_before_writing_it() {
        let mut g = Gpu::new();
        for x in 0..4 {
            vram::set(&mut g.vram, x, 0, 0x11 * (x as u16 + 1));
        }
        feed(&mut g, &[0x8000_0000, 0, 1, 0x0001_0004]); // (0,0) to (1,0), 4 wide: a clean shift
        assert_eq!([0, 1, 2, 3, 4].map(|x| vram::get(&g.vram, x, 0)), [0x11, 0x11, 0x22, 0x33, 0x44]);
        vram::set(&mut g.vram, 10, 5, 7);
        feed(&mut g, &[0x8000_0000, (5 << 16) | 10, (6 << 16) | 10, 0x0002_0001]); // down by one, 2 high: smears
        assert_eq!([vram::get(&g.vram, 10, 6), vram::get(&g.vram, 10, 7)], [7, 7]);
    }

    #[test]
    fn a_copy_honours_the_mask_bits() {
        let mut g = Gpu::new();
        vram::set(&mut g.vram, 0, 0, 0x0011);
        vram::set(&mut g.vram, 1, 0, 0x0022);
        vram::set(&mut g.vram, 101, 0, 0x8000);
        feed(&mut g, &[0xE600_0003, 0x8000_0000, 0, 100, 0x0001_0002]);
        assert_eq!(vram::get(&g.vram, 100, 0), 0x8011, "copied, mask set");
        assert_eq!(vram::get(&g.vram, 101, 0), 0x8000, "masked: kept");
    }
}
