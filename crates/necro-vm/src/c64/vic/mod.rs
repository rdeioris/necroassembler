//! The 6569 VIC-II (PAL), cycle by cycle, after Christian Bauer's *The MOS 6567/6569 video
//! controller (VIC-II) and its application in the Commodore 64* (a description; no other
//! emulator's code). Every cycle has two halves:
//!
//! - **phase 1** (`phase1`, before the CPU's access): the VIC's own fetch (a g-access, a sprite
//!   pointer or data, a refresh or an idle read), the counters and flip-flops due that cycle, BA
//!   for the cycle (the CPU's RDY), and the cycle's 8 pixels into the frame buffer;
//! - **phase 2** (`step`, after the CPU's access): the c-accesses of a badline and the sprites'
//!   phase-2 s-accesses, which the CPU leaves the bus for (BA low 3 cycles before: reads stall,
//!   writes finish), then the raster compare, and the beam moves on.
//!
//! The parts: `sequencer` (the cycle table, badlines, BA and AEC, VC/VCBASE/RC/VMLI, display and
//! idle state), `graphics` (the modes and the delay line), `border` (the two flip-flops) and
//! `sprites` (their DMA, pixels, priorities and collisions). The constants are in `timing`, cycles
//! in Bauer's numbering, 1 to 63.
//!
//! **The registers** ($D000-$D02E, mirrored every 64 bytes; Bauer §3.2): unused bits read 1
//! ($D016 bits 6-7, $D018 bit 0, $D019 bits 4-6, $D01A bits 4-7, the colours' bits 4-7, and all
//! of $D02F-$D03F). $D011 bit 7 and $D012 read RASTER and write the compare line. $D019 reads the
//! interrupt latches with bit 7 set while one is enabled (the IRQ line); writing 1s clears them.
//! $D01E and $D01F read the collisions and clear them.
//! **The raster IRQ** latches when RASTER equals the compare line in a line's first cycle (line
//! 0: its second, when RASTER goes from 311 to 0). **The light pen** isn't connected: $D013 and
//! $D014 read 0 and its latch never sets (on the machine, joystick 1's fire button pulls it too;
//! not modelled).
//!
//! **The frame** (`frame`): 504 x 312 colour codes, every pixel of every line, row = raster line,
//! column 0 = cycle 1's first pixel (X $194); `timing::VISIBLE_*` is the visible part.

pub mod border;
pub mod graphics;
pub mod sequencer;
pub mod sprites;

use super::bus::Memory;
use super::timing::{CYCLES_PER_LINE, FRAME_HEIGHT, FRAME_WIDTH, LINES, RASTER_IRQ_CYCLE, RASTER_IRQ_CYCLE_LINE0};
use crate::{Component, PagedMem, Reader, Writer};
use border::Border;
use graphics::Pipeline;
use sprites::Sprite;

/// The 16 colours as RGB: Philip "Pepto" Timmermann's published measurements of a PAL 6569.
pub const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00], // black
    [0xFF, 0xFF, 0xFF], // white
    [0x68, 0x37, 0x2B], // red
    [0x70, 0xA4, 0xB2], // cyan
    [0x6F, 0x3D, 0x86], // purple
    [0x58, 0x8D, 0x43], // green
    [0x35, 0x28, 0x79], // blue
    [0xB8, 0xC7, 0x6F], // yellow
    [0x6F, 0x4F, 0x25], // orange
    [0x43, 0x39, 0x00], // brown
    [0x9A, 0x67, 0x59], // light red
    [0x44, 0x44, 0x44], // dark grey
    [0x6C, 0x6C, 0x6C], // grey
    [0x9A, 0xD2, 0x84], // light green
    [0x6C, 0x5E, 0xB5], // light blue
    [0x95, 0x95, 0x95], // light grey
];

/// The bits of a register that read as 1 whatever was written, $D000-$D03F.
fn unused_bits(reg: usize) -> u8 {
    match reg {
        0x16 => 0xC0,
        0x18 => 0x01,
        0x19 => 0x70,
        0x1A => 0xF0,
        0x20..=0x2E => 0xF0,
        0x2F..=0x3F => 0xFF,
        _ => 0x00,
    }
}

