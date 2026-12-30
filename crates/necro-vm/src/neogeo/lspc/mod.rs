//! The video chip, LSPC, with the palette RAM and the line buffers of its partners.
//!
//! It has 68 KB of VRAM of its own, in words: the slow part $0000-$7FFF and the fast one $8000-$87FF. The
//! 68000 reaches it through an address and a data register, and the chip serves each access in the slot it
//! keeps for it (`slots.rs`): a round of slots takes 8 ticks, 96 rounds a line.
//!
//! A line of sprites takes three lines (NeoGeo Development Wiki, Rendering logic): during line N-2 the chip
//! goes through the sprites and lists the first 96 that cross line N; during line N-1 it draws the listed ones
//! into a line buffer, one a round (`sprites.rs`); during line N it shows the buffer, the fix layer over it
//! (`render.rs`).
//!
//! The timer and the vertical blank raise interrupts here, and REG_IRQACK ends them.

pub mod render;
pub mod slots;
pub mod sprites;

use super::timing::*;
use crate::mem::{be16, set_be16};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

/// VRAM's words: the slow part's 32K and the fast part's 2K.
pub const VRAM_WORDS: usize = 0x8800;
/// A palette bank's bytes.
pub const PALETTE_BANK: usize = 0x2000;
/// The frame buffer: every pixel of every line, four bytes each (a colour, then what drew it).
pub const FRAME_BYTES: usize = (PIXELS * LINES * 4) as usize;

/// REG_LSPCMODE's bits.
const TIMER_ENABLE: u16 = 1 << 4;
const RELOAD_ON_WRITE: u16 = 1 << 5;
const RELOAD_ON_BLANK: u16 = 1 << 6;
const RELOAD_ON_ZERO: u16 = 1 << 7;
const ANIMATION_OFF: u16 = 1 << 3;

/// The interrupts' bits, as REG_IRQACK takes them: the reset's is level 3, the timer's 2, the blank's 1.
pub const IRQ_RESET: u8 = 1;
pub const IRQ_TIMER: u8 = 2;
pub const IRQ_VBLANK: u8 = 4;

/// The ROMs the chip draws from and the latch's switches it follows.
pub struct Gfx<'a> {
    pub c: &'a [u8],
    pub s: &'a [u8],
    pub lo: &'a [u8],
    pub shadow: bool,
    pub palette1: bool,
}

/// What the last tick did that breakpoints look at.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Events {
    /// A VRAM word the 68000 wrote: its address, on the write to REG_VRAMRW.
    pub vram: Option<u16>,
    /// A VRAM access sooner than SNK allows, and why.
    pub too_soon: Option<String>,
    /// A register written: its offset, $0-$E.
    pub reg: Option<u8>,
    /// The timer reached zero.
    pub timer: bool,
    /// Sprites dropped from a line's list: the raster line and how many.
    pub overflow: Option<(u16, u16)>,
}

/// A write waiting for its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Write {
    pub addr: u16,
    pub value: u16,
    pub at: u64,
}

pub struct Lspc {
    /// VRAM, each word high byte first.
    pub vram: PagedMem,
    /// Both palette banks.
    pub palette: PagedMem,
    pub frame_buffer: PagedMem,
    /// REG_VRAMADDR as the next access finds it, and REG_VRAMMOD.
    pub addr: u16,
    pub modulo: u16,
    pub mode: u16,
    /// What REG_TIMERHIGH and REG_TIMERLOW hold, and the counter.
    pub reload: u32,
    pub timer: u32,
    /// REG_TIMERSTOP; it only matters on a PAL console.
    pub timer_stop: u16,
    /// Interrupts raised and not acknowledged (`IRQ_*`).
    pub irq: u8,
    /// The auto-animation's 3-bit counter, and the frames left before it steps.
    pub animation: u8,
    pub animation_timer: u8,
    /// The line from the vertical sync's first, and the tick on it.
    pub line: u16,
    pub tick: u16,
    pub frame: u64,
    /// The write the chip hasn't served yet.
    pub write: Option<Write>,
    /// The words last read for the 68000, slow and fast VRAM's.
    pub buffer: [u16; 2],
    /// When the address changed, for the slot that reads it.
    addr_at: u64,
    /// The first clocks on which SNK's rules allow a read, a data write and a new address.
    read_ok: u64,
    write_ok: u64,
    addr_ok: u64,
    pub sprites: sprites::Sprites,
    fix: render::Fix,
    pub events: Events,
}

