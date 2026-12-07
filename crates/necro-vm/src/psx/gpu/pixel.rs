//! One pixel's path, shared by every primitive: the texture window, the texel (through the CLUT
//! for 4-bit and 8-bit textures), then in this order: modulate by the colour, clamp, dither (unless
//! raw), cut to 5 bits, blend in 5-bit space, apply the mask bits, write. Colours are worked on in 8
//! bits per channel until the cut.
//!
//! - Texture window (E2h): u = (u & !(mask_x * 8)) | ((offset_x & mask_x) * 8), the same for v.
//! - Texel 0000h is transparent: the pixel isn't drawn.
//! - Modulation: texel (5 bits) * colour (8 bits) >> 4 gives 8 bits; 80h is "as is". Each channel
//!   is then clamped to 0..255.
//! - Dither (E1h bit 9, Gouraud or modulated primitives, not raw textures): the 4x4 matrix's value for
//!   (x & 3, y & 3) is added, then the channel is clamped again and cut to 5 bits.
//! - Semi-transparency, in 5-bit space with B the pixel in VRAM and F the new one: (B+F)/2, B+F,
//!   B-F, B+F/4, each saturated to 0..31; a textured pixel blends only if its texel's bit 15 is set.
//! - Mask (E6h): with bit 1, a pixel whose VRAM value has bit 15 set isn't drawn; the written bit
//!   15 is the texel's bit 15 OR bit 0.

use super::vram;
use crate::PagedMem;

/// E1h..E6h decoded: what every pixel of every primitive uses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Env {
    pub page: (i32, i32),
    /// 0: 4-bit CLUT, 1: 8-bit CLUT, 2 (and 3): 15-bit direct.
    pub depth: u8,
    pub blend: u8,
    pub dither: bool,
    pub flip: (bool, bool),
    /// In 8-pixel steps: mask x, mask y, offset x, offset y.
    pub window: (u8, u8, u8, u8),
    /// Inclusive: x1, y1, x2, y2.
    pub area: (i32, i32, i32, i32),
    pub offset: (i32, i32),
    pub set_mask: bool,
    pub check_mask: bool,
}

/// How one primitive colours its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shade {
    pub textured: bool,
    /// The texture as it is, not modulated by the colour.
    pub raw: bool,
    pub semi: bool,
    pub dither: bool,
    pub page: (i32, i32),
    pub clut: (i32, i32),
    pub depth: u8,
    pub blend: u8,
}


const DITHER: [[i32; 4]; 4] = [[-4, 0, -3, 1], [2, -2, 3, -1], [-3, 1, -4, 0], [3, -1, 2, -2]];

impl Env {
    /// Decodes E1h..E6h as last written.
    pub fn from(e: &[u32; 6]) -> Env {
        let (e1, e2, e3, e4, e5, e6) = (e[0], e[1], e[2], e[3], e[4], e[5]);
        let (page, depth, blend) = page_attr(e1);
        let sext11 = |v: u32| ((v & 0x7FF) as i32) << 21 >> 21;
        Env {
            page,
            depth,
            blend,
            dither: e1 & (1 << 9) != 0,
            flip: (e1 & (1 << 12) != 0, e1 & (1 << 13) != 0),
            window: ((e2 & 31) as u8, ((e2 >> 5) & 31) as u8, ((e2 >> 10) & 31) as u8, ((e2 >> 15) & 31) as u8),
            area: ((e3 & 0x3FF) as i32, ((e3 >> 10) & 0x1FF) as i32, (e4 & 0x3FF) as i32, ((e4 >> 10) & 0x1FF) as i32),
            offset: (sext11(e5), sext11(e5 >> 11)),
            set_mask: e6 & 1 != 0,
            check_mask: e6 & 2 != 0,
        }
    }
    /// Whether (x, y) is inside the drawing area.
    pub fn inside(&self, x: i32, y: i32) -> bool {
        let (x1, y1, x2, y2) = self.area;
        x >= x1 && x <= x2 && y >= y1 && y <= y2
    }
}