/// A half-cycle's access by the VIC-II, for the debugger's `VIC access` lane: what and where (14
/// bits, in the VIC's bank).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The CPU has the half-cycle (phase 2 without a VIC access).
    None,
    /// An idle read ($3FFF, $39FF with ECM).
    Idle(u16),
    /// A DRAM refresh.
    Refresh(u16),
    /// A c-access: the screen code and the colour nibble, into the line buffer.
    C(u16),
    /// A g-access: the graphics byte (in idle state, the idle address).
    G(u16),
    /// Sprite `n`'s pointer.
    P(u8, u16),
    /// Sprite `n`'s data.
    S(u8, u16),
}

impl Access {
    fn save(self, w: &mut Writer) {
        let (k, n, a) = match self {
            Access::None => (0, 0, 0),
            Access::Idle(a) => (1, 0, a),
            Access::Refresh(a) => (2, 0, a),
            Access::C(a) => (3, 0, a),
            Access::G(a) => (4, 0, a),
            Access::P(n, a) => (5, n, a),
            Access::S(n, a) => (6, n, a),
        };
        w.u8(k);
        w.u8(n);
        w.u16(a);
    }

    fn restore(r: &mut Reader) -> Access {
        let (k, n, a) = (r.u8(), r.u8(), r.u16());
        match k {
            1 => Access::Idle(a),
            2 => Access::Refresh(a),
            3 => Access::C(a),
            4 => Access::G(a),
            5 => Access::P(n, a),
            6 => Access::S(n, a),
            _ => Access::None,
        }
    }
}

/// What holds BA low, for the stall lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    /// BA is high.
    None,
    /// A badline's c-accesses.
    Badline,
    /// Sprite `n`'s s-accesses.
    Sprite(u8),
}

/// The 6569 VIC-II: its registers, the sequencer's counters and flip-flops, the sprites and the
/// frame it draws.
#[derive(Clone)]
pub struct Vic {
    /// The registers as written ($D011 bit 7 and $D012 are the compare line's).
    pub regs: [u8; 0x40],
    /// The beam: the line (0-311) and the cycle in it (1-63, Bauer's numbering) that runs next
    /// (`step` moves them on at a cycle's end). RASTER (`raster`) is the line, except in line 0's
    /// cycle 1, where it is still 311.
    pub line: u16,
    /// The cycle (see `line`).
    pub cycle: u8,
    /// The raster compare line (9 bits).
    pub compare: u16,
    /// The interrupt latches ($D019 bits 0-3: raster, sprite-background, sprite-sprite, light pen).
    pub irq_latch: u8,
    /// Frames ended since power-on (a frame ends after line 311's cycle 63).
    pub frame_count: u64,
    /// DEN was set on some cycle of line $30 this frame (the badlines' third condition).
    pub den_seen: bool,
    /// This cycle's badline condition.
    pub badline: bool,
    /// The display state (else idle).
    pub display: bool,
    /// The video counter, its base, the row counter and the line buffer's index (Bauer §3.7.2).
    pub vc: u16,
    /// VC's base, loaded into it in cycle 14.
    pub vcbase: u16,
    /// The row counter: the character line (0-7).
    pub rc: u8,
    /// The line buffer's index.
    pub vmli: u8,
    /// The video matrix line buffer: 40 c-data, code | colour << 8.
    pub matrix: [u16; 40],
    /// The cycles BA has been low in a row, this one included (0: BA high). The VIC has phase 2
    /// (AEC) from the fourth.
    pub ba_low: u8,
    /// What holds BA low this cycle.
    pub stall: Stall,
    /// The refresh counter: $FF in line 0, down one a refresh.
    pub refresh: u8,
    /// The sprites' pointers, as the p-accesses read them.
    pub pointers: [u8; 8],
    /// The 8 sprites' counters, flags and shift registers.
    pub sprites: [Sprite; 8],
    /// The sprite-sprite collision register ($D01E).
    pub mm_collision: u8,
    /// The sprite-background collision register ($D01F).
    pub md_collision: u8,
    /// The border unit's flip-flops.
    pub border: Border,
    /// The graphics' delay line.
    pub pipe: Pipeline,
    /// This cycle's accesses, phase 1 and phase 2.
    pub access: [Access; 2],
    /// The picture: `FRAME_WIDTH` x `FRAME_HEIGHT` colour codes.
    pub frame: PagedMem,
}

impl Default for Vic {
    fn default() -> Self {
        Vic::new()
    }
}

