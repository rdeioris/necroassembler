//! The VDP's access slots: a line is 171 slots, one every two pixels (slot `s` starts at pixel
//! 2s), each a VRAM fetch of the picture, a refresh, or free for the CPU. The tables and their
//! sources are in `sms/timing.rs`.
//!
//! - **Mode 4, rendering** (`MODE4`): the slots of the capture timing.rs cites, from
//!   `SLOT_CAPTURE_START`: the next line's sprites' X, pattern number and pattern row, the Y of all
//!   64 sprites two a slot, the 32 columns' name table words and pattern rows, and 19 CPU slots.
//! - **Not rendering** (`BLANK`): a refresh and a CPU slot alternating, 85 CPU slots.
//! - **The TMS9918 modes, rendering** (`LEGACY`, Graphic I and II, Multicolor): no capture of the
//!   Master System's VDPs in these modes was published, so `MODE4`'s layout is kept with the TMS9918's
//!   fetches in its slots (ESTIMATE, to move to `timing.rs` at consolidation): the first sprite block
//!   fetches the next line's four sprites (each its X, pattern number and colour, then its pattern
//!   row's left and right bytes: the TMS9918A data manual's four sprites a line), the second sprite
//!   block is free for the CPU, the Y slots check one sprite each (sprites 0-31), and each column's
//!   two pattern slots fetch its pattern byte, then its colour byte. 31 CPU slots, the largest gap
//!   16 slots (32 pixels, 6 µs): within the TMS9918A data manual's worst case of 8 µs between
//!   accesses in Graphic I and II.
//! - **Text** (`TEXT`): forty columns of six pixels, each a name and a pattern slot and a CPU slot
//!   (column k's name at slot 3k - 2, its row ready eight pixels before its first, `8 + 6k`), the
//!   other 51 slots refresh and CPU alternating as on a blank line: 65 CPU slots, at most 4 slots
//!   (8 pixels, 1.5 µs) apart, within the manual's 2 µs for Text mode. ESTIMATE, as `LEGACY`. The
//!   invalid text mode (`legacy.rs`) takes it too; Text has no sprites, so no sprite slots.
//!
//! A line's fetches run from its first sprite Y slot (`PHASE_START_PIXEL`, the end of the line
//! before: the background's fetches must come before its pixels) to its last sprite pattern slot:
//! that span is the *fetch line*. A fetch line renders, and takes `MODE4`, while the display is on
//! and it is an active line or the line before the first, which prepares line 0's sprites (TmEE,
//! SMS Power topic 16485: the vertical blanking ends a line before the active display).
//!
//! - **CPU accesses.** A data port access (a write, a read's refill, the refill a read command
//!   asks for) is queued and served by a CPU slot, `ACCESS_SETUP_PIXELS` after it came at the
//!   earliest. The port side happens at once: the address steps, a read returns the buffer as it
//!   is. One that comes while another waits is lost entirely: nothing written, no refill, the
//!   address not stepped, so the next lands where it would have (MacDonald, msvdp.txt section 15:
//!   "data is written to the wrong address or ... isn't written altogether"). It raises `lost`
//!   (the `vdplost` breakpoint). The control port and the registers don't take slots (sverx,
//!   topic 16298: "no problems when writing to address registers").
//! - **The `slots` lane**: a run for each stretch of slots of one kind (the sprite fetches, the CPU
//!   slots between them, the sprite Y reads, the background blocks, or the blank line's refresh and
//!   CPU slots), with what they fetch; a point for each access a CPU slot served and each lost.

use super::super::timing::{lines, BLANK_CPU_EVERY, PIXELS_PER_LINE, SLOT_CAPTURE_START};
use super::legacy::Mode;
use super::Vdp;
use crate::{Lane, Trace};

/// Slots in a line.
pub const SLOTS: usize = PIXELS_PER_LINE as usize / 2;

/// The pixel a fetch line starts at: its first sprite Y slot, the capture's slot 31.
pub const PHASE_START_PIXEL: u16 = (((31 + SLOT_CAPTURE_START) % SLOTS) * 2) as u16;
/// The pixel the background's first fetch (column 0's name) starts at: the capture's slot 39.
pub const FIRST_NAME_PIXEL: u16 = (((39 + SLOT_CAPTURE_START) % SLOTS) * 2) as u16;
/// The pixel after the last sprite pattern slot (the capture's slot 28).
pub const SPRITES_FETCHED_PIXEL: u16 = (((29 + SLOT_CAPTURE_START) % SLOTS) * 2) as u16;

