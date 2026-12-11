//! The PPU on its own, driven a CPU cycle at a time as `Bus` does: the CPU's access (if any) at the
//! top of the cycle, then three dots, the NMI line latched after the first.

use super::*;
use crate::nes::timing::{DOTS_PER_FRAME, PRE_RENDER_LINE, VBLANK_LINE};

struct Rig {
    ppu: Ppu,
    cart: Cartridge,
    cycle: u64,
    /// The cycles at whose top the CPU saw NMI asserted.
    nmi_seen: Vec<u64>,
}

/// The dot that sets the vertical blank flag, counted from line 0 dot 0.
const VBLANK_DOT: u32 = VBLANK_LINE as u32 * DOTS as u32 + 1;

impl Rig {
    /// The PPU at power-on, with an NROM cartridge with CHR RAM.
    fn new() -> Rig {
        let mut f = b"NES\x1A\x01\x00\x00\x00".to_vec();
        f.resize(16 + 0x4000, 0);
        Rig { ppu: Ppu::new(false), cart: Cartridge::from_ines(&f).unwrap(), cycle: 0, nmi_seen: vec![] }
    }

    /// Past the power-on reset, NMI on, the flags clear, the next dot `dot` (from line 0 dot 0).
    fn at(dot: u32) -> Rig {
        let mut r = Rig::new();
        (r.ppu.resetting, r.ppu.ctrl, r.ppu.status) = (false, 0x80, 0);
        (r.ppu.line, r.ppu.dot) = ((dot / DOTS as u32) as u16, (dot % DOTS as u32) as u16);
        r
    }

    fn dots(&mut self) {
        if self.ppu.nmi() {
            self.nmi_seen.push(self.cycle);
        }
    }

    fn after(&mut self) {
        self.ppu.step(&mut self.cart);
        self.ppu.sample_nmi();
        self.ppu.step(&mut self.cart);
        self.ppu.step(&mut self.cart);
        self.cycle += 1;
    }

    /// A cycle with no PPU access.
    fn tick(&mut self) {
        self.dots();
        self.after();
    }

    fn run_to(&mut self, cycle: u64) {
        while self.cycle < cycle {
            self.tick();
        }
    }

    /// A cycle that reads register `reg`.
    fn read(&mut self, reg: u16) -> u8 {
        self.dots();
        let v = self.ppu.cpu_read(reg, &mut self.cart, self.cycle);
        self.after();
        v
    }

    /// A cycle that writes register `reg`.
    fn write(&mut self, reg: u16, v: u8) {
        self.dots();
        self.ppu.cpu_write(reg, v, &mut self.cart, self.cycle);
        self.after();
    }

    /// The PPU address `addr` through $2006, twice.
    fn set_addr(&mut self, addr: u16) {
        self.write(6, (addr >> 8) as u8);
        self.write(6, addr as u8);
    }
}

#[test]
fn the_vertical_blank_flag_first_reads_set_in_cpu_cycle_27384_then_a_frame_later() {
    let mut r = Rig::new();
    r.ppu.status = 0;
    r.run_to(27_383);
    assert_eq!(r.read(2) & 0x80, 0);
    assert_eq!(r.read(2) & 0x80, 0x80, "cycle 27,384");
    // with rendering off a frame is 89,342 dots: 29,780.67 cycles
    // (a read in cycle 57,164 would be on the dot before the flag's, and stop it rising)
    r.run_to(57_163);
    assert_eq!(r.read(2) & 0x80, 0);
    r.run_to(57_165);
    assert_eq!(r.read(2) & 0x80, 0x80, "cycle 57,165");
}

#[test]
fn the_flag_falls_on_the_pre_render_line() {
    let mut r = Rig::at(PRE_RENDER_LINE as u32 * DOTS as u32 - 3);
    r.ppu.status = 0xE0;
    r.tick();
    assert_eq!(r.ppu.status, 0xE0);
    r.tick();
    assert_eq!(r.ppu.status, 0, "line 261 dot 1 clears all three flags");
}