impl Vic {
    /// At power-on: the registers 0, the beam at line 0's cycle 1 (ESTIMATE: Bauer doesn't say
    /// where it starts; any place is a run that is always the same).
    pub fn new() -> Vic {
        Vic {
            regs: [0; 0x40],
            line: 0,
            cycle: 1,
            compare: 0,
            irq_latch: 0,
            frame_count: 0,
            den_seen: false,
            badline: false,
            display: false,
            vc: 0,
            vcbase: 0,
            rc: 0,
            vmli: 0,
            matrix: [0; 40],
            ba_low: 0,
            stall: Stall::None,
            refresh: 0xFF,
            pointers: [0; 8],
            sprites: [Sprite::default(); 8],
            mm_collision: 0,
            md_collision: 0,
            border: Border::new(),
            pipe: Pipeline::new(),
            access: [Access::None; 2],
            frame: PagedMem::new(FRAME_WIDTH * FRAME_HEIGHT),
        }
    }

    /// RASTER, as $D012 and $D011 bit 7 read it.
    pub fn raster(&self) -> u16 {
        if self.line == 0 && self.cycle == 1 {
            LINES as u16 - 1
        } else {
            self.line
        }
    }

    /// The IRQ output: an enabled latch.
    pub fn irq(&self) -> bool {
        self.irq_latch & self.regs[0x1A] & 0x0F != 0
    }

    /// BA: high while the VIC leaves phase 2 to the CPU.
    pub fn ba(&self) -> bool {
        self.ba_low == 0
    }

    /// What holds RDY, for the stall lane.
    pub fn stall_cause(&self) -> &'static str {
        const SPRITES: [&str; 8] =
            ["sprite 0", "sprite 1", "sprite 2", "sprite 3", "sprite 4", "sprite 5", "sprite 6", "sprite 7"];
        match self.stall {
            Stall::Badline => "badline",
            Stall::Sprite(n) => SPRITES[n as usize & 7],
            Stall::None => "VIC-II",
        }
    }

    /// Register `reg` ($00-$3F) without side effects.
    pub fn peek(&self, reg: u8) -> u8 {
        let r = (reg & 0x3F) as usize;
        let v = match r {
            0x11 => (self.regs[0x11] & 0x7F) | ((self.raster() >> 8) as u8) << 7,
            0x12 => self.raster() as u8,
            0x13 | 0x14 => 0,
            0x19 => self.irq_latch | (self.irq() as u8) << 7,
            0x1E => self.mm_collision,
            0x1F => self.md_collision,
            _ => self.regs[r],
        };
        v | unused_bits(r)
    }

    /// A read: the collision registers clear.
    pub fn read(&mut self, reg: u8) -> u8 {
        let v = self.peek(reg);
        match reg & 0x3F {
            0x1E => self.mm_collision = 0,
            0x1F => self.md_collision = 0,
            _ => {}
        }
        v
    }

    /// A write of register `reg` ($00-$3F). A compare line written ($D012, $D011 bit 7) equal to
    /// the line the beam is in latches the raster IRQ at once (ESTIMATE: Bauer only describes the
    /// compare at the start of a line; the 6569 compares continuously and latches on a new match).
    pub fn write(&mut self, reg: u8, v: u8) {
        let r = (reg & 0x3F) as usize;
        let compare = self.compare;
        match r {
            0x11 => {
                self.compare = (self.compare & 0xFF) | ((v as u16 & 0x80) << 1);
                if self.line == super::timing::BADLINE_FIRST && v & 0x10 != 0 {
                    self.den_seen = true;
                }
            }
            0x12 => self.compare = (self.compare & 0x100) | v as u16,
            0x17 => {
                // sprite rule 1: Y expansion's flip-flop is set while MxYE is clear
                for (n, s) in self.sprites.iter_mut().enumerate() {
                    if v & 1 << n == 0 {
                        s.exp_ff = true;
                    }
                }
            }
            0x19 => self.irq_latch &= !(v & 0x0F),
            0x13 | 0x14 | 0x1E | 0x1F | 0x2F..=0x3F => return,
            _ => {}
        }
        if self.compare != compare && self.compare == self.raster() {
            self.irq_latch |= 0x01;
        }
        self.regs[r] = v;
    }

    /// Phase 1 of the cycle, before the CPU's access: the VIC fetches and draws, and sets BA.
    /// `bank` is the VIC's 16 KB bank. The byte it read, which is left on the data bus (the
    /// floating bus).
    pub fn phase1(&mut self, mem: &Memory, bank: u8) -> u8 {
        self.sequence_phase1(mem, bank)
    }

    /// Phase 2, after the CPU's access: the VIC's own phase-2 accesses (`cpu_byte` is what the CPU
    /// left on the bus, which the VIC reads in the 3 cycles BA is low before it has AEC), then the
    /// raster compare; then the beam moves on.
    pub fn step(&mut self, mem: &Memory, bank: u8, cpu_byte: u8) {
        self.sequence_phase2(mem, bank, cpu_byte);
        let compare_cycle = if self.line == 0 { RASTER_IRQ_CYCLE_LINE0 } else { RASTER_IRQ_CYCLE };
        if self.cycle == compare_cycle && self.raster() == self.compare {
            self.irq_latch |= 0x01;
        }
        self.cycle += 1;
        if self.cycle as u64 > CYCLES_PER_LINE {
            self.cycle = 1;
            self.line += 1;
            if self.line == LINES as u16 {
                self.line = 0;
                self.frame_count += 1;
            }
        }
    }

    /// The visible part of the frame (`timing::VISIBLE_*`) as colour codes, a byte a pixel.
    pub fn visible(&self) -> Vec<u8> {
        use super::timing::{VISIBLE_HEIGHT, VISIBLE_WIDTH, VISIBLE_X, VISIBLE_Y};
        let f = self.frame.bytes();
        (VISIBLE_Y..VISIBLE_Y + VISIBLE_HEIGHT)
            .flat_map(|y| &f[y * FRAME_WIDTH + VISIBLE_X..][..VISIBLE_WIDTH])
            .copied()
            .collect()
    }
}