/// What a slot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Free for the CPU: the access waiting, if any, is served.
    Cpu,
    Refresh,
    /// The name table word of the line's column N (0-31, counted on screen).
    Name(u8),
    /// The pattern row of column N: its bytes 0-1 (half 0) or 2-3 (half 1).
    Pattern(u8, u8),
    /// The Y of sprites 2N and 2N + 1.
    SpriteY(u8),
    /// The X and the pattern number of the next line's sprite N (0-7).
    SpriteX(u8),
    /// The pattern row of the next line's sprite N: bytes 0-1 or 2-3.
    SpritePattern(u8, u8),
}

impl Slot {
    pub fn text(self) -> String {
        match self {
            Slot::Cpu => "CPU".into(),
            Slot::Refresh => "refresh".into(),
            Slot::Name(c) => format!("name table, column {c}"),
            Slot::Pattern(c, h) => format!("pattern bytes {}-{}, column {c}", 2 * h, 2 * h + 1),
            Slot::SpriteY(p) => format!("Y of sprites {} and {}", 2 * p, 2 * p + 1),
            Slot::SpriteX(n) => format!("X and pattern of the line's sprite {n}"),
            Slot::SpritePattern(n, h) => format!("pattern bytes {}-{} of the line's sprite {n}", 2 * h, 2 * h + 1),
        }
    }
}

/// The capture's slot `i`.
const fn captured(i: usize) -> Slot {
    match i {
        0..=11 | 17..=28 => {
            let (j, first) = if i < 12 { (i, 0) } else { (i - 17, 4) };
            let n = first + j / 6 * 2;
            match j % 6 {
                0 => Slot::SpriteX(n as u8),
                1 => Slot::SpriteX(n as u8 + 1),
                k => Slot::SpritePattern((n + (k - 2) / 2) as u8, ((k - 2) % 2) as u8),
            }
        }
        31..=38 => Slot::SpriteY((i - 31) as u8),
        39..=166 => {
            let (block, k) = ((i - 39) / 16, (i - 39) % 16);
            let column = (block * 4 + k / 4) as u8;
            match k {
                1 => Slot::Cpu,
                5 | 9 | 13 => Slot::SpriteY((8 + block * 3 + (k - 5) / 4) as u8),
                _ if k % 4 == 0 => Slot::Name(column),
                _ => Slot::Pattern(column, (k % 4 - 2) as u8),
            }
        }
        _ => Slot::Cpu,
    }
}

const fn mode4() -> [Slot; SLOTS] {
    let mut t = [Slot::Cpu; SLOTS];
    let mut s = 0;
    while s < SLOTS {
        t[s] = captured((s + SLOTS - SLOT_CAPTURE_START) % SLOTS);
        s += 1;
    }
    t
}

/// `LEGACY`'s slot for the capture's slot `i`: the first sprite block holds the four sprites, the
/// second is the CPU's, a Y slot checks one sprite.
const fn captured_legacy(i: usize) -> Slot {
    match i {
        0..=11 => match i % 3 {
            0 => Slot::SpriteX((i / 3) as u8),
            k => Slot::SpritePattern((i / 3) as u8, (k - 1) as u8),
        },
        17..=28 => Slot::Cpu,
        _ => captured(i),
    }
}

const fn legacy() -> [Slot; SLOTS] {
    let mut t = [Slot::Cpu; SLOTS];
    let mut s = 0;
    while s < SLOTS {
        t[s] = captured_legacy((s + SLOTS - SLOT_CAPTURE_START) % SLOTS);
        s += 1;
    }
    t
}

/// The first slot of Text's column 0: column k's name is at slot `TEXT_FIRST_SLOT + 3k` (mod 171).
pub const TEXT_FIRST_SLOT: usize = SLOTS - 2;