#[test]
fn writes_are_ignored_until_the_pre_render_line_after_power_on() {
    let mut r = Rig::new();
    r.run_to(29_656);
    r.write(5, 0x10);
    r.write(0, 0x80);
    assert_eq!((r.ppu.ctrl, r.ppu.w, r.ppu.t), (0, false, 0), "up to cycle 29,657: ignored, w not flipped");
    assert_eq!(r.cycle, 29_658);
    let mut r = Rig::new();
    r.run_to(29_658);
    r.write(0, 0x80);
    assert_eq!(r.ppu.ctrl, 0x80, "cycle 29,658: taken");
    // OAMADDR, OAMDATA and PPUDATA work from the start
    let mut r = Rig::new();
    r.write(3, 5);
    r.write(4, 0x77);
    assert_eq!(r.ppu.oam.read8(5), 0x77);
}

/// A $2002 read in the cycle whose first dot is the flag's dot + `k`: what it reads, whether the
/// flag is set after it settles, and whether the CPU saw the NMI.
fn race(k: i32) -> (u8, bool, bool) {
    let mut r = Rig::at((VBLANK_DOT as i32 + k - 30) as u32);
    for _ in 0..10 {
        r.tick();
    }
    assert_eq!(r.ppu.line as u32 * DOTS as u32 + r.ppu.dot as u32, (VBLANK_DOT as i32 + k) as u32);
    let v = r.read(2);
    for _ in 0..10 {
        r.tick();
    }
    let flag = r.ppu.status & 0x80 != 0;
    (v & 0x80, flag, !r.nmi_seen.is_empty())
}

#[test]
fn the_2002_read_races_the_flag_and_the_nmi() {
    assert_eq!(race(-1), (0, true, true), "two dots before: normal");
    assert_eq!(race(0), (0, false, false), "the dot before: reads clear, the flag never rises, no NMI");
    assert_eq!(race(1), (0x80, false, false), "the flag's dot: reads set, clears it, no NMI");
    assert_eq!(race(2), (0x80, false, false), "the dot after: the same");
    assert_eq!(race(3), (0x80, false, true), "later: reads set, clears it, the NMI comes");
}

#[test]
fn enabling_nmi_during_vertical_blank_asserts_it_at_once() {
    let mut r = Rig::at(VBLANK_DOT + 3);
    (r.ppu.ctrl, r.ppu.status) = (0, 0x80);
    r.tick();
    assert!(r.nmi_seen.is_empty());
    r.write(0, 0x80);
    r.tick();
    assert_eq!(r.nmi_seen, [2]);
    // off and on again: a second edge
    r.write(0, 0);
    r.write(0, 0x80);
    r.tick();
    assert_eq!(r.nmi_seen, [2, 3, 5]);
}

#[test]
fn an_odd_frame_skips_a_dot_with_rendering_on() {
    let mut r = Rig::at(0);
    r.ppu.mask = 0x08;
    let mut lengths = vec![];
    let mut dots = 0;
    let mut frame = r.ppu.frame_count;
    while lengths.len() < 4 {
        r.ppu.step(&mut r.cart);
        dots += 1;
        if r.ppu.frame_count != frame {
            frame = r.ppu.frame_count;
            lengths.push((r.ppu.odd, dots));
            dots = 0;
        }
    }
    // (the frame begun, the one that ended's length)
    assert_eq!(
        lengths,
        [(true, DOTS_PER_FRAME), (false, DOTS_PER_FRAME - 1), (true, DOTS_PER_FRAME), (false, DOTS_PER_FRAME - 1)]
    );
    r.ppu.mask = 0;
    let start = r.ppu.frame_count;
    let mut n = 0;
    while r.ppu.frame_count < start + 2 {
        r.ppu.step(&mut r.cart);
        n += 1;
    }
    assert_eq!(n, 2 * DOTS_PER_FRAME, "rendering off: no skip");
}

