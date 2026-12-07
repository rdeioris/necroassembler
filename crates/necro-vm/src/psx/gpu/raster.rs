//! Triangles, by an edge walker as the hardware draws them. The vertices are sorted by y; the
//! triangle is split at the middle vertex. On each line y (top line in, bottom line out) the
//! span covers x from the left edge up to, not including, the right edge: x is in the span when
//! left(y) <= x < right(y), with each edge's x at line y rounded up. So a pixel on a shared edge
//! belongs to exactly one triangle.
//!
//! Colour and texture coordinates come from gradients worked out once per triangle, relative to
//! vertex 0: a = a0 + dadx * (x - x0) + dady * (y - y0), in fixed point with FRAC fractional bits,
//! rounded to nearest. The precision is the hardware's as far as the ps1-tests references
//! (triangle, quad, uv-interpolation) pin it down; tests/gpu_hardware.rs names them. The
//! `triangle` reference (flat-edged Gouraud triangles, one dithered) matches bit for bit with
//! this first candidate (FRAC = 12, rounding to nearest, gradients from vertex 0, exact edge
//! coverage), so none of the other variants were needed.

use super::pixel::{plot, Env, Shade};
use super::Work;
use crate::PagedMem;

const FRAC: u32 = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub x: i32,
    pub y: i32,
    pub rgb: [u8; 3],
    pub uv: (u8, u8),
}

/// The gradient of one attribute: (d/dx, d/dy) in FRAC fixed point.
fn gradient(v: &[Vertex; 3], a: [i32; 3], area: i64) -> (i64, i64) {
    let (dx1, dy1) = ((v[1].x - v[0].x) as i64, (v[1].y - v[0].y) as i64);
    let (dx2, dy2) = ((v[2].x - v[0].x) as i64, (v[2].y - v[0].y) as i64);
    let (da1, da2) = ((a[1] - a[0]) as i64, (a[2] - a[0]) as i64);
    let ddx = ((da1 * dy2 - da2 * dy1) << FRAC) / area;
    let ddy = ((da2 * dx1 - da1 * dx2) << FRAC) / area;
    (ddx, ddy)
}

/// x of the edge a-b at line y, rounded up (b.y > a.y).
fn edge_x(a: &Vertex, b: &Vertex, y: i32) -> i32 {
    let num = a.x as i64 * (b.y - a.y) as i64 + (y - a.y) as i64 * (b.x - a.x) as i64;
    let den = (b.y - a.y) as i64;
    num.div_euclid(den) as i32 + (num.rem_euclid(den) != 0) as i32
}