impl Default for Lspc {
    fn default() -> Lspc {
        Lspc {
            vram: PagedMem::new(VRAM_WORDS * 2),
            palette: PagedMem::new(PALETTE_BANK * 2),
            frame_buffer: PagedMem::new(FRAME_BYTES),
            addr: 0,
            modulo: 0,
            mode: 0,
            reload: 0,
            // it has nothing to count until the program loads it
            timer: u32::MAX,
            timer_stop: 0,
            irq: IRQ_RESET,
            animation: 0,
            animation_timer: 0,
            line: 0,
            tick: 0,
            frame: 0,
            write: None,
            buffer: [0; 2],
            addr_at: 0,
            read_ok: 0,
            write_ok: 0,
            addr_ok: 0,
            sprites: sprites::Sprites::default(),
            fix: render::Fix::default(),
            events: Events::default(),
        }
    }
}

impl Lspc {
    /// The raster counter: $0F8-$1FF.
    pub fn raster(&self) -> u16 {
        FIRST_RASTER + self.line
    }

    /// The pixel the beam is on, 0 the horizontal sync's first.
    pub fn pixel(&self) -> u16 {
        self.tick / TICKS_PER_PIXEL as u16
    }

    /// The beam is on the picture.
    pub fn in_picture(&self) -> bool {
        (FIRST_VISIBLE..FIRST_BLANK).contains(&self.raster())
            && (FIRST_PIXEL..FIRST_PIXEL + WIDTH).contains(&(self.pixel() as u32))
    }

    /// The word at a VRAM address, as the chip reads it.
    pub fn word(&self, addr: u16) -> u16 {
        be16(&self.vram, vram_index(addr) * 2)
    }

    fn set_word(&mut self, addr: u16, v: u16) {
        set_be16(&mut self.vram, vram_index(addr) * 2, v);
    }

    /// The level on the 68000's IPL lines.
    pub fn ipl(&self) -> u8 {
        match self.irq {
            q if q & IRQ_RESET != 0 => 3,
            q if q & IRQ_TIMER != 0 => 2,
            q if q & IRQ_VBLANK != 0 => 1,
            _ => 0,
        }
    }

    /// REG_LSPCMODE as a program reads it. No document gives bits 6-4: 0, as in MAME 0.276.
    pub fn status(&self) -> u16 {
        self.raster() << 7 | self.animation as u16
    }

    fn raise(&mut self, bit: u8, what: &str, trace: &mut Trace, cycle: u64) {
        if self.irq & bit == 0 {
            self.irq |= bit;
            trace.point(Lane::Irq, cycle, "irq", || format!("level {} raised: {what}", level(bit)));
        }
    }

    /// One 68000 clock.
    pub fn tick(&mut self, gfx: &Gfx, trace: &mut Trace, cycle: u64) {
        let t = self.tick as u32;
        if t == 0 {
            self.start_line(trace, cycle);
        }
        if t.is_multiple_of(TICKS_PER_PIXEL) {
            self.count_down(trace, cycle);
            self.draw_pixel(gfx, t / TICKS_PER_PIXEL);
        }
        let round = t % TICKS_PER_ROUND;
        if round == 0 {
            self.round(gfx, t / TICKS_PER_ROUND, trace, cycle);
        }
        if round == SLOW_CPU_SLOT || round == FAST_CPU_SLOT {
            self.serve(round == FAST_CPU_SLOT, cycle);
        }
        self.trace_beam(trace, cycle);
        self.tick += 1;
        if self.tick as u32 == TICKS_PER_LINE {
            self.tick = 0;
            self.line += 1;
            if self.line as u32 == LINES {
                self.line = 0;
                self.frame += 1;
            }
        }
    }