#[test]
fn the_scroll_registers_follow_the_worked_example() {
    // NESdev "PPU scrolling": $2000 = 0, read $2002, $2005 = $7D, $5E, $2006 = $3D, $F0
    let mut r = Rig::at(0);
    r.ppu.ctrl = 0;
    r.write(0, 0x00);
    assert_eq!(r.ppu.t & 0x0C00, 0);
    r.read(2);
    assert!(!r.ppu.w);
    r.write(5, 0x7D);
    assert_eq!((r.ppu.t, r.ppu.x, r.ppu.w), (0x000F, 5, true));
    r.write(5, 0x5E);
    assert_eq!((r.ppu.t, r.ppu.w), (0x616F, false));
    r.write(6, 0x3D);
    assert_eq!((r.ppu.t, r.ppu.w), (0x3D6F, true));
    r.write(6, 0xF0);
    assert_eq!((r.ppu.t, r.ppu.v, r.ppu.w), (0x3DF0, 0x3DF0, false));
    // PPUCTRL's nametable bits go into t's bits 10-11
    r.write(0, 0x00);
    assert_eq!(r.ppu.t, 0x31F0);
}

#[test]
fn v_increments_wrap_into_the_nametable_bits() {
    let mut p = Ppu::new(false);
    p.v = 0x001F;
    p.inc_coarse_x();
    assert_eq!(p.v, 0x0400);
    p.v = 0x7000 | 29 << 5;
    p.inc_y();
    assert_eq!(p.v, 0x0800);
    p.v = 0x7000 | 31 << 5 | 0x0800;
    p.inc_y();
    assert_eq!(p.v, 0x0800, "31 wraps to 0 without switching");
    p.v = 0x6000 | 3 << 5;
    p.inc_y();
    assert_eq!(p.v, 0x7000 | 3 << 5);
}

#[test]
fn ppudata_reads_through_the_buffer_and_palette_reads_at_once() {
    let mut r = Rig::at(0);
    r.ppu.ctrl = 0;
    r.set_addr(0x2105);
    r.write(7, 0x11);
    r.write(7, 0x22);
    r.set_addr(0x2105);
    let reads: Vec<u8> = (0..3).map(|_| r.read(7)).collect();
    assert_eq!(reads[1..], [0x11, 0x22], "the first read returns the stale buffer");
    // +32
    r.write(0, 0x04);
    r.set_addr(0x2200);
    r.write(7, 0x33);
    assert_eq!(r.ppu.v, 0x2220);
    // the palette: $3F10 is $3F00; a read is direct, bits 7-6 from the latch
    r.write(0, 0x00);
    r.set_addr(0x3F10);
    r.write(7, 0xFF);
    assert_eq!(r.ppu.palette.read8(0), 0x3F);
    r.set_addr(0x3F00);
    assert_eq!(r.read(7), 0x3F, "the latch holds $00 from the last write");
    // greyscale applies to palette reads, and to peek
    r.ppu.mem_write(&mut r.cart, 0x3F01, 0x2A);
    r.set_addr(0x3F01);
    r.write(1, 0x01);
    assert_eq!(r.ppu.peek(7, &r.cart) & 0x3F, 0x20);
    assert_eq!(r.read(7) & 0x3F, 0x20);
    r.write(1, 0x00);
    r.set_addr(0x3F00);
    r.read(7);
    // the buffer took the nametable byte under it ($2F00)
    assert_eq!(r.ppu.read_buffer, r.ppu.mem_read(&r.cart, 0x2F00));
}

#[test]
fn the_io_latch_returns_on_write_only_registers_and_decays() {
    let mut r = Rig::at(0);
    r.write(0, 0x5A);
    assert_eq!(r.read(1), 0x5A);
    assert_eq!(r.read(2) & 0x1F, 0x1A, "$2002's low bits are the latch's");
    let later = r.cycle + crate::nes::timing::PPU_OPEN_BUS_DECAY;
    assert_eq!(r.ppu.io_latch(later), 0, "every bit decayed");
    // a write drives all eight bits again
    r.run_to(r.cycle + 5);
    r.write(3, 0xFF);
    assert_eq!(r.ppu.io_latch(r.cycle + crate::nes::timing::PPU_OPEN_BUS_DECAY - 2), 0xFF);
}

#[test]
fn an_attribute_bytes_bits_2_to_4_are_never_stored() {
    let mut r = Rig::at(0);
    r.write(3, 0);
    for _ in 0..8 {
        r.write(4, 0xFF);
    }
    assert_eq!(r.ppu.oam.bytes()[..8], [0xFF, 0xFF, 0xE3, 0xFF, 0xFF, 0xFF, 0xE3, 0xFF]);
    r.write(3, 6);
    assert_eq!(r.read(4), 0xE3);
}