impl Component for Vic {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        w.u16(self.line);
        w.u8(self.cycle);
        w.u16(self.compare);
        w.u8(self.irq_latch);
        w.u64(self.frame_count);
        w.bool(self.den_seen);
        w.bool(self.badline);
        w.bool(self.display);
        w.u16(self.vc);
        w.u16(self.vcbase);
        w.u8(self.rc);
        w.u8(self.vmli);
        for m in self.matrix {
            w.u16(m);
        }
        w.u8(self.ba_low);
        let (k, n) = match self.stall {
            Stall::None => (0, 0),
            Stall::Badline => (1, 0),
            Stall::Sprite(n) => (2, n),
        };
        w.u8(k);
        w.u8(n);
        w.u8(self.refresh);
        w.bytes(&self.pointers);
        for s in &self.sprites {
            s.save(w);
        }
        w.u8(self.mm_collision);
        w.u8(self.md_collision);
        self.border.save(w);
        self.pipe.save(w);
        self.access[0].save(w);
        self.access[1].save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        self.line = r.u16();
        self.cycle = r.u8();
        self.compare = r.u16();
        self.irq_latch = r.u8();
        self.frame_count = r.u64();
        self.den_seen = r.bool();
        self.badline = r.bool();
        self.display = r.bool();
        self.vc = r.u16();
        self.vcbase = r.u16();
        self.rc = r.u8();
        self.vmli = r.u8();
        for m in self.matrix.iter_mut() {
            *m = r.u16();
        }
        self.ba_low = r.u8();
        let (k, n) = (r.u8(), r.u8());
        self.stall = match k {
            1 => Stall::Badline,
            2 => Stall::Sprite(n),
            _ => Stall::None,
        };
        self.refresh = r.u8();
        self.pointers.copy_from_slice(r.bytes());
        for s in self.sprites.iter_mut() {
            s.restore(r);
        }
        self.mm_collision = r.u8();
        self.md_collision = r.u8();
        self.border.restore(r);
        self.pipe.restore(r);
        self.access = [Access::restore(r), Access::restore(r)];
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::Bus;
    use super::super::stub;
    use super::super::timing::{FIRST_X, X_WRAP};
    use super::*;

    pub(crate) fn bus() -> Bus {
        Bus::new(stub::kernal(0xC000), stub::basic(), stub::chargen())
    }

    /// One cycle without a CPU.
    pub(crate) fn cycle(b: &mut Bus) {
        b.before_cpu();
        b.after_cpu();
    }

    /// Runs until `line`'s cycle `c` is next.
    pub(crate) fn run_to(b: &mut Bus, line: u16, c: u8) {
        while (b.vic.line, b.vic.cycle) != (line, c) {
            cycle(b);
        }
    }

