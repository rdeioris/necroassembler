//! Lines: from a to b, both end points drawn, one pixel per step along the longer axis. The
//! shorter axis and the colours step in fixed point (32 fractional bits for positions, 12 for
//! colours) from a. A line wider than 1023 or taller than 511 isn't drawn. Lines are dithered
//! when E1h says so, never textured.
//!
//! The rounding was decided by ps1-tests' gpu/lines (real hardware), whose 5-bit images differ
//! from an exact "start + half, step exactly" walk wherever a position or colour lands on a tie:
//! - a colour channel's step is rounded down (floor), and half is added at the start (so 127.5 is
//!   127 when the step was inexact and 128 when it was exact);
//! - x, when it is the minor axis, has its step rounded down and a tie rounds down (the start bias
//!   is half a pixel less 2^-32);
//! - y, when it is the minor axis, has its step rounded up, and a tie rounds up.
//!
//! "Down" and "up" are floor and ceiling for every sign (the model of a two's-complement
//! fixed-point accumulator), not truncation toward zero. Every tie in the reference has a positive
//! minor delta, so what a negative delta does follows that model and is not decided by any
//! reference. Likewise the reference has no case that tells a line drawn backwards from the same
//! line forwards (the circle's segments run every way but have no ties, so it says nothing about
//! direction), so the line is walked from `a` whichever way it points.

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
    // The minor axis' position at step i: `ceil_step` rounds the step up (y) or down (x).
    let fix = |p: i32, d: i32, i: i64, ceil_step: bool| -> i32 {
        if steps == 0 {
            return p;
        }
        let n = (d as i64) << 32;
        let (step, bias) =
            if ceil_step { (-(-n).div_euclid(steps), 1i64 << 31) } else { (n.div_euclid(steps), (1i64 << 31) - 1) };
        ((((p as i64) << 32) + bias + step * i) >> 32) as i32
    };
    let col = |k: usize, i: i64| -> u8 {
        if steps == 0 {
            return a.rgb[k];
        }
        let d = b.rgb[k] as i64 - a.rgb[k] as i64;
        ((((a.rgb[k] as i64) << 12) + (1 << 11) + (d << 12).div_euclid(steps) * i) >> 12).clamp(0, 255) as u8
    };
    for i in 0..=steps {
        let (x, y) = (fix(a.x, dx, i, false), fix(a.y, dy, i, true));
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
        let lit: Vec<(i32, i32)> = (0..3)
            .flat_map(|y| (0..5).map(move |x| (x, y)))
            .filter(|&(x, y)| vram::get(&g.vram, x, y) != 0)
            .collect();
        assert_eq!(lit.len(), 5, "one pixel per step of the longer axis: {lit:?}");
        assert!(lit.contains(&(0, 0)) && lit.contains(&(4, 2)));
    }

    #[test]
    fn forward_minor_axis_ties_round_down_for_x_and_up_for_y() {
        // ps1-tests gpu/lines: a vertical-ish line (0,0)-(5,80) has x = 0.5 at y = 8, and the hardware lit x = 0;
        // a horizontal-ish one (100,0)-(180,1) has y = 0.5 at x = 140, and it lit y = 1
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x4000_00FF, 0x0000_0000, 0x0050_0005, 0x4000_00FF, 0x0000_0064, 0x0001_00B4]);
        assert_ne!(vram::get(&g.vram, 0, 8), 0);
        assert_eq!(vram::get(&g.vram, 1, 8), 0);
        assert_eq!(vram::get(&g.vram, 140, 0), 0);
        assert_ne!(vram::get(&g.vram, 140, 1), 0);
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
        feed(&mut g, &[0x4800_00FF, 0x0000_0000, 0x0000_0004, 0x0004_0004, 0x5555_5555,
                       0x0200_0000, 0x0020_0000, 0x0001_0010]);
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

    #[test]
    fn negative_minor_deltas_round_by_floor_not_truncation() {
        // x minor, dx = -5 over 80 steps: x = 99.5 at y = 8; the floor model's tie goes down, to 99
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x4000_00FF, 100, 0x0050_0000 | 95]);
        assert_ne!(vram::get(&g.vram, 99, 8), 0);
        assert_eq!(vram::get(&g.vram, 100, 8), 0);
        // y minor, dy = -1 over 80 steps: y = 100.5 at x = 40; the tie goes up, to 101
        feed(&mut g, &[0x4000_00FF, 0x0065_0000, 0x0064_0050]);
        assert_ne!(vram::get(&g.vram, 40, 101), 0);
        assert_eq!(vram::get(&g.vram, 40, 100), 0);
    }

    #[test]
    fn a_falling_gouraud_colour_with_an_inexact_step_rounds_its_half_down() {
        // 255 to 0 over 14 steps: 127.5 at the middle pixel, and the step 18.2 was cut down
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x5000_00FF, 0x0000_0000, 0x0000_0000, 0x0000_000E]);
        assert_eq!(vram::get(&g.vram, 7, 0) & 31, 15, "127 >> 3, not 128 >> 3");
    }
}