    /// The first tick of a line: the vertical blank's interrupt, the timer's reload and the animation on the
    /// first line after the picture. SNK says "when the vertical blank starts"; no document gives the
    /// counter's value: $1F0, as in MAME 0.276. ESTIMATE: the moment is the line's first pixel.
    fn start_line(&mut self, trace: &mut Trace, cycle: u64) {
        self.sprites.start_line(self.line);
        if self.raster() != FIRST_BLANK {
            return;
        }
        self.raise(IRQ_VBLANK, "vertical blank", trace, cycle);
        if self.mode & RELOAD_ON_BLANK != 0 {
            self.load_timer("the vertical blank", trace, cycle);
        }
        if self.animation_timer == 0 {
            self.animation_timer = (self.mode >> 8) as u8;
            self.animation = (self.animation + 1) & 7;
        } else {
            self.animation_timer -= 1;
        }
    }

    fn load_timer(&mut self, why: &str, trace: &mut Trace, cycle: u64) {
        self.timer = self.reload;
        let n = self.reload;
        trace.point(Lane::Irq, cycle, "timer", || format!("timer loaded with {n} by {why}"));
    }

    /// The timer counts a pixel: from a load with n it reaches its end on the (n + 1)th.
    fn count_down(&mut self, trace: &mut Trace, cycle: u64) {
        if self.timer != 0 {
            self.timer -= 1;
            return;
        }
        self.timer = u32::MAX;
        self.events.timer = true;
        if self.mode & RELOAD_ON_ZERO != 0 {
            self.load_timer("reaching zero", trace, cycle);
        }
        if self.mode & TIMER_ENABLE != 0 {
            self.raise(IRQ_TIMER, "timer", trace, cycle);
        }
    }

    /// The register at offset `a` ($3C0000 + a) as the 68000 reads it: the upper four repeat the lower.
    pub fn read(&mut self, a: u32, trace: &mut Trace, cycle: u64) -> u16 {
        match a & 6 {
            0 | 2 => {
                let v = self.buffer[(self.addr >> 15) as usize];
                let addr = self.addr;
                if cycle < self.read_ok {
                    self.too_soon("a read", VRAM_GAP, self.read_ok, trace, cycle);
                }
                trace.point(Lane::Video, cycle, "vram", || {
                    format!("read VRAM ${addr:04X} = ${v:04X} ({})", render::vram_name(addr))
                });
                v
            }
            4 => self.modulo,
            _ => {
                let v = self.status();
                trace.point(Lane::Video, cycle, "reg", || {
                    format!("read REG_LSPCMODE = ${v:04X}: raster ${:03X}, animation {}", v >> 7, v & 7)
                });
                v
            }
        }
    }

    /// The register at offset `a`, with no side effect.
    pub fn peek(&self, a: u32) -> u16 {
        match a & 6 {
            0 | 2 => self.buffer[(self.addr >> 15) as usize],
            4 => self.modulo,
            _ => self.status(),
        }
    }

    fn too_soon(&mut self, what: &str, gap: u64, ok: u64, trace: &mut Trace, cycle: u64) {
        let text = format!(
            "VRAM: {what} {} clocks after the access before it, sooner than SNK's {gap}",
            gap.saturating_sub(ok - cycle)
        );
        trace.point(Lane::Video, cycle, "toosoon", || text.clone());
        self.events.too_soon = Some(text);
    }