const fn text() -> [Slot; SLOTS] {
    let mut t = blank();
    let mut k = 0;
    while k < 40 {
        let s = (TEXT_FIRST_SLOT + 3 * k) % SLOTS;
        t[s] = Slot::Name(k as u8);
        t[(s + 1) % SLOTS] = Slot::Pattern(k as u8, 0);
        t[(s + 2) % SLOTS] = Slot::Cpu;
        k += 1;
    }
    t
}

const fn blank() -> [Slot; SLOTS] {
    let mut t = [Slot::Refresh; SLOTS];
    let mut s = 0;
    while s < SLOTS {
        if s % BLANK_CPU_EVERY == 1 {
            t[s] = Slot::Cpu;
        }
        s += 1;
    }
    t
}

/// Mode 4's slots while rendering.
pub const MODE4: [Slot; SLOTS] = mode4();
/// The slots of a line that doesn't render.
pub const BLANK: [Slot; SLOTS] = blank();
/// Graphic I and II's and Multicolor's slots while rendering.
pub const LEGACY: [Slot; SLOTS] = legacy();
/// Text's (and the invalid text mode's) slots while rendering.
pub const TEXT: [Slot; SLOTS] = text();

/// The stretches of `MODE4` for the `slots` lane: the capture's first slot of each, its kind and
/// what it does.
const MODE4_RUNS: [(usize, &str, &str); 7] = [
    (0, "sprites", "the next line's sprites 0-3: X, pattern number, pattern row"),
    (12, "cpu", "CPU slots"),
    (17, "sprites", "the next line's sprites 4-7: X, pattern number, pattern row"),
    (29, "cpu", "CPU slots"),
    (31, "sprite Y", "the Y of sprites 0-15 (the next line's)"),
    (39, "background", "name table words and pattern rows of columns 0-31, sprite Y 16-63, a CPU slot every 16"),
    (167, "cpu", "CPU slots"),
];

/// The same for `LEGACY`.
const LEGACY_RUNS: [(usize, &str, &str); 5] = [
    (0, "sprites", "the next line's sprites 0-3: X, pattern number and colour, pattern row"),
    (12, "cpu", "CPU slots"),
    (31, "sprite Y", "the Y of sprites 0-7 (the next line's)"),
    (39, "background", "names, pattern and colour bytes of columns 0-31, sprite Y 8-31, a CPU slot every 16"),
    (167, "cpu", "CPU slots"),
];

/// What a data port access does when it is served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Fills the read buffer from VRAM.
    Read,
    /// Writes VRAM (codes 0-2), or CRAM (3).
    Vram(u8),
    Cram(u8),
}

/// A data port access waiting for its slot: what, where, and the pixels it still has to wait
/// before a CPU slot can take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub access: Access,
    pub addr: u16,
    pub wait: u8,
}

impl Vdp {
    /// The fetch line the slot at the current pixel works for.
    pub fn fetch_line(&self) -> u16 {
        if self.pixel >= PHASE_START_PIXEL && self.pixel < super::super::timing::LINE_START_PIXEL {
            next_line(self.line, self.opts.video)
        } else {
            self.line
        }
    }

    /// Fetch line `line` renders: the display on, an active line or the one before the first.
    pub fn renders(&self, line: u16) -> bool {
        self.regs[1] & 0x40 != 0 && (line < self.height() || line == lines(self.opts.video) as u16 - 1)
    }

