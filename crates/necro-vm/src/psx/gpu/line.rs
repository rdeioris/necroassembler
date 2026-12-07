//! Lines: from a to b, both end points drawn, one pixel per step along the longer axis. The
//! shorter axis and the colour step in fixed point (32 fractional bits for positions, 12 for
//! colours) from a, with half a step's rounding. A line wider than 1023 or taller than 511 isn't
//! drawn. Lines are dithered when E1h says so, never textured.

use super::pixel::{plot, Env, Shade};
use super::raster::Vertex;
use super::Work;
use crate::PagedMem;

pub fn line(vram: &mut PagedMem, env: &Env, s: &Shade, a: Vertex, b: Vertex) -> Work {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    if dx.abs() >= 1024 || dy.abs() >= 512 {
        return Work::default();
    }
    let steps = dx.abs().max(dy.abs()) as i64;
    let mut work = Work { lines: 1, pixels: 0 };
    let fix = |p: i32, d: i32, i: i64| -> i32 {
        if steps == 0 {
            return p;
        }
        let f = ((p as i64) << 32) + (1i64 << 31) + ((d as i64) << 32) * i / steps;
        (f >> 32) as i32
    };
    let col = |k: usize, i: i64| -> u8 {
        if steps == 0 {
            return a.rgb[k];
        }
        let d = b.rgb[k] as i64 - a.rgb[k] as i64;
        ((((a.rgb[k] as i64) << 12) + (1 << 11) + (d << 12) * i / steps) >> 12).clamp(0, 255) as u8
    };
    for i in 0..=steps {
        let (x, y) = (fix(a.x, dx, i), fix(a.y, dy, i));
        if env.inside(x, y) {
            work.pixels += 1;
            plot(vram, env, s, x, y, [col(0, i), col(1, i), col(2, i)], (0, 0));
        }
    }
    work
}

#[cfg(test)]
mod tests {
    use crate::psx::gpu::{testing::feed, vram, Gpu};

    const ALL: [u32; 2] = [0xE300_0000, 0xE400_0000 | (511 << 10) | 1023];

    #[test]
    fn a_line_draws_both_end_points() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x4000_00FF, 0x0000_0000, 0x0002_0004]); // (0,0) to (4,2)
        let lit: Vec<(i32, i32)> = (0..3).flat_map(|y| (0..5).map(move |x| (x, y))).filter(|&(x, y)| vram::get(&g.vram, x, y) != 0).collect();
        assert_eq!(lit.len(), 5, "one pixel per step of the longer axis: {lit:?}");
        assert!(lit.contains(&(0, 0)) && lit.contains(&(4, 2)));
    }

    #[test]
    fn a_line_too_long_is_not_drawn() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x4000_00FF, 0x0000_0000, 0x0000_0400]);
        assert_eq!(vram::get(&g.vram, 0, 0), 0);
    }

    #[test]
    fn a_polyline_draws_each_segment_until_the_terminator() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x4800_00FF, 0x0000_0000, 0x0000_0004, 0x0004_0004, 0x5555_5555, 0x0200_0000, 0x0020_0000, 0x0001_0010]);
        assert_ne!(vram::get(&g.vram, 2, 0), 0, "first segment");
        assert_ne!(vram::get(&g.vram, 4, 2), 0, "second segment");
        assert!(g.polyline.is_none(), "ended");
        assert_eq!(vram::get(&g.vram, 0, 32), 0, "the fill after it ran: black");
    }

    #[test]
    fn a_gouraud_line_goes_from_colour_to_colour() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x5000_0000, 0x0000_0000, 0x0000_00F8, 0x0000_0008]);
        assert_eq!(vram::get(&g.vram, 0, 0) & 31, 0);
        assert_eq!(vram::get(&g.vram, 8, 0) & 31, 31);
    }
}