/// A texpage attribute (a polygon's, or E1h's low bits): page, depth, blend.
pub fn page_attr(attr: u32) -> ((i32, i32), u8, u8) {
    let page = (((attr & 0xF) * 64) as i32, (((attr >> 4) & 1) * 256) as i32);
    (page, ((attr >> 7) & 3).min(2) as u8, ((attr >> 5) & 3) as u8)
}

/// A CLUT attribute: (x, y) in VRAM.
pub fn clut_attr(attr: u32) -> (i32, i32) {
    (((attr & 0x3F) * 16) as i32, ((attr >> 6) & 0x1FF) as i32)
}

/// The texel at (u, v), through the texture window and the CLUT.
pub fn texel(vram: &PagedMem, env: &Env, s: &Shade, u: u8, v: u8) -> u16 {
    let (mx, my, ox, oy) = env.window;
    let u = ((u & !(mx << 3)) | ((ox & mx) << 3)) as i32;
    let v = ((v & !(my << 3)) | ((oy & my) << 3)) as i32;
    let (px, py) = s.page;
    let (cx, cy) = s.clut;
    match s.depth {
        0 => {
            let i = (vram::get(vram, px + (u >> 2), py + v) >> ((u & 3) * 4)) & 0xF;
            vram::get(vram, cx + i as i32, cy)
        }
        1 => {
            let i = (vram::get(vram, px + (u >> 1), py + v) >> ((u & 1) * 8)) & 0xFF;
            vram::get(vram, cx + i as i32, cy)
        }
        _ => vram::get(vram, px + u, py + v),
    }
}