    /// The table the current fetch line uses.
    pub fn table(&self) -> &'static [Slot; SLOTS] {
        if !self.renders(self.fetch_line()) {
            return &BLANK;
        }
        match self.mode() {
            Mode::Mode4 => &MODE4,
            Mode::Text { .. } | Mode::InvalidText => &TEXT,
            _ => &LEGACY,
        }
    }

    /// The slot in progress and what it does.
    pub fn slot_now(&self) -> (usize, Slot) {
        let s = self.pixel as usize / 2;
        (s, self.table()[s])
    }

    /// The pending access waits a pixel less (called as each pixel is entered).
    pub(super) fn pending_pixel(&mut self) {
        if let Some(p) = &mut self.pending {
            p.wait = p.wait.saturating_sub(1);
        }
    }

    /// Slot `s` starts (at an even pixel).
    pub(super) fn slot(&mut self, trace: &mut Trace, cycle: u64) {
        let (s, slot) = self.slot_now();
        match slot {
            Slot::Cpu => {
                if let Some(p) = self.pending.filter(|p| p.wait == 0) {
                    self.pending = None;
                    self.serve(p, s, trace, cycle);
                }
            }
            _ if self.mode() != Mode::Mode4 => match slot {
                Slot::Name(k) => self.legacy_name(k),
                Slot::Pattern(k, h) => self.legacy_pattern(k, h),
                Slot::SpriteY(i) => self.legacy_search(i),
                Slot::SpriteX(j) => self.legacy_sprite_x(j),
                Slot::SpritePattern(j, h) => self.legacy_sprite_pattern(j, h),
                _ => {}
            },
            Slot::Name(k) => self.fetch_name(k),
            Slot::Pattern(k, h) => self.fetch_pattern(k, h),
            Slot::SpriteY(pair) => self.search_sprites(pair),
            Slot::SpriteX(j) => self.fetch_sprite_x(j),
            Slot::SpritePattern(j, h) => self.fetch_sprite_pattern(j, h),
            Slot::Refresh => {}
        }
    }

    /// A CPU slot serves `p`.
    fn serve(&mut self, p: Pending, s: usize, trace: &mut Trace, cycle: u64) {
        let at = p.addr;
        match p.access {
            Access::Read => {
                self.buffer = self.vram.read8(at as usize);
                let b = self.buffer;
                trace.point(Lane::Slots, cycle, "cpu", || format!("slot {s}: buffer = {b:02X}h from VRAM {at:04X}h"));
            }
            Access::Vram(v) => {
                self.buffer = v;
                self.vram.write8(at as usize, v);
                trace.point(Lane::Slots, cycle, "cpu", || format!("slot {s}: VRAM {at:04X}h = {v:02X}h"));
            }
            Access::Cram(v) => {
                self.buffer = v;
                let a = at as usize & (self.cram.len() - 1);
                if self.gg() && a & 1 == 0 {
                    self.cram_latch = v;
                    trace.point(Lane::Slots, cycle, "cpu", || format!("slot {s}: CRAM {a:02X}h = {v:02X}h (latched)"));
                } else if self.gg() {
                    let lo = self.cram_latch;
                    self.cram.write8(a - 1, lo);
                    self.cram.write8(a, v);
                    let c = (v as u16) << 8 | lo as u16;
                    trace.point(Lane::Slots, cycle, "cpu", || format!("slot {s}: CRAM {:02X}h = {c:04X}h", a - 1));
                } else {
                    self.cram.write8(a, v);
                    trace.point(Lane::Slots, cycle, "cpu", || format!("slot {s}: CRAM {a:02X}h = {v:02X}h"));
                }
            }
        }
    }

    /// A data port access reaches the VDP: queued for a CPU slot, the address stepped; or lost if
    /// another waits (`what` says what it was, for the lanes). Returns whether it was queued.
    pub(super) fn queue(&mut self, access: Access, what: impl Fn() -> String, trace: &mut Trace, cycle: u64) -> bool {
        if let Some(p) = self.pending {
            self.lost = true;
            let s = self.pixel / 2;
            let before = p.addr;
            trace.point(Lane::Vdp, cycle, "lost", || {
                format!("{} lost: the access to {before:04X}h waits for a CPU slot", what())
            });
            trace.point(Lane::Slots, cycle, "lost", || format!("slot {s}: {} lost", what()));
            return false;
        }
        self.pending = Some(Pending { access, addr: self.addr, wait: super::super::timing::ACCESS_SETUP_PIXELS });
        self.step();
        true
    }

    /// The `slots` lane: a run for each stretch of slots of a kind.
    pub(super) fn trace_slots(&self, trace: &mut Trace, cycle: u64) {
        let (s, _) = self.slot_now();
        let line = self.fetch_line();
        // keyed by the fetch line: a run doesn't split where the line's ticks start
        let key = line as u64 * 8;
        if !self.renders(line) {
            trace.span(Lane::Slots, cycle, "refresh", key + 7, || {
                format!("line {line}: refresh and CPU slots alternating (not rendering)")
            });
            return;
        }
        let runs: &[(usize, &str, &str)] = match self.mode() {
            Mode::Mode4 => &MODE4_RUNS,
            Mode::Text { .. } | Mode::InvalidText => {
                // the forty columns from slot 169 to 117, then refresh and CPU alternating
                let i = (s + SLOTS - TEXT_FIRST_SLOT) % SLOTS;
                let (k, kind, what, first, last) = if i < 120 {
                    (0, "background", "text: names and pattern rows of columns 0-39, a CPU slot after each", 0, 119)
                } else {
                    (1, "refresh", "refresh and CPU slots alternating", 120, SLOTS - 1)
                };
                let at = |i: usize| (i + TEXT_FIRST_SLOT) % SLOTS;
                trace.span(Lane::Slots, cycle, kind, key + k, || {
                    format!("line {line}, slots {}-{}: {what}", at(first), at(last))
                });
                return;
            }
            _ => &LEGACY_RUNS,
        };
        let i = (s + SLOTS - SLOT_CAPTURE_START) % SLOTS;
        let k = runs.iter().rposition(|r| r.0 <= i).unwrap_or(0);
        let (first, kind, what) = runs[k];
        let last = runs.get(k + 1).map_or(SLOTS, |r| r.0) - 1;
        let at = |i: usize| (i + SLOT_CAPTURE_START) % SLOTS;
        trace.span(Lane::Slots, cycle, kind, key + k as u64, || {
            format!("line {line}, slots {}-{}: {what}", at(first), at(last))
        });
    }
}