    /// A word written to the register at offset `a`.
    pub fn write(&mut self, a: u32, v: u16, trace: &mut Trace, cycle: u64) {
        let a = a & 0xE;
        self.events.reg = Some(a as u8);
        match a {
            0x0 => {
                if cycle < self.addr_ok {
                    self.too_soon("a new address", VRAM_GAP, self.addr_ok, trace, cycle);
                }
                self.addr = v;
                self.addr_at = cycle;
                self.read_ok = cycle + VRAM_GAP;
                trace.point(Lane::Video, cycle, "reg", || {
                    format!("REG_VRAMADDR = ${v:04X} ({})", render::vram_name(v))
                });
            }
            0x2 => {
                if cycle < self.write_ok {
                    self.too_soon("a write", VRAM_WRITE_GAP, self.write_ok, trace, cycle);
                }
                let addr = self.addr;
                trace.point(Lane::Video, cycle, "vram", || {
                    format!("VRAM ${addr:04X} = ${v:04X} ({})", render::vram_value(addr, v))
                });
                // ESTIMATE: a write the chip hasn't served is lost under the next
                self.write = Some(Write { addr, value: v, at: cycle });
                self.events.vram = Some(addr);
                // the modulo never carries into the bit that chooses the part
                self.addr = addr & 0x8000 | addr.wrapping_add(self.modulo) & 0x7FFF;
                self.addr_at = cycle;
                self.write_ok = cycle + VRAM_WRITE_GAP;
                self.addr_ok = cycle + VRAM_GAP;
                self.read_ok = cycle + VRAM_GAP;
            }
            0x4 => {
                self.modulo = v;
                trace.point(Lane::Video, cycle, "reg", || format!("REG_VRAMMOD = {}", v as i16));
            }
            0x6 => {
                self.mode = v;
                trace.point(Lane::Video, cycle, "reg", || format!("REG_LSPCMODE = ${v:04X}: {}", mode_text(v)));
            }
            0x8 => {
                self.reload = self.reload & 0xFFFF | (v as u32) << 16;
                trace.point(Lane::Video, cycle, "reg", || format!("REG_TIMERHIGH = ${v:04X}"));
            }
            0xA => {
                self.reload = self.reload & 0xFFFF_0000 | v as u32;
                trace.point(Lane::Video, cycle, "reg", || format!("REG_TIMERLOW = ${v:04X}"));
                if self.mode & RELOAD_ON_WRITE != 0 {
                    self.load_timer("the write to REG_TIMERLOW", trace, cycle);
                }
            }
            0xC => {
                let ended = self.irq & v as u8;
                self.irq &= !(v as u8);
                trace.point(Lane::Irq, cycle, "ack", || {
                    let levels: Vec<String> = [IRQ_RESET, IRQ_TIMER, IRQ_VBLANK]
                        .into_iter()
                        .filter(|b| ended & b != 0)
                        .map(|b| level(b).to_string())
                        .collect();
                    if levels.is_empty() {
                        format!("REG_IRQACK = {}: nothing pending there", v & 7)
                    } else {
                        format!("REG_IRQACK = {}: level {} ended", v & 7, levels.join(" and "))
                    }
                });
            }
            _ => {
                self.timer_stop = v;
                trace.point(Lane::Video, cycle, "reg", || format!("REG_TIMERSTOP = {} (PAL consoles only)", v & 1));
            }
        }
    }

    /// The `line` lane: what the beam is drawing.
    fn trace_beam(&self, trace: &mut Trace, cycle: u64) {
        if !trace.enabled {
            return;
        }
        let raster = self.raster();
        let p = self.pixel() as u32;
        let (kind, part) = match raster {
            FIRST_RASTER..=0x0FF => ("sync", 0),
            FIRST_VISIBLE..FIRST_BLANK if p < FIRST_PIXEL => ("hblank", 1),
            FIRST_VISIBLE..FIRST_BLANK if p >= FIRST_PIXEL + WIDTH => ("hblank", 3),
            FIRST_VISIBLE..FIRST_BLANK => ("picture", 2),
            _ => ("border", 0),
        };
        let key = cycle - self.tick as u64 + part;
        trace.span(Lane::Line, cycle, kind, key, || match kind {
            "sync" => format!("raster ${raster:03X}: vertical sync"),
            "border" if raster < FIRST_VISIBLE => format!("raster ${raster:03X}: top border, blank"),
            "border" => format!("raster ${raster:03X}: bottom border, blank"),
            "picture" => format!("raster ${raster:03X}: picture line {}", raster - FIRST_VISIBLE),
            _ => format!("raster ${raster:03X}: horizontal blank"),
        });
    }
}