/// Draws a triangle, offset already added. Returns no work if it is too big (wider than 1023,
/// taller than 511) or has no area.
pub fn triangle(vram: &mut PagedMem, env: &Env, s: &Shade, v: [Vertex; 3]) -> Work {
    let (xs, ys) = (v.map(|p| p.x), v.map(|p| p.y));
    let (minx, maxx) = (*xs.iter().min().unwrap(), *xs.iter().max().unwrap());
    let (miny, maxy) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
    if maxx - minx >= 1024 || maxy - miny >= 512 {
        return Work::default();
    }
    let area = (v[1].x - v[0].x) as i64 * (v[2].y - v[0].y) as i64 - (v[2].x - v[0].x) as i64 * (v[1].y - v[0].y) as i64;
    if area == 0 {
        return Work::default();
    }
    let grads: Vec<(i64, i64)> = (0..5)
        .map(|k| {
            let a = v.map(|p| match k {
                0..=2 => p.rgb[k] as i32,
                3 => p.uv.0 as i32,
                _ => p.uv.1 as i32,
            });
            gradient(&v, a, area)
        })
        .collect();
    let base: Vec<i64> = (0..5)
        .map(|k| {
            (match k {
                0..=2 => v[0].rgb[k] as i64,
                3 => v[0].uv.0 as i64,
                _ => v[0].uv.1 as i64,
            }) << FRAC
        })
        .collect();
    let at = |k: usize, x: i32, y: i32| -> i32 {
        let f = base[k] + grads[k].0 * (x - v[0].x) as i64 + grads[k].1 * (y - v[0].y) as i64;
        ((f + (1 << (FRAC - 1))) >> FRAC) as i32
    };
    let mut p = v;
    p.sort_by_key(|q| q.y); // stable: equal y keep their order
    let (top, mid, bot) = (p[0], p[1], p[2]);
    // the middle vertex is right of the long edge top-bot when the cross product is positive (y
    // grows downwards); exact, and right for a flat top or bottom too
    let cross = (mid.x - top.x) as i64 * (bot.y - top.y) as i64 - (bot.x - top.x) as i64 * (mid.y - top.y) as i64;
    let mid_right = cross > 0;
    let mut work = Work::default();
    for y in top.y.max(env.area.1)..bot.y.min(env.area.3 + 1) {
        let long = edge_x(&top, &bot, y);
        let short = if y < mid.y { edge_x(&top, &mid, y) } else { edge_x(&mid, &bot, y) };
        let (l, r) = if mid_right { (long, short) } else { (short, long) };
        let (l, r) = (l.max(env.area.0), r.min(env.area.2 + 1));
        work.lines += 1;
        for x in l..r {
            work.pixels += 1;
            let c = |k: usize| at(k, x, y).clamp(0, 255) as u8;
            plot(vram, env, s, x, y, [c(0), c(1), c(2)], (at(3, x, y) as u8, at(4, x, y) as u8));
        }
    }
    work
}

#[cfg(test)]
mod tests {
    use crate::psx::gpu::{testing::feed, vram, Gpu};

    const ALL: [u32; 2] = [0xE300_0000, 0xE400_0000 | (511 << 10) | 1023];

    fn count(g: &Gpu, x0: i32, y0: i32, x1: i32, y1: i32) -> usize {
        (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| vram::get(&g.vram, x, y) != 0).count()
    }