/// The line after `line`.
pub fn next_line(line: u16, video: super::super::options::Video) -> u16 {
    if line + 1 == lines(video) as u16 {
        0
    } else {
        line + 1
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::options::{Model, Options};
    use super::super::super::timing::{ACCESS_SETUP_PIXELS, LINE_START_PIXEL};
    use super::super::CODE_VRAM_WRITE;
    use super::*;

    fn count(t: &[Slot; SLOTS], f: impl Fn(Slot) -> bool) -> usize {
        t.iter().filter(|&&s| f(s)).count()
    }

    #[test]
    fn mode_4s_table_as_the_capture_gives_it() {
        assert_eq!(SLOTS, 171);
        assert_eq!(count(&MODE4, |s| s == Slot::Cpu), 19, "19 CPU slots a rendered line");
        assert_eq!(count(&MODE4, |s| s == Slot::Refresh), 0, "no refresh while rendering");
        assert_eq!(count(&MODE4, |s| matches!(s, Slot::Name(_))), 32);
        assert_eq!(count(&MODE4, |s| matches!(s, Slot::Pattern(..))), 64);
        assert_eq!(count(&MODE4, |s| matches!(s, Slot::SpriteY(_))), 32, "64 sprites, two a slot");
        assert_eq!(count(&MODE4, |s| matches!(s, Slot::SpriteX(_))), 8);
        assert_eq!(count(&MODE4, |s| matches!(s, Slot::SpritePattern(..))), 16);
        // each column's name, then its pattern row, in order; each Y pair once, in order
        let names: Vec<u8> = (0..SLOTS)
            .map(|s| MODE4[(s + FIRST_NAME_PIXEL as usize / 2) % SLOTS])
            .filter_map(|s| if let Slot::Name(c) = s { Some(c) } else { None })
            .collect();
        assert_eq!(names, (0..32).collect::<Vec<u8>>());
        let ys: Vec<u8> = (0..SLOTS)
            .map(|s| MODE4[(s + PHASE_START_PIXEL as usize / 2) % SLOTS])
            .filter_map(|s| if let Slot::SpriteY(p) = s { Some(p) } else { None })
            .collect();
        assert_eq!(ys, (0..32).collect::<Vec<u8>>());
        // where things are: HSYNC's fall (pixel 279) between the capture's slots 13 and 14
        assert_eq!(MODE4[SLOT_CAPTURE_START], Slot::SpriteX(0));
        assert_eq!((PHASE_START_PIXEL, FIRST_NAME_PIXEL, SPRITES_FETCHED_PIXEL), (312, 328, 308));
        assert_eq!(MODE4[139], Slot::Cpu);
        // column k's pattern row is complete 6 pixels before its first pixel (8k)
        for k in 0..32u16 {
            let s = (0..SLOTS).find(|&s| MODE4[s] == Slot::Pattern(k as u8, 1)).unwrap() as u16;
            assert_eq!((2 * s + 2 + 6) % PIXELS_PER_LINE as u16, 8 * k, "column {k}");
        }
    }

    #[test]
    fn the_largest_gap_between_cpu_slots_is_16() {
        let cpu: Vec<usize> = (0..SLOTS).filter(|&s| MODE4[s] == Slot::Cpu).collect();
        let gaps: Vec<usize> =
            cpu.iter().zip(cpu.iter().cycle().skip(1)).map(|(a, b)| (b + SLOTS - a) % SLOTS).collect();
        assert_eq!(gaps.iter().max(), Some(&16));
        assert_eq!(gaps.iter().filter(|&&g| g == 16).count(), 7, "between the background blocks'");
    }

    #[test]
    fn a_line_that_doesnt_render_gives_the_cpu_85_slots() {
        assert_eq!(count(&BLANK, |s| s == Slot::Cpu), 85, "228 / 85 = 2.68 T-states a byte");
        assert_eq!(count(&BLANK, |s| s == Slot::Refresh), 86);
    }

    fn vdp() -> Vdp {
        let mut v = Vdp::new(Options { model: Model::Sms2, ..Options::default() });
        v.regs[0] = 0x04;
        v.regs[1] = 0x40;
        v
    }

    /// Ticks `v` through the tick line `line` starts in.
    fn to_line(v: &mut Vdp, t: &mut Trace, c: &mut u64, line: u16) {
        while v.line != line {
            v.tick(t, *c);
            *c += 1;
        }
        assert!(v.pixel > LINE_START_PIXEL);
    }

    fn command(v: &mut Vdp, t: &mut Trace, addr: u16, code: u8) {
        v.write_ctrl(addr as u8, t, 0);
        v.write_ctrl((addr >> 8) as u8 & 0x3F | code << 6, t, 0);
    }

    /// Two writes `d` ticks apart, the first `phase` ticks into line 10; whether the second landed.
    fn pair(d: u64, phase: u64, display: bool) -> bool {
        let mut v = vdp();
        if !display {
            v.regs[1] = 0;
        }
        let (mut t, mut c) = (Trace::default(), 0);
        to_line(&mut v, &mut t, &mut c, 10);
        for _ in 0..phase {
            v.tick(&mut t, c);
            c += 1;
        }
        command(&mut v, &mut t, 0x1000, CODE_VRAM_WRITE);
        // in a tick the VDP goes first, then the Z80's access
        v.write_data(0x11, &mut t, c);
        for _ in 0..d {
            c += 1;
            v.tick(&mut t, c);
        }
        v.write_data(0x22, &mut t, c);
        for _ in 0..100 {
            c += 1;
            v.tick(&mut t, c);
        }
        assert_eq!(v.vram.read8(0x1000), 0x11, "the first always lands");
        v.vram.read8(0x1001) == 0x22
    }

    #[test]
    fn writes_26_t_states_apart_always_land_in_the_active_display_and_25_may_not() {
        // of the 228 places in a line, where the second write is lost, for each spacing
        let lost: Vec<usize> = (20..=28).map(|d| (0..228).filter(|&p| !pair(d, p, true)).count()).collect();
        assert_eq!(lost, [45, 35, 26, 18, 10, 3, 0, 0, 0]);
        assert!((0..228).all(|p| pair(32, p, true)));
        assert_eq!((0..228).filter(|&p| !pair(11, p, true)).count(), 141, "11 apart, the Z80's closest");
        // outside the rendering, writes as close as the Z80 makes them land
        assert!((0..228).all(|p| pair(11, p, false)));
        assert!(ACCESS_SETUP_PIXELS > 0);
    }

    #[test]
    fn a_lost_write_neither_lands_nor_steps_the_address() {
        let mut v = vdp();
        let (mut t, mut c) = (Trace::on(), 0);
        to_line(&mut v, &mut t, &mut c, 10);
        command(&mut v, &mut t, 0x2000, CODE_VRAM_WRITE);
        v.write_data(0xAA, &mut t, c);
        assert!(!v.lost);
        v.write_data(0xBB, &mut t, c);
        assert!(v.lost, "the second came while the first waited");
        assert_eq!(v.addr, 0x2001, "stepped once");
        for _ in 0..40 {
            c += 1;
            v.tick(&mut t, c);
        }
        assert!(!v.lost, "cleared as the next tick starts");
        assert!(v.pending.is_none());
        v.write_data(0xCC, &mut t, c);
        for _ in 0..40 {
            c += 1;
            v.tick(&mut t, c);
        }
        assert_eq!(v.vram.bytes()[0x2000..0x2003], [0xAA, 0xCC, 0x00], "the next lands where the lost one would have");
        let lost: Vec<&str> = t.points.iter().filter(|p| p.kind == "lost").map(|p| p.text.as_str()).collect();
        assert_eq!(
            lost,
            ["VRAM 2001h = BBh lost: the access to 2000h waits for a CPU slot", "slot 165: VRAM 2001h = BBh lost"]
        );
        let served: Vec<&str> =
            t.points.iter().filter(|p| p.lane == Lane::Slots && p.kind == "cpu").map(|p| p.text.as_str()).collect();
        assert_eq!(served.len(), 2);
        assert!(served[0].ends_with("VRAM 2000h = AAh"), "{served:?}");
    }

    #[test]
    fn a_read_too_soon_after_a_read_command_gets_the_stale_buffer() {
        let mut v = vdp();
        let (mut t, mut c) = (Trace::default(), 0);
        v.vram.write_slice(0x0100, &[0x5A, 0x6B]);
        v.buffer = 0x99;
        to_line(&mut v, &mut t, &mut c, 20);
        command(&mut v, &mut t, 0x0100, super::super::CODE_VRAM_READ);
        assert_eq!(v.read_data(&mut t, c), 0x99, "the refill is still waiting");
        assert!(v.lost);
        assert_eq!(v.addr, 0x0101);
        for _ in 0..40 {
            c += 1;
            v.tick(&mut t, c);
        }
        // given time, the read command's refill came, and reads go on from there
        assert_eq!(v.read_data(&mut t, c), 0x5A);
        for _ in 0..40 {
            c += 1;
            v.tick(&mut t, c);
        }
        assert_eq!(v.read_data(&mut t, c), 0x6B);
    }

    #[test]
    fn the_slots_lane() {
        let mut v = vdp();
        let (mut t, mut c) = (Trace::on(), 0);
        to_line(&mut v, &mut t, &mut c, 5);
        let from = t.runs.len();
        for _ in 0..228 {
            v.tick(&mut t, c);
            c += 1;
        }
        let runs: Vec<(&str, &str)> =
            t.runs[from..].iter().filter(|r| r.lane == Lane::Slots).map(|r| (r.kind, r.text.as_str())).collect();
        let kinds: Vec<&str> = runs.iter().map(|r| r.0).collect();
        assert_eq!(kinds, ["cpu", "sprites", "cpu", "sprites", "cpu", "sprite Y", "background"], "{runs:#?}");
        assert_eq!(runs[0], ("cpu", "line 5, slots 121-124: CPU slots"));
        assert_eq!(runs[5], ("sprite Y", "line 6, slots 156-163: the Y of sprites 0-15 (the next line's)"));
        assert_eq!(
            runs[6].1,
            "line 6, slots 164-120: name table words and pattern rows of columns 0-31, sprite Y 16-63, a CPU slot every 16"
        );
        // the display off: one run a line
        v.regs[1] = 0;
        let from = t.runs.len();
        for _ in 0..228 {
            v.tick(&mut t, c);
            c += 1;
        }
        let runs: Vec<&str> = t.runs[from..].iter().filter(|r| r.lane == Lane::Slots).map(|r| r.kind).collect();
        assert_eq!(runs, ["refresh", "refresh"], "split where the next fetch line starts");
    }

    #[test]
    fn the_line_before_the_first_renders_for_its_sprites() {
        let v = vdp();
        let last = lines(v.opts.video) as u16 - 1;
        assert!(v.renders(last) && v.renders(0) && v.renders(191));
        assert!(!v.renders(192) && !v.renders(last - 1));
        let mut off = vdp();
        off.regs[1] = 0;
        assert!(!off.renders(0));
    }
}