    /// The frame's colour at X coordinate `x` of `line`.
    pub(crate) fn px(b: &Bus, line: u16, x: u16) -> u8 {
        let col = (x + X_WRAP - FIRST_X) % X_WRAP;
        b.vic.frame.read8(line as usize * FRAME_WIDTH + col as usize)
    }

    /// The 8 pixels of the character cell (`row`, `col`) of the display window (with YSCROLL 3, the
    /// first row is line $33), its pixel line `y`.
    fn cell(b: &Bus, row: u16, col: u16, y: u16) -> [u8; 8] {
        std::array::from_fn(|i| px(b, 0x33 + row * 8 + y, 0x18 + col * 8 + i as u16))
    }

    /// A bus with the VIC set up as the KERNAL leaves it, characters in RAM at $3000 and the given
    /// $D011 and $D016, after two frames.
    pub(crate) fn screen(d011: u8, d016: u8, setup: impl Fn(&mut Bus)) -> Bus {
        let mut b = bus();
        for (r, v) in [(0x11, d011), (0x16, d016), (0x18, 0x1C), (0x20, 14), (0x21, 6), (0x22, 7), (0x23, 8), (0x24, 9)]
        {
            b.vic.write(r, v);
        }
        setup(&mut b);
        for _ in 0..2 * 19_656 {
            cycle(&mut b);
        }
        b
    }

    #[test]
    fn registers_read_their_unused_bits_as_ones() {
        let mut v = Vic::new();
        v.write(0x16, 0x08);
        v.write(0x20, 0x0E);
        v.write(0x18, 0x14);
        assert_eq!((v.peek(0x16), v.peek(0x20), v.peek(0x18), v.peek(0x3F)), (0xC8, 0xFE, 0x15, 0xFF));
        assert_eq!(v.peek(0x60), 0xFE, "mirrored every 64");
        v.write(0x13, 0x55);
        assert_eq!((v.peek(0x13), v.peek(0x14), v.peek(0x19), v.peek(0x1A)), (0, 0, 0x70, 0xF0), "no light pen");
    }

    #[test]
    fn the_raster_irq_latches_in_the_lines_first_cycle_and_line_0s_second() {
        let mut b = bus();
        b.vic.write(0x11, 0x9B);
        b.vic.write(0x12, 0x05); // line $105
        b.vic.write(0x1A, 0x01);
        run_to(&mut b, 0x104, 63);
        cycle(&mut b);
        assert!(!b.vic.irq(), "not in line $104");
        assert_eq!((b.vic.line, b.vic.cycle, b.vic.peek(0x12), b.vic.peek(0x11) & 0x80), (0x105, 1, 0x05, 0x80));
        cycle(&mut b);
        assert!(b.vic.irq(), "at the end of line $105's cycle 1");
        assert_eq!(b.vic.peek(0x19), 0xF1);
        b.vic.write(0x19, 0x01);
        assert!(!b.vic.irq());
        // writing the same compare line again doesn't latch it; a new one equal to the line does
        b.vic.write(0x12, 0x05);
        cycle(&mut b);
        assert!(!b.vic.irq());
        b.vic.write(0x12, 0x06);
        assert!(!b.vic.irq());
        b.vic.write(0x12, 0x05);
        assert!(b.vic.irq(), "written equal to the line, after its first cycle");
        b.vic.write(0x19, 0x01);
        b.vic.write(0x11, 0x1B); // the compare line $005: not this line
        assert!(!b.vic.irq());
        // line 0: RASTER is still 311 in its cycle 1; the IRQ comes in cycle 2
        b.vic.write(0x12, 0x00);
        run_to(&mut b, 0, 1);
        assert_eq!((b.vic.peek(0x12), b.vic.peek(0x11) & 0x80), (0x37, 0x80), "311 = $137");
        cycle(&mut b);
        assert!(!b.vic.irq());
        assert_eq!(b.vic.peek(0x12), 0x00);
        cycle(&mut b);
        assert!(b.vic.irq());
        assert_eq!(b.vic.frame_count, 1);
    }