/// Pattern tile 1: row y is `0xF0 >> y` in plane 0 and `0x0F` in plane 1, so its colours change
/// along the row; the nametable has tile 1 at (0, 0), and the attributes palette 2 there.
fn tile_rig() -> Rig {
    let mut r = Rig::at(PRE_RENDER_LINE as u32 * DOTS as u32);
    r.ppu.ctrl = 0;
    for y in 0..8 {
        r.cart.ppu_write(0x10 + y, 0xF0);
        r.cart.ppu_write(0x18 + y, 0x3C);
    }
    r.ppu.mem_write(&mut r.cart, 0x2000, 1);
    r.ppu.mem_write(&mut r.cart, 0x23C0, 2);
    for (i, c) in [0x0F, 0x01, 0x02, 0x03, 0x0F, 0x11, 0x12, 0x13, 0x0F, 0x21, 0x22, 0x23].iter().enumerate() {
        r.ppu.mem_write(&mut r.cart, 0x3F00 + i as u16, *c);
    }
    r.ppu.mask = 0x0A;
    r
}

fn row0(r: &Rig) -> Vec<u16> {
    (0..10).map(|x| r.ppu.frame.read16(x * 2)).collect()
}

#[test]
fn the_background_draws_a_tile_with_its_attribute_palette() {
    let mut r = tile_rig();
    r.run_to(400);
    // plane 0 F0, plane 1 3C: colours 1 1 3 3 2 2 0 0, palette 2; then tile 0 (all backdrop)
    assert_eq!(row0(&r), [0x21, 0x21, 0x23, 0x23, 0x22, 0x22, 0x0F, 0x0F, 0x0F, 0x0F]);
    // fine X 3 shifts it left by 3 pixels
    let mut r = tile_rig();
    r.ppu.x = 3;
    r.run_to(400);
    assert_eq!(row0(&r)[..6], [0x23, 0x22, 0x22, 0x0F, 0x0F, 0x0F]);
    // the left 8 pixels hidden, greyscale and emphasis
    let mut r = tile_rig();
    r.ppu.mask = 0x08 | 0x01 | 0x20;
    r.run_to(400);
    let red = 1 << 6;
    assert_eq!(row0(&r)[6..], [red, red, red, red]);
    assert_eq!(row0(&r)[0], red, "the backdrop $0F greyscaled is $00");
}

#[test]
fn with_rendering_off_the_backdrop_or_the_palette_entry_at_v_is_drawn() {
    let mut r = tile_rig();
    r.ppu.mask = 0;
    r.ppu.mem_write(&mut r.cart, 0x3F05, 0x2A);
    r.ppu.v = 0x2000;
    r.run_to(400);
    assert_eq!(row0(&r)[0], 0x0F);
    let mut r = tile_rig();
    r.ppu.mask = 0;
    r.ppu.mem_write(&mut r.cart, 0x3F05, 0x2A);
    r.ppu.v = 0x3F05;
    r.run_to(400);
    assert_eq!(row0(&r)[0], 0x2A);
}

#[test]
fn a_snapshot_mid_line_continues_identically() {
    let mut a = tile_rig();
    a.run_to(500);
    let mut w = Writer::new();
    a.ppu.save(&mut w);
    let mut b = tile_rig();
    let mut rd = Reader::new(&w.buf);
    b.ppu.restore(&mut rd);
    assert!(rd.done());
    b.ppu.frame.write_slice(0, a.ppu.frame.bytes());
    b.cycle = a.cycle;
    a.run_to(30_000);
    b.run_to(30_000);
    assert_eq!(a.ppu.frame.bytes(), b.ppu.frame.bytes());
    assert_eq!((a.ppu.v, a.ppu.line, a.ppu.dot), (b.ppu.v, b.ppu.line, b.ppu.dot));
}