    #[test]
    fn a_right_triangle_leaves_out_its_right_and_bottom_edges() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        // (0,0) (4,0) (0,4): rows 0..3, row y covers x in [0, 4 - y)
        feed(&mut g, &[0x2000_00FF, 0x0000_0000, 0x0000_0004, 0x0004_0000]);
        assert_eq!(count(&g, 0, 0, 8, 8), 4 + 3 + 2 + 1);
        assert_ne!(vram::get(&g.vram, 3, 0), 0);
        assert_eq!(vram::get(&g.vram, 4, 0), 0, "right edge out");
        assert_eq!(vram::get(&g.vram, 0, 4), 0, "bottom row out");
    }

    #[test]
    fn a_quad_s_two_triangles_share_their_edge_once() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        // blend mode 1 (B+F) on black: a pixel drawn twice would be 16 instead of 8
        feed(&mut g, &[0xE100_0020]);
        feed(&mut g, &[0x2A00_0040, 0x0000_0000, 0x0000_0010, 0x0010_0000, 0x0010_0010]);
        assert_eq!(count(&g, 0, 0, 32, 32), 16 * 16, "a 16x16 square, nothing missing");
        assert!((0..16).all(|y| (0..16).all(|x| vram::get(&g.vram, x, y) == 8)), "nothing drawn twice");
    }

    #[test]
    fn a_triangle_too_wide_is_not_drawn() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x2000_00FF, 0x0000_0000, 0x0000_0400, 0x0004_0000]); // 1024 wide
        assert_eq!(count(&g, 0, 0, 1024, 8), 0);
        feed(&mut g, &[0x2000_00FF, 0x0000_0000, 0x0000_03FF, 0x0004_0000]); // 1023 wide
        assert!(count(&g, 0, 0, 1024, 8) > 0);
    }

    #[test]
    fn a_triangle_too_tall_is_not_drawn() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0x2000_00FF, 0x0000_0000, 0x0000_0008, 0x0200_0000]); // 512 tall
        assert_eq!(count(&g, 0, 0, 8, 512), 0);
        feed(&mut g, &[0x2000_00FF, 0x0000_0000, 0x0000_0008, 0x01FF_0000]); // 511 tall
        assert!(count(&g, 0, 0, 8, 512) > 0);
    }

    #[test]
    fn the_drawing_offset_moves_vertices() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0xE500_0000 | (10 << 11) | 20]);
        feed(&mut g, &[0x2000_00FF, 0x0000_0000, 0x0000_0004, 0x0004_0000]);
        assert_ne!(vram::get(&g.vram, 20, 10), 0);
        assert_eq!(vram::get(&g.vram, 0, 0), 0);
    }

    #[test]
    fn gouraud_colour_is_exact_at_vertex_0_and_steps_evenly() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        // red 0 at x=0 to red 248 at x=31, along a 32-wide flat-topped triangle
        feed(&mut g, &[0x3000_0000, 0x0000_0000, 0x0000_00F8, 0x0000_0020, 0x0000_0000, 0x0020_0000]);
        let reds: Vec<u16> = (0..32).map(|x| vram::get(&g.vram, x, 0) & 31).collect();
        assert_eq!(reds[0], 0);
        assert!(reds.windows(2).all(|w| w[1] >= w[0]), "{reds:?}");
        assert_eq!(reds[31], 30, "x=31: 248 * 31 / 32 = 240.25 -> 30");
    }

    #[test]
    fn a_textured_polygon_takes_its_clut_and_page_and_sets_e1() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        // 15-bit texture at page (64,0): texel (0,0) = 7C00h
        feed(&mut g, &[0xA000_0000, 64, 0x0001_0001, 0x0000_7C00]);
        let page = 1 | (2 << 7); // (64,0), 15-bit
        feed(&mut g, &[0x2500_0000, 0, 0, 4, page << 16, 0x0004_0000, 0]);
        assert_eq!(vram::get(&g.vram, 0, 0), 0x7C00);
        assert_eq!(g.e[0] & 0x1FF, page, "E1h's page bits follow the polygon");
    }

    #[test]
    fn bit_0_of_an_untextured_gouraud_polygon_does_not_stop_dithering() {
        let draw = |cmd: u32| {
            let mut g = Gpu::new();
            feed(&mut g, &ALL);
            feed(&mut g, &[0xE100_0200]); // dither on
            feed(&mut g, &[(cmd << 24) | 0x0033_4455, 0, 0x0066_7788, 0x0000_0020, 0x0099_AABB, 0x0020_0000]);
            g
        };
        let (a, b) = (draw(0x30), draw(0x31));
        assert!(count(&a, 0, 0, 32, 32) > 0);
        assert!((0..32).all(|y| (0..32).all(|x| vram::get(&a.vram, x, y) == vram::get(&b.vram, x, y))));
    }

    #[test]
    fn a_gouraud_textured_triangle_reads_its_words_at_stride_three() {
        let mut g = Gpu::new();
        feed(&mut g, &ALL);
        feed(&mut g, &[0xA000_0000, 64, 0x0001_0001, 0x0000_7C00]); // texel (0,0) = 7C00h at page (64,0)
        let page = 1 | (2 << 7);
        // colour0+xy0+(clut,uv0), colour1+xy1+(page,uv1), colour2+xy2+uv2, all distinct
        feed(
            &mut g,
            &[0x3480_8080, 0x0000_0000, 0x0000_0000, 0x0010_2030, 0x0000_0008, (page << 16) | 0x0503, 0x0080_8000, 0x0008_0000, 0x0000_0305],
        );
        assert_eq!(vram::get(&g.vram, 0, 0), 0x7C00, "vertex 0 takes vertex 0's texel");
        assert_eq!(g.e[0] & 0x1FF, page, "the page comes from vertex 1's word");
    }
}