/// The interrupt level of an `IRQ_*` bit.
fn level(bit: u8) -> u8 {
    match bit {
        IRQ_RESET => 3,
        IRQ_TIMER => 2,
        _ => 1,
    }
}

/// Where a VRAM address is in memory. The fast part's 2K words repeat up to $FFFF.
pub fn vram_index(addr: u16) -> usize {
    if addr & 0x8000 != 0 {
        0x8000 | addr as usize & 0x7FF
    } else {
        addr as usize
    }
}

/// REG_LSPCMODE's written bits in words.
pub fn mode_text(v: u16) -> String {
    let mut s = vec![format!("animation every {} frames", (v >> 8) + 1)];
    if v & ANIMATION_OFF != 0 {
        s.push("animation off".into());
    }
    s.push(if v & TIMER_ENABLE != 0 { "timer interrupt on".into() } else { "timer interrupt off".into() });
    let when: Vec<&str> =
        [(RELOAD_ON_WRITE, "on a write"), (RELOAD_ON_BLANK, "at the blank"), (RELOAD_ON_ZERO, "at zero")]
            .into_iter()
            .filter(|(b, _)| v & b != 0)
            .map(|(_, t)| t)
            .collect();
    if !when.is_empty() {
        s.push(format!("timer reloaded {}", when.join(", ")));
    }
    s.join(", ")
}