/// `tile_rig` with the sprites on (no clipping), every sprite off screen (Y $FF), tile 2 solid
/// colour 1, and sprite palette 0 = $16 $27 $18.
fn sprite_rig(sprites: &[(u8, u8, u8, u8)]) -> Rig {
    let mut r = tile_rig();
    r.ppu.mask = 0x1E;
    for a in 0..256 {
        r.ppu.oam.write8(a, 0xFF);
    }
    for (i, &(y, tile, attr, x)) in sprites.iter().enumerate() {
        r.ppu.oam.write_slice(i * 4, &[y, tile, attr, x]);
    }
    for y in 0..8 {
        r.cart.ppu_write(0x20 + y, 0xFF);
    }
    for (i, c) in [0x16, 0x27, 0x18].iter().enumerate() {
        r.ppu.mem_write(&mut r.cart, 0x3F11 + i as u16, *c);
    }
    r
}

/// Steps dot by dot until the frame's line `until`; the (line, dot) whose step set status bit `bit`.
fn dot_setting(r: &mut Rig, bit: u8, until: u16) -> Option<(u16, u16)> {
    let mut found = None;
    loop {
        let (line, dot) = (r.ppu.line, r.ppu.dot);
        if line == until && dot == 0 {
            return found;
        }
        let before = r.ppu.status & bit;
        r.ppu.step(&mut r.cart);
        if found.is_none() && before == 0 && r.ppu.status & bit != 0 {
            found = Some((line, dot));
        }
    }
}

#[test]
fn sprite_0_hit_sets_on_the_dot_after_its_pixel() {
    // sprite 0 at Y 0 (drawn from line 1), x 2, over tile 1's opaque pixels 0-5
    let mut r = sprite_rig(&[(0, 2, 0, 2)]);
    assert_eq!(dot_setting(&mut r, 0x40, 20), Some((1, 4)), "pixel 2 is drawn on dot 3");
    // the flag stays until the pre-render line
    assert_ne!(r.ppu.status & 0x40, 0);
    // another sprite than 0 doesn't hit
    let mut r = sprite_rig(&[(0xFF, 0, 0, 0), (0, 2, 0, 2)]);
    assert_eq!(dot_setting(&mut r, 0x40, 20), None);
}

#[test]
fn sprite_0_hit_is_not_at_x_255_nor_in_a_hidden_left_column() {
    let at = |x: u8, column: u16, mask: u8| {
        let mut r = sprite_rig(&[(0, 2, 0, x)]);
        r.ppu.mem_write(&mut r.cart, 0x2000 + column, 2);
        r.ppu.mask = mask;
        dot_setting(&mut r, 0x40, 20)
    };
    assert_eq!(at(255, 31, 0x1E), None, "x = 255");
    assert_eq!(at(254, 31, 0x1E), Some((1, 256)));
    // row 1 (lines 8-15): tile 2 at columns 0 and 1, sprite 0 over x 4-11
    let clipped = |mask: u8| {
        let mut r = sprite_rig(&[(8, 2, 0, 4)]);
        r.ppu.mem_write(&mut r.cart, 0x2020, 2);
        r.ppu.mem_write(&mut r.cart, 0x2021, 2);
        r.ppu.mask = mask;
        dot_setting(&mut r, 0x40, 30)
    };
    assert_eq!(clipped(0x18), Some((9, 10)), "the left 8 pixels hidden: the first hit is at x 8");
    assert_eq!(clipped(0x1E), Some((9, 6)));
}

#[test]
fn nine_sprites_on_a_line_set_the_overflow_flag() {
    let eight: Vec<(u8, u8, u8, u8)> = (0..8).map(|i| (10, 2, 0, i * 16)).collect();
    let mut r = sprite_rig(&eight);
    assert_eq!(dot_setting(&mut r, 0x20, 40), None);
    let mut nine = eight.clone();
    nine.push((12, 2, 0, 200));
    let mut r = sprite_rig(&nine);
    let (line, dot) = dot_setting(&mut r, 0x20, 40).unwrap();
    assert_eq!(line, 12, "found on the line it is in range");
    assert!((65..=256).contains(&dot), "during evaluation: {dot}");
    // only 8 are drawn: the ninth's pixels at x 200 on line 13 stay background
    assert_eq!(r.ppu.frame.read16((13 * 256 + 200) * 2), 0x0F);
}