    #[test]
    fn a_badline_holds_ba_from_cycle_12_to_54() {
        let mut b = bus();
        b.vic.write(0x11, 0x1B);
        run_to(&mut b, 0x33, 1);
        let mut low = vec![];
        for _ in 0..63 {
            b.before_cpu();
            if !b.vic.ba() {
                low.push(b.vic.cycle);
                assert_eq!(b.vic.stall_cause(), "badline");
            }
            b.after_cpu();
        }
        assert_eq!(low, (12..=54).collect::<Vec<u8>>());
        // not a badline: YSCROLL doesn't match
        run_to(&mut b, 0x34, 1);
        for _ in 0..63 {
            b.before_cpu();
            assert!(b.vic.ba());
            b.after_cpu();
        }
        // DEN clear on line $30: no badline in the frame
        b.vic.write(0x11, 0x0B);
        run_to(&mut b, 0x31, 1);
        b.vic.write(0x11, 0x1B);
        run_to(&mut b, 0x3B, 1);
        for _ in 0..63 {
            b.before_cpu();
            assert!(b.vic.ba());
            b.after_cpu();
        }
    }

    #[test]
    fn the_standard_text_mode_and_the_border() {
        let b = screen(0x1B, 0x08, |b| {
            b.mem.ram.write8(0x0400, 1);
            b.mem.ram.write8(0x0400 + 41, 1);
            b.mem.colour.write8(0, 5);
            b.mem.colour.write8(41, 2);
            b.mem.ram.write8(0x3008, 0b1010_0000);
            b.mem.ram.write8(0x300F, 0b0000_0001);
        });
        assert_eq!(cell(&b, 0, 0, 0), [5, 6, 5, 6, 6, 6, 6, 6]);
        assert_eq!(cell(&b, 0, 0, 7), [6, 6, 6, 6, 6, 6, 6, 5]);
        assert_eq!(cell(&b, 1, 1, 0), [2, 6, 2, 6, 6, 6, 6, 6]);
        // the border: left of X $18, right from $158, above line $33 and from $FB
        assert_eq!((px(&b, 0x33, 0x17), px(&b, 0x33, 0x157), px(&b, 0x33, 0x158)), (14, 6, 14));
        assert_eq!((px(&b, 0x32, 0x100), px(&b, 0xFA, 0x100), px(&b, 0xFB, 0x100)), (14, 6, 14));
    }

    #[test]
    fn xscroll_moves_the_pixels_and_38_columns_hide_them() {
        let b = screen(0x1B, 0x03, |b| {
            b.mem.ram.write8(0x0400, 1);
            b.mem.colour.write8(0, 5);
            b.mem.ram.write8(0x3008, 0b1000_0001);
        });
        // CSEL 0: the window from $1F; XSCROLL 3: the cell's dots at $1B and $22
        assert_eq!((px(&b, 0x33, 0x1E), px(&b, 0x33, 0x1F)), (14, 6));
        assert_eq!((px(&b, 0x33, 0x22), px(&b, 0x33, 0x23)), (5, 6));
        assert_eq!((px(&b, 0x33, 0x14E), px(&b, 0x33, 0x14F)), (6, 14));
    }

    #[test]
    fn the_other_modes() {
        let setup = |b: &mut Bus| {
            b.mem.ram.write8(0x0400, 0xC1);
            b.mem.colour.write8(0, 0x0D);
            for c in [0x01, 0xC1] {
                b.mem.ram.write8(0x3000 + c * 8, 0b00_01_10_11);
            }
            b.mem.ram.write8(0x2000, 0b00_01_10_11);
        };
        // multicolour text, colour bit 3 set: b0, b1, b2, colour & 7
        assert_eq!(cell(&screen(0x1B, 0x18, setup), 0, 0, 0), [6, 6, 7, 7, 8, 8, 5, 5]);
        // ECM: code bits 6-7 = 3, b3; the glyph is code $01's
        assert_eq!(cell(&screen(0x5B, 0x08, setup), 0, 0, 0), [9, 9, 9, 13, 13, 9, 13, 13]);
        // standard bitmap at $2000 ($D018 bit 3): the code's nibbles, $C (1s) and $1 (0s)
        assert_eq!(cell(&screen(0x3B, 0x08, setup), 0, 0, 0), [1, 1, 1, 12, 12, 1, 12, 12]);
        // multicolour bitmap: b0, high nibble, low nibble, colour RAM
        assert_eq!(cell(&screen(0x3B, 0x18, setup), 0, 0, 0), [6, 6, 12, 12, 1, 1, 13, 13]);
        // the invalid modes are black
        for d011 in [0x7B, 0x5B] {
            for d016 in [0x08, 0x18] {
                if (d011, d016) != (0x5B, 0x08) {
                    assert_eq!(cell(&screen(d011, d016, setup), 0, 0, 0), [0; 8], "{d011:02X} {d016:02X}");
                }
            }
        }
    }