/// Draws one pixel at (x, y), already inside the drawing area. Returns true if it was written.
pub fn plot(vram: &mut PagedMem, env: &Env, s: &Shade, x: i32, y: i32, rgb: [u8; 3], uv: (u8, u8)) -> bool {
    let old = vram::get(vram, x, y);
    if env.check_mask && old & 0x8000 != 0 {
        return false;
    }
    let (c, bit15) = if s.textured {
        let t = texel(vram, env, s, uv.0, uv.1);
        if t == 0 {
            return false;
        }
        let t5 = [t & 31, (t >> 5) & 31, (t >> 10) & 31].map(|v| v as i32);
        let c = if s.raw { t5.map(|v| v << 3) } else { [0, 1, 2].map(|k| (t5[k] * rgb[k] as i32) >> 4) };
        (c, t & 0x8000)
    } else {
        (rgb.map(|v| v as i32), 0)
    };
    let mut c = c.map(|v| v.clamp(0, 255));
    if s.dither && !s.raw {
        let d = DITHER[(y & 3) as usize][(x & 3) as usize];
        c = c.map(|v| (v + d).clamp(0, 255));
    }
    let mut c5 = c.map(|v| v >> 3);
    if s.semi && (!s.textured || bit15 != 0) {
        let b = [old & 31, (old >> 5) & 31, (old >> 10) & 31].map(|v| v as i32);
        c5 = [0, 1, 2].map(|k| match s.blend {
            0 => (b[k] + c5[k]) >> 1,
            1 => (b[k] + c5[k]).min(31),
            2 => (b[k] - c5[k]).max(0),
            _ => (b[k] + (c5[k] >> 2)).min(31),
        });
    }
    let c5 = c5.map(|v| v as u16);
    let mask = bit15 | if env.set_mask { 0x8000 } else { 0 };
    vram::set(vram, x, y, c5[0] | (c5[1] << 5) | (c5[2] << 10) | mask);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::gpu::vram;

    fn mem() -> PagedMem {
        PagedMem::new(1024 * 512 * 2)
    }
    const FLAT: Shade = Shade {
        textured: false,
        raw: false,
        semi: false,
        dither: false,
        page: (0, 0),
        clut: (0, 0),
        depth: 0,
        blend: 0,
    };

    #[test]
    fn env_decodes_e1_to_e6() {
        let e = [0xE100_3A95, 0xE200_0000 | (3 << 15) | (2 << 10) | (1 << 5) | 31, 0xE300_0000 | (10 << 10) | 5,
                 0xE400_0000 | (200 << 10) | 300, 0xE500_0000 | (0x7FF << 11) | 16, 0xE600_0003];
        let env = Env::from(&e);
        assert_eq!(env.page, (5 * 64, 256));
        assert_eq!(env.depth, 1);
        assert_eq!(env.blend, 0);
        assert!(env.dither && env.flip == (true, true));
        assert_eq!(env.window, (31, 1, 2, 3));
        assert_eq!(env.area, (5, 10, 300, 200));
        assert_eq!(env.offset, (16, -1));
        assert!(env.set_mask && env.check_mask);
    }

    #[test]
    fn a_flat_pixel_is_cut_to_15_bits() {
        let mut v = mem();
        assert!(plot(&mut v, &Env::default(), &FLAT, 3, 4, [0xFF, 0x80, 0x07], (0, 0)));
        assert_eq!(vram::get(&v, 3, 4), 0x1F | (0x10 << 5));
    }

    #[test]
    fn dither_adds_the_matrix_before_the_cut() {
        let mut v = mem();
        let s = Shade { dither: true, ..FLAT };
        // (0,0) adds -4, (1,1) adds -2, (3,0) adds +1, (2,1) adds +3
        let cases = [(0, 0, 8u8, 0u16), (1, 1, 9, 0), (3, 0, 7, 1), (2, 1, 5, 1), (0, 0, 0, 0), (2, 1, 255, 31)];
        for (x, y, c, want) in cases {
            plot(&mut v, &Env::default(), &s, x, y, [c, 0, 0], (0, 0));
            assert_eq!(vram::get(&v, x, y) & 0x1F, want, "({x},{y}) {c}");
        }
    }

    #[test]
    fn the_four_blend_modes() {
        // B = 20, F = 8 (64 >> 3)
        for (mode, want) in [(0u8, 14u16), (1, 28), (2, 12), (3, 22)] {
            let mut v = mem();
            vram::set(&mut v, 0, 0, 20);
            plot(&mut v, &Env::default(), &Shade { semi: true, blend: mode, ..FLAT }, 0, 0, [64, 0, 0], (0, 0));
            assert_eq!(vram::get(&v, 0, 0), want, "mode {mode}");
        }
        let mut v = mem();
        vram::set(&mut v, 0, 0, 30);
        plot(&mut v, &Env::default(), &Shade { semi: true, blend: 1, ..FLAT }, 0, 0, [64, 0, 0], (0, 0));
        assert_eq!(vram::get(&v, 0, 0), 31, "saturates");
    }

    #[test]
    fn textures_through_the_clut_in_each_depth() {
        let mut v = mem();
        // a 4-bit page at (64,0), CLUT at (0,500): index 2 -> 7C00h (blue)
        vram::set(&mut v, 64, 3, 0x0200); // texels 0..3 of row 3: 0, 0, 2, 0
        vram::set(&mut v, 2, 500, 0x7C00);
        let s = Shade { textured: true, raw: true, page: (64, 0), clut: (0, 500), depth: 0, ..FLAT };
        assert_eq!(texel(&v, &Env::default(), &s, 2, 3), 0x7C00);
        // 8-bit: texel 1 of row 0 is the high byte of (64,0)
        vram::set(&mut v, 64, 0, 0x0500);
        vram::set(&mut v, 5, 500, 0x0123);
        assert_eq!(texel(&v, &Env::default(), &Shade { depth: 1, ..s }, 1, 0), 0x0123);
        // 15-bit
        vram::set(&mut v, 64 + 7, 9, 0x4321);
        assert_eq!(texel(&v, &Env::default(), &Shade { depth: 2, ..s }, 7, 9), 0x4321);
        // wraps at VRAM's width
        vram::set(&mut v, 3, 0, 0x1111);
        assert_eq!(texel(&v, &Env::default(), &Shade { depth: 2, page: (1020, 0), ..s }, 7, 0), 0x1111);
    }

    #[test]
    fn the_texture_window_repeats_a_part_of_the_page() {
        let mut v = mem();
        vram::set(&mut v, 8 + 3, 0, 0x7FFF);
        let env = Env { window: (1, 0, 1, 0), ..Env::default() }; // u = (u & !8) | 8
        let s = Shade { textured: true, raw: true, depth: 2, ..FLAT };
        assert_eq!(texel(&v, &env, &s, 3, 0), 0x7FFF);
        assert_eq!(texel(&v, &env, &s, 0x13, 0), vram::get(&v, 0x1B, 0));
    }

    #[test]
    fn texel_zero_is_transparent_and_modulation_halves_at_80h() {
        let mut v = mem();
        vram::set(&mut v, 100, 100, 0x1234);
        let s = Shade { textured: true, depth: 2, ..FLAT };
        assert!(!plot(&mut v, &Env::default(), &s, 100, 100, [0x80; 3], (0, 0)));
        assert_eq!(vram::get(&v, 100, 100), 0x1234);
        vram::set(&mut v, 5, 0, 20 | (10 << 5));
        plot(&mut v, &Env::default(), &s, 0, 1, [0x80, 0x40, 0xFF], (5, 0));
        assert_eq!(vram::get(&v, 0, 1), 20 | (5 << 5), "x1, x0.5, and 0 stays 0");
    }

    #[test]
    fn semi_transparency_on_textures_only_where_bit_15_is_set() {
        let mut v = mem();
        vram::set(&mut v, 0, 0, 10);
        vram::set(&mut v, 1, 0, 0x8000 | 10);
        vram::set(&mut v, 0, 1, 20);
        vram::set(&mut v, 1, 1, 20);
        let s = Shade { textured: true, raw: true, semi: true, blend: 1, depth: 2, ..FLAT };
        plot(&mut v, &Env::default(), &s, 0, 1, [0; 3], (0, 0));
        plot(&mut v, &Env::default(), &s, 1, 1, [0; 3], (1, 0));
        assert_eq!(vram::get(&v, 0, 1), 10, "opaque texel");
        assert_eq!(vram::get(&v, 1, 1), 0x8000 | 30, "blended, keeps its mask bit");
    }

    #[test]
    fn mask_bits_check_and_set() {
        let mut v = mem();
        vram::set(&mut v, 0, 0, 0x8000);
        let env = Env { check_mask: true, set_mask: true, ..Env::default() };
        assert!(!plot(&mut v, &env, &FLAT, 0, 0, [255; 3], (0, 0)));
        assert_eq!(vram::get(&v, 0, 0), 0x8000);
        assert!(plot(&mut v, &env, &FLAT, 1, 0, [0; 3], (0, 0)));
        assert_eq!(vram::get(&v, 1, 0), 0x8000);
    }

    #[test]
    fn subtract_works_on_5_bit_values() {
        let mut v = mem();
        vram::set(&mut v, 0, 0, 20);
        plot(&mut v, &Env::default(), &Shade { semi: true, blend: 2, ..FLAT }, 0, 0, [65, 0, 0], (0, 0));
        assert_eq!(vram::get(&v, 0, 0), 12);
    }

    #[test]
    fn a_bright_modulated_texel_is_clamped_before_blending() {
        let mut v = mem();
        vram::set(&mut v, 5, 0, 0x8000 | 31);
        let s = Shade { textured: true, semi: true, blend: 0, depth: 2, ..FLAT };
        plot(&mut v, &Env::default(), &s, 0, 1, [0xFF; 3], (5, 0));
        assert_eq!(vram::get(&v, 0, 1) & 0x1F, 15, "(0 + 31) >> 1");
    }

    #[test]
    fn a_raw_texture_is_not_dithered() {
        let mut v = mem();
        vram::set(&mut v, 5, 0, 8);
        let s = Shade { textured: true, raw: true, dither: true, depth: 2, ..FLAT };
        plot(&mut v, &Env::default(), &s, 0, 0, [0; 3], (5, 0));
        assert_eq!(vram::get(&v, 0, 0), 8, "the matrix adds -4 at (0,0): dithering would give 7");
    }
}