#[test]
fn the_overflow_check_scans_diagonally() {
    // 8 sprites on line 10, sprite 8 off the line, sprite 9's *tile* byte 10: the buggy check reads
    // sprite 8's Y, then sprite 9's byte 1 as a Y, and finds an overflow that isn't there
    let mut s: Vec<(u8, u8, u8, u8)> = (0..8).map(|i| (10, 2, 0, i * 16)).collect();
    s.push((100, 2, 0, 0));
    s.push((200, 10, 0, 0));
    let mut r = sprite_rig(&s);
    assert!(dot_setting(&mut r, 0x20, 40).is_some(), "a false positive");
    // and a real ninth sprite missed: sprite 8 off the line, sprite 9 on it, but the check reads
    // sprite 9's tile byte ($02) as its Y
    s[8] = (100, 2, 0, 0);
    s[9] = (10, 2, 0, 0);
    let mut r = sprite_rig(&s);
    assert_eq!(dot_setting(&mut r, 0x20, 40), None, "a false negative");
}

#[test]
fn sprites_flip_and_go_behind_the_background() {
    // tile 1 (colours 1 1 3 3 2 2 0 0) as a sprite at x 16, line 1; flipped, then behind tile 2
    let row = |r: &Rig| -> Vec<u16> { (16..24).map(|x| r.ppu.frame.read16((256 + x) * 2)).collect() };
    let mut r = sprite_rig(&[(0, 1, 0, 16)]);
    r.run_to(800);
    assert_eq!(row(&r), [0x16, 0x16, 0x18, 0x18, 0x27, 0x27, 0x0F, 0x0F]);
    let mut r = sprite_rig(&[(0, 1, 0x40, 16)]);
    r.run_to(800);
    assert_eq!(row(&r), [0x0F, 0x0F, 0x27, 0x27, 0x18, 0x18, 0x16, 0x16]);
    // behind an opaque background (tile 2, palette 0 colour 1 = $01): the background shows
    let mut r = sprite_rig(&[(0, 1, 0x20, 16)]);
    r.ppu.mem_write(&mut r.cart, 0x2002, 2);
    r.run_to(800);
    assert_eq!(row(&r), [0x01; 8]);
    // in front of it
    let mut r = sprite_rig(&[(0, 1, 0x00, 16)]);
    r.ppu.mem_write(&mut r.cart, 0x2002, 2);
    r.run_to(800);
    assert_eq!(row(&r)[..2], [0x16, 0x16]);
    assert_eq!(row(&r)[6..], [0x01, 0x01]);
}

#[test]
fn an_8x16_sprite_takes_its_table_from_the_tile() {
    let mut p = Ppu::new(false);
    p.ctrl = 0x20;
    p.line = 19;
    p.sprites.secondary[..4].copy_from_slice(&[10, 0x03, 0x00, 0]);
    assert_eq!(p.sprite_pattern(0), 0x1000 | 3 << 4 | 1, "row 9: the bottom tile, $03 | 1");
    p.sprites.secondary[2] = 0x80;
    assert_eq!(p.sprite_pattern(0), 0x1000 | 2 << 4 | 6, "flipped: row 6 of the top tile");
}

#[test]
fn oamaddr_is_cleared_over_257_to_320_and_2004_reads_the_evaluation() {
    let mut r = sprite_rig(&[(0, 2, 0, 2)]);
    r.run_to(120); // line 0, dot 19
    assert_eq!(r.ppu.line, 0);
    r.ppu.oam_addr = 5;
    while r.ppu.dot != 30 {
        r.ppu.step(&mut r.cart);
    }
    assert_eq!(r.ppu.cpu_read(4, &mut r.cart, r.cycle), 0xFF, "secondary OAM being cleared");
    while r.ppu.dot != 66 {
        r.ppu.step(&mut r.cart);
    }
    assert_eq!(r.ppu.cpu_read(4, &mut r.cart, r.cycle), 0, "sprite 0's Y, just read");
    while r.ppu.dot != 259 {
        r.ppu.step(&mut r.cart);
    }
    assert_eq!(r.ppu.oam_addr, 0);
    assert_eq!(r.ppu.cpu_read(4, &mut r.cart, r.cycle), 2, "slot 0's tile, being fetched");
    r.ppu.mask = 0;
    r.ppu.oam_addr = 1;
    assert_eq!(r.ppu.cpu_read(4, &mut r.cart, r.cycle), 2, "rendering off: OAM at OAMADDR");
}