impl Component for Lspc {
    /// VRAM, the palettes and the frame buffer are kept as pages.
    fn save(&self, w: &mut Writer) {
        for v in [self.addr, self.modulo, self.mode, self.timer_stop, self.line, self.tick] {
            w.u16(v);
        }
        w.u32(self.reload);
        w.u32(self.timer);
        w.u8(self.irq);
        w.u8(self.animation);
        w.u8(self.animation_timer);
        w.u64(self.frame);
        w.bool(self.write.is_some());
        let p = self.write.unwrap_or(Write { addr: 0, value: 0, at: 0 });
        w.u16(p.addr);
        w.u16(p.value);
        w.u64(p.at);
        w.u16(self.buffer[0]);
        w.u16(self.buffer[1]);
        for v in [self.addr_at, self.read_ok, self.write_ok, self.addr_ok] {
            w.u64(v);
        }
        self.sprites.save(w);
        self.fix.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [
            &mut self.addr,
            &mut self.modulo,
            &mut self.mode,
            &mut self.timer_stop,
            &mut self.line,
            &mut self.tick,
        ] {
            *v = r.u16();
        }
        self.reload = r.u32();
        self.timer = r.u32();
        self.irq = r.u8();
        self.animation = r.u8();
        self.animation_timer = r.u8();
        self.frame = r.u64();
        let waiting = r.bool();
        let p = Write { addr: r.u16(), value: r.u16(), at: r.u64() };
        self.write = waiting.then_some(p);
        self.buffer = [r.u16(), r.u16()];
        for v in [&mut self.addr_at, &mut self.read_ok, &mut self.write_ok, &mut self.addr_ok] {
            *v = r.u64();
        }
        self.sprites.restore(r);
        self.fix.restore(r);
        self.events = Events::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Gfx = Gfx { c: &[], s: &[], lo: &[0; 0x1_0000], shadow: false, palette1: false };

    /// Runs `n` ticks from `cycle`.
    fn run(v: &mut Lspc, cycle: &mut u64, n: u64) {
        for _ in 0..n {
            v.tick(&NONE, &mut Trace::default(), *cycle);
            *cycle += 1;
        }
    }

    /// An address, then a write, then another `gap` ticks later: whether both words arrived, and whether the
    /// second access was flagged.
    fn two_writes(start: u64, addr: u16, gap: u64) -> (bool, bool) {
        let (mut v, mut c, mut t) = (Lspc::default(), 0, Trace::default());
        run(&mut v, &mut c, start);
        v.write(0, addr, &mut t, c);
        v.write(4, 1, &mut t, c);
        v.write(2, 0x1234, &mut t, c);
        run(&mut v, &mut c, gap);
        v.write(2, 0x5678, &mut t, c);
        let flagged = v.events.too_soon.is_some();
        run(&mut v, &mut c, 16);
        ((v.word(addr), v.word(addr + 1)) == (0x1234, 0x5678), flagged)
    }

    #[test]
    fn writes_12_clocks_apart_arrive_wherever_they_fall() {
        for start in 0..16 {
            for addr in [0x1000, 0x8400] {
                assert_eq!(two_writes(start, addr, VRAM_WRITE_GAP), (true, false), "{start} ${addr:04X}");
                assert!(two_writes(start, addr, VRAM_WRITE_GAP - 2).1, "flagged at 10");
            }
        }
        assert!((0..8).any(|s| !two_writes(s, 0x1000, 8).0), "8 apart, one gets lost somewhere");
    }

    #[test]
    fn a_read_needs_16_clocks_after_its_address() {
        for start in 0..16 {
            for addr in [0x1000, 0x8400] {
                for (gap, flagged) in [(16, false), (14, true)] {
                    let (mut v, mut c, mut t) = (Lspc::default(), 0, Trace::default());
                    v.set_word(addr, 0xBEEF);
                    run(&mut v, &mut c, start);
                    v.write(0, addr, &mut t, c);
                    run(&mut v, &mut c, gap);
                    let word = v.read(2, &mut t, c);
                    assert_eq!(v.events.too_soon.is_some(), flagged);
                    if !flagged {
                        assert_eq!(word, 0xBEEF, "{start} ${addr:04X}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_lines_list_is_made_two_lines_before_it() {
        let (mut v, mut c) = (Lspc::default(), 0);
        // sprite 5 on picture line 10 alone would need a shorter tile: 16 lines from 10
        v.set_word(sprites::SCB3 | 5, 496 - 10 << 7 | 1);
        let line = |n: u64| (n + (FIRST_VISIBLE - FIRST_RASTER) as u64) * TICKS_PER_LINE as u64;
        run(&mut v, &mut c, line(8));
        assert_eq!(v.word(sprites::LISTS), 0, "line 9's and 8's: nothing");
        run(&mut v, &mut c, TICKS_PER_LINE as u64);
        assert_eq!(v.word(sprites::LISTS), 5, "during line 8, line 10's");
        assert_eq!(v.word(sprites::LISTS | 1), 0, "the rest is filled up");
    }

    #[test]
    fn the_timer_counts_its_value_and_one_more() {
        let (mut v, mut c, mut t) = (Lspc::default(), 0, Trace::default());
        run(&mut v, &mut c, 100);
        v.write(0xC, 7, &mut t, c);
        v.write(6, TIMER_ENABLE | RELOAD_ON_WRITE | RELOAD_ON_ZERO, &mut t, c);
        v.write(0xA, 9, &mut t, c);
        let mut at = vec![];
        for _ in 0..70 {
            v.events = Events::default();
            run(&mut v, &mut c, 1);
            if v.events.timer {
                at.push(c - 101);
            }
        }
        assert_eq!(at, [18, 38, 58], "ten pixels each, the first counted from the write's");
        assert_eq!(v.irq, IRQ_TIMER);
    }
}