    #[test]
    fn the_idle_state_shows_3fff() {
        // YSCROLL 7: the first badline is $37, so lines $33-$36 of the window are idle
        let b = screen(0x1F, 0x08, |b| {
            b.mem.ram.write8(0x3FFF, 0x81);
            b.mem.ram.write8(0x39FF, 0x18);
        });
        let line = |b: &Bus, l| -> Vec<u8> { (0..16).map(|i| px(b, l, 0x18 + i)).collect() };
        let dots = [0, 6, 6, 6, 6, 6, 6, 0];
        assert_eq!(line(&b, 0x33), [dots, dots].concat());
        assert_eq!(line(&b, 0x36), [dots, dots].concat());
        assert_ne!(line(&b, 0x37), [dots, dots].concat(), "display state from the badline");
        // ECM reads $39FF; in idle state its 0s are b0
        let b = screen(0x5F, 0x08, |b| b.mem.ram.write8(0x39FF, 0x18));
        assert_eq!(line(&b, 0x34)[..8], [6, 6, 6, 0, 0, 6, 6, 6]);
        // DEN off: all border
        let b = screen(0x0B, 0x08, |_| {});
        assert_eq!((px(&b, 0x80, 0x100), px(&b, 0x33, 0x18)), (14, 14));
    }

    #[test]
    fn rsel_switched_on_line_f9_opens_the_bottom_border() {
        let mut b = bus();
        for (r, v) in [(0x11, 0x1B), (0x16, 0x08), (0x18, 0x1C), (0x20, 14), (0x21, 6)] {
            b.vic.write(r, v);
        }
        b.mem.ram.write8(0x3FFF, 0xF0);
        run_to(&mut b, 0xF9, 10);
        b.vic.write(0x11, 0x13); // RSEL 0
        run_to(&mut b, 0x130, 1);
        // the lower border shows the idle state's $3FFF (black, then b0) between X $18 and $157,
        // the side borders stay
        for l in [0xFB, 0x100, 0x12C] {
            let row: Vec<u8> = (0..8).map(|i| px(&b, l, 0x18 + i)).collect();
            assert_eq!(row, [0, 0, 0, 0, 6, 6, 6, 6], "line {l:X}");
            assert_eq!(px(&b, l, 0x17), 14);
        }
        // the top border is open too, down to the top compare ($33 with RSEL 1 again)
        run_to(&mut b, 0x20, 1);
        b.vic.write(0x11, 0x1B);
        run_to(&mut b, 0x34, 1);
        assert_eq!((px(&b, 0x10, 0x18), px(&b, 0x32, 0x18)), (0, 0));
        // the next frame, RSEL left at 1, closes at $FB
        run_to(&mut b, 0x130, 1);
        assert_eq!(px(&b, 0x100, 0x18), 14);
    }

    /// The background registers are looked up as the pixels come out: a $D021 write shows from
    /// the next cycle's first pixel, the delay line's pixels from bytes fetched before it included.
    #[test]
    fn a_background_write_shows_from_the_next_pixel_out() {
        let mut b = screen(0x1B, 0x08, |_| {});
        run_to(&mut b, 0x40, 31);
        b.vic.write(0x21, 2);
        run_to(&mut b, 0x41, 1);
        // cycle 31 starts at X $8C; its first 4 pixels are cycle 30's g-access's
        assert_eq!((px(&b, 0x40, 0x8B), px(&b, 0x40, 0x8C), px(&b, 0x40, 0x8F)), (6, 2, 2));
        // under the vertical border, the background is b0 as it is then too
        run_to(&mut b, 0x100, 1);
        b.vic.write(0x20, 0x06);
        assert_eq!(px(&b, 0xFB, 0x100), 14);
    }

    #[test]
    fn the_float_is_the_vics_fetch() {
        let mut b = bus();
        b.vic.write(0x11, 0x1B);
        b.mem.ram.write8(0x3FFF, 0xA5);
        run_to(&mut b, 0x10, 2);
        b.before_cpu();
        assert_eq!((b.vic.access[0], b.float), (Access::Idle(0x3FFF), 0xA5));
        b.after_cpu();
        run_to(&mut b, 0x10, 11);
        b.before_cpu();
        assert_eq!(b.vic.access[0], Access::Refresh(0x3F00 | (0xFF - 5 * 0x10)));
    }
}
