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
