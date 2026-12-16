//! The NES's lanes, in display order: the 6502's four (`mos6502::debug`), then the PPU's, the
//! DMAs', the APU's, the audio, the mapper and the pads.
//!
//! - `PPU`: a point per CPU access to $2000-$3FFF, decoded ("PPUCTRL = 90: NMI on, ..."), and
//!   points for the vertical blank flag rising, sprite 0 hit and sprite overflow.
//! - `dots`: what the PPU fetches over the line, **one run per segment** of it: dot 0 (idle), 1-64
//!   (background tiles, secondary OAM cleared), 65-256 (background tiles, sprite evaluation),
//!   257-320 (the sprites' patterns), 321-336 (the next line's first two tiles), 337-340 (two unused
//!   nametable fetches); a line without fetches (rendering off, the post-render line, the vertical
//!   blank) is one `idle` run. A run per 8-dot tile would be 34 per line, about 9,000 a frame on top
//!   of the bus lane's 29,781; segments are 6 a line, about 1,500 a frame, and the dot-exact
//!   fetch (which access, at which address) is in the state's `ppu.fetch` at any cycle. A run
//!   belongs to the segment of its cycle's first dot.
//! - `line`: a run per line (`visible`, `post-render`, `vblank`, `pre-render`), from the cycle its
//!   first dot is in.
//! - `OAM DMA`: a run from the $4014 write to the DMA's last put.
//! - `DMC`: points for a sample's start, each byte the DMA fetches, and the DMC's IRQ.
//! - `APU`: points for register writes, decoded, $4015 reads, the frame counter's steps (quarter
//!   and half frames, the reset after a $4017 write) and its IRQ.
//! - `Audio`: drawn from the audio log, not the trace.
//! - `mapper`: a point per bank or mirroring change, with the mapper's registers after it.
//! - `pad`: points for the strobe ($4016 writes) and each read of $4016/$4017.
//!
//! The breakpoints need some of the same events, so every tick computes `Happened` (a few
//! compares); the lanes' texts are only built when the trace records (`trace`).

use super::apu::LENGTHS;
use super::bus::DmaWork;
use super::ppu::Ppu;
use super::timing::{
    DMC_RATES, FRAME_STEPS_4, FRAME_STEPS_5, NOISE_PERIODS, POST_RENDER_LINE, PRE_RENDER_LINE, VBLANK_LINE,
    VISIBLE_LINES,
};
use super::{Bus, Nes};
use crate::mos6502::{BusKind, BusOp, Mos6502};
use crate::{Lane, Trace};

/// The NES's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::Mos6502,
        Lane::Bus,
        Lane::Stall,
        Lane::Irq,
        Lane::Ppu,
        Lane::PpuDots,
        Lane::Line,
        Lane::OamDma,
        Lane::Dmc,
        Lane::Apu,
        Lane::Audio,
        Lane::Mapper,
        Lane::Pad,
    ]
}

/// What the lanes and breakpoints compare against, taken before the CPU's cycle.
#[derive(Clone, Copy, Debug)]
pub struct Before {
    pub line: u16,
    pub dot: u16,
    pub frame: u64,
    pub status: u8,
    pub frame_irq: bool,
    pub frame_pending: bool,
    pub dmc_irq: bool,
    pub dmc_remaining: u16,
}

impl Before {
    pub fn of(bus: &Bus) -> Before {
        let (p, a) = (&bus.ppu, &bus.apu);
        Before {
            line: p.line,
            dot: p.dot,
            frame: p.frame_count,
            status: p.status,
            frame_irq: a.frame.irq,
            frame_pending: a.frame.pending.is_some(),
            dmc_irq: a.dmc.irq,
            dmc_remaining: a.dmc.remaining,
        }
    }
}

/// What a tick did that a breakpoint can stop on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Happened {
    /// The CPU's bus access, if it made one (not on a halted cycle).
    pub access: Option<BusOp>,
    /// The vertical blank flag rose.
    pub vblank: bool,
    /// The sprite 0 hit flag rose.
    pub sprite0: bool,
    /// The sprite overflow flag rose.
    pub overflow: bool,
    /// The APU's frame IRQ flag rose.
    pub frame_irq: bool,
    /// The DMC's IRQ flag rose.
    pub dmc_irq: bool,
    /// A write changed a mapper's bank or mirroring.
    pub mapper: bool,
    /// A $4014 write started an OAM DMA.
    pub oam_dma: bool,
    /// The DMAs' work on a halted cycle.
    pub dma: DmaWork,
}

impl Happened {
    pub fn of(b: &Before, cpu: &Mos6502, bus: &Bus, dma: DmaWork) -> Happened {
        let access = (!cpu.stalled).then_some(cpu.last);
        let write = |pred: &dyn Fn(u16) -> bool| access.is_some_and(|a| a.kind.is_write() && pred(a.addr));
        let rose = |mask: u8| b.status & mask == 0 && bus.ppu.status & mask != 0;
        // the flag rises on line 241 dot 1: the cycle's three dots start at most two dots before it
        let at_vblank = matches!((b.line, b.dot), (POST_RENDER_LINE, 340) | (VBLANK_LINE, 0) | (VBLANK_LINE, 1));
        Happened {
            access,
            vblank: at_vblank && bus.ppu.status & 0x80 != 0,
            sprite0: rose(0x40),
            overflow: rose(0x20),
            frame_irq: !b.frame_irq && bus.apu.frame.irq,
            dmc_irq: !b.dmc_irq && bus.apu.dmc.irq,
            mapper: bus.mapper_changed && write(&|a| a >= 0x4020),
            oam_dma: write(&|a| a == 0x4014),
            dma,
        }
    }
}

/// The PPU's registers' names.
pub const PPU_REGS: [&str; 8] =
    ["PPUCTRL", "PPUMASK", "PPUSTATUS", "OAMADDR", "OAMDATA", "PPUSCROLL", "PPUADDR", "PPUDATA"];

fn join(parts: Vec<String>) -> String {
    parts.join(", ")
}

/// PPUCTRL decoded.
pub fn ctrl_text(v: u8) -> String {
    join(vec![
        format!("NMI {}", if v & 0x80 != 0 { "on" } else { "off" }),
        format!("sprites {}", if v & 0x20 != 0 { "8x16" } else { "8x8" }),
        format!("BG ${}000", (v >> 4) & 1),
        format!("sprite table ${}000", (v >> 3) & 1),
        format!("+{}", if v & 0x04 != 0 { 32 } else { 1 }),
        format!("NT ${:04X}", 0x2000 + (v as u16 & 3) * 0x400),
    ])
}

/// PPUMASK decoded.
pub fn mask_text(v: u8) -> String {
    let mut p = vec![];
    for (bit, name) in [(3, "BG"), (4, "sprites")] {
        p.push(format!("{name} {}", if v >> bit & 1 != 0 { "on" } else { "off" }));
    }
    for (bit, name) in [(1, "left BG"), (2, "left sprites"), (0, "greyscale")] {
        if v >> bit & 1 != 0 {
            p.push(name.into());
        }
    }
    let emph: Vec<&str> =
        [(5, "red"), (6, "green"), (7, "blue")].iter().filter(|(bit, _)| v >> bit & 1 != 0).map(|&(_, n)| n).collect();
    if !emph.is_empty() {
        p.push(format!("emphasis {}", emph.join("+")));
    }
    join(p)
}

/// PPUSTATUS's flags by name.
pub fn status_text(v: u8) -> String {
    let f: Vec<&str> = [(0x80, "vblank"), (0x40, "sprite 0 hit"), (0x20, "overflow")]
        .iter()
        .filter(|(m, _)| v & m != 0)
        .map(|&(_, n)| n)
        .collect();
    if f.is_empty() {
        "no flags".into()
    } else {
        f.join(", ")
    }
}

/// A CPU access to a PPU register, decoded, from the PPU after it.
pub fn ppu_access_text(a: BusOp, ppu: &Ppu) -> String {
    let reg = (a.addr & 7) as usize;
    let name = PPU_REGS[reg];
    let v = a.value;
    let mirror = if a.addr > 0x2007 { format!(" (at {:04X})", a.addr) } else { String::new() };
    let text = if !a.kind.is_write() {
        let what = if a.kind == BusKind::Dummy { "dummy read" } else { "read" };
        match reg {
            2 => format!("{name} {what} = {v:02X}: {}", status_text(v)),
            7 => format!("{name} {what} = {v:02X}, v now {:04X}", ppu.v),
            4 => format!("{name} {what} = {v:02X}"),
            _ => format!("{name} {what} = {v:02X} (write-only: the I/O latch)"),
        }
    } else if ppu.resetting && matches!(reg, 0 | 1 | 5 | 6) {
        format!("{name} = {v:02X} ignored: the PPU is still resetting")
    } else {
        // the write flipped w: w set now means it was the first write
        let first = ppu.w;
        match reg {
            0 => format!("{name} = {v:02X}: {}", ctrl_text(v)),
            1 => format!("{name} = {v:02X}: {}", mask_text(v)),
            3 => format!("{name} = {v:02X}"),
            4 => format!("{name} = {v:02X}, OAMADDR now {:02X}", ppu.oam_addr),
            5 if first => format!("{name} X = {v} (coarse {}, fine {})", v >> 3, v & 7),
            5 => format!("{name} Y = {v} (coarse {}, fine {})", v >> 3, v & 7),
            6 if first => format!("{name} high = {v:02X}"),
            6 => format!("{name} low = {v:02X}: v = {:04X}", ppu.v),
            7 => format!("{name} = {v:02X}, v now {:04X}", ppu.v),
            _ => format!("{name} = {v:02X} (read-only)"),
        }
    };
    text + &mirror
}

fn on(b: bool) -> &'static str {
    if b {
        "on"
    } else {
        "off"
    }
}

/// The first register of a pulse or the noise: `DDLC VVVV`.
fn envelope_text(v: u8) -> String {
    let halt = if v & 0x20 != 0 { ", length halted (envelope loops)" } else { "" };
    if v & 0x10 != 0 {
        format!("constant volume {}{halt}", v & 15)
    } else {
        format!("envelope period {}{halt}", v & 15)
    }
}

/// A write to an APU register ($4000-$4013, $4015, $4017), decoded, from the APU after it.
pub fn apu_write_text(addr: u16, v: u8, apu: &super::apu::Apu) -> String {
    let length = LENGTHS[(v >> 3) as usize];
    let body = match addr {
        0x4000..=0x4007 => {
            let n = (addr - 0x4000) / 4;
            let p = &apu.pulse[n as usize];
            let name = format!("pulse {}", n + 1);
            match addr & 3 {
                0 => {
                    format!("{name}: duty {}, {}", ["12.5%", "25%", "50%", "75%"][(v >> 6) as usize], envelope_text(v))
                }
                1 => format!(
                    "{name} sweep {}: period {}, {}, shift {}",
                    on(v & 0x80 != 0),
                    (v >> 4) & 7,
                    if v & 0x08 != 0 { "down" } else { "up" },
                    v & 7
                ),
                2 => format!("{name} period low: period {}", p.period),
                _ => format!("{name} period high, length {length}: period {}, restart", p.period),
            }
        }
        0x4008 => format!("triangle: {}linear reload {}", if v & 0x80 != 0 { "length halted, " } else { "" }, v & 0x7F),
        0x400A => format!("triangle period low: period {}", apu.triangle.period),
        0x400B => format!("triangle period high, length {length}: period {}", apu.triangle.period),
        0x400C => format!("noise: {}", envelope_text(v)),
        0x400E => format!(
            "noise: {} mode, period {} cycles",
            if v & 0x80 != 0 { "short" } else { "long" },
            NOISE_PERIODS[(v & 15) as usize]
        ),
        0x400F => format!("noise length {length}, restart"),
        0x4010 => format!(
            "DMC: IRQ {}, {}rate {} cycles a bit",
            on(v & 0x80 != 0),
            if v & 0x40 != 0 { "loop, " } else { "" },
            DMC_RATES[(v & 15) as usize]
        ),
        0x4011 => format!("DMC level = {}", v & 0x7F),
        0x4012 => format!("DMC sample at {:04X}", apu.dmc.sample_addr),
        0x4013 => format!("DMC sample length {} bytes", apu.dmc.sample_len),
        0x4015 => {
            let ch: Vec<&str> = ["pulse 1", "pulse 2", "triangle", "noise", "DMC"]
                .iter()
                .enumerate()
                .filter(|(i, _)| v >> i & 1 != 0)
                .map(|(_, n)| *n)
                .collect();
            format!("enable: {}", if ch.is_empty() { "none".to_string() } else { ch.join(", ") })
        }
        0x4017 => format!(
            "frame counter: {}{}",
            if v & 0x80 != 0 { "5-step" } else { "4-step" },
            if v & 0x40 != 0 { ", IRQ inhibited" } else { "" }
        ),
        _ => "unused".into(),
    };
    format!("{addr:04X} = {v:02X}: {body}")
}

/// The pads' buttons by name.
pub fn buttons_text(b: u8) -> String {
    let names = ["A", "B", "Select", "Start", "Up", "Down", "Left", "Right"];
    let held: Vec<&str> = (0..8).filter(|i| b >> i & 1 != 0).map(|i| names[i]).collect();
    if held.is_empty() {
        "none".into()
    } else {
        held.join(" ")
    }
}

/// A line's kind.
pub fn line_kind(line: u16) -> &'static str {
    match line {
        l if l < VISIBLE_LINES => "visible",
        POST_RENDER_LINE => "post-render",
        PRE_RENDER_LINE => "pre-render",
        _ => "vblank",
    }
}

/// The `dots` lane's segment of a dot: (index, kind); its text is `segment_text`. `fetching`:
/// rendering is on and the line fetches.
fn segment(line: u16, dot: u16, fetching: bool) -> (u64, &'static str) {
    if !fetching {
        return (0, "idle");
    }
    match dot {
        0 => (1, "idle"),
        1..=64 if line < VISIBLE_LINES => (2, "bg"),
        65..=256 if line < VISIBLE_LINES => (3, "bg"),
        1..=256 => (2, "bg"),
        257..=320 => (4, "sprite"),
        321..=336 => (5, "prefetch"),
        _ => (6, "nt"),
    }
}

/// The text of `segment`'s run, built only when a run starts.
fn segment_text(ppu: &Ppu, line: u16, dot: u16, fetching: bool) -> String {
    let visible = line < VISIBLE_LINES;
    if !fetching {
        let why = match line_kind(line) {
            "visible" | "pre-render" => "rendering off",
            "post-render" => "post-render line",
            _ => "vertical blank",
        };
        return format!("no fetches: {why}");
    }
    let next = if line == PRE_RENDER_LINE { 0 } else { line + 1 };
    match dot {
        0 => "dot 0: idle".into(),
        1..=64 if visible => "dots 1-64: tiles (NT, AT, PT low, PT high); secondary OAM cleared".into(),
        65..=256 if visible => format!("dots 65-256: tiles; sprite evaluation for line {next}"),
        1..=256 => "dots 1-256: tiles, unused (pre-render line)".into(),
        257..=320 if visible => {
            format!("dots 257-320: sprite patterns for line {next}, {} sprites", ppu.sprites.found.min(8))
        }
        257..=320 => "dots 257-320: sprite fetches, none drawn on line 0".into(),
        321..=336 => format!("dots 321-336: line {next}'s first two tiles"),
        _ => "dots 337-340: two unused NT fetches".into(),
    }
}

/// The frame counter's step on this cycle, if it made one.
fn frame_step(b: &Before, apu: &super::apu::Apu) -> Option<(&'static str, String)> {
    let f = &apu.frame;
    if b.frame_pending && f.pending.is_none() && f.counter == 0 {
        let mode = if f.five_step { "5-step, quarter and half frame now" } else { "4-step" };
        return Some(("reset", format!("frame counter reset: {mode}")));
    }
    let steps = if f.five_step { FRAME_STEPS_5 } else { FRAME_STEPS_4 };
    let i = steps.iter().position(|&s| s == f.counter)?;
    Some(if i % 2 == 1 {
        ("half", format!("step {}: quarter and half frame", i + 1))
    } else {
        ("quarter", format!("step {}: quarter frame", i + 1))
    })
}

/// Records the chips' lanes for the tick that ran at `cycle`. Nothing when the trace is off.
pub fn trace(trace: &mut Trace, cycle: u64, nes: &Nes, b: &Before, h: &Happened) {
    if !trace.enabled {
        return;
    }
    let bus = &nes.bus;
    let ppu = &bus.ppu;
    // the line and the dots, from the cycle's first dot
    let fetching = ppu.rendering() && (b.line < VISIBLE_LINES || b.line == PRE_RENDER_LINE);
    let line_key = b.frame << 9 | b.line as u64;
    trace.span(Lane::Line, cycle, line_kind(b.line), line_key, || {
        format!("line {} ({}), frame {}", b.line, line_kind(b.line), b.frame)
    });
    let (seg, kind) = segment(b.line, b.dot, fetching);
    trace.span(Lane::PpuDots, cycle, kind, line_key << 3 | seg, || segment_text(ppu, b.line, b.dot, fetching));
    if h.vblank {
        trace.point(Lane::Ppu, cycle, "vblank", || format!("vertical blank: NMI {}", on(ppu.ctrl & 0x80 != 0)));
    }
    if h.sprite0 {
        trace.point(Lane::Ppu, cycle, "sprite0", || format!("sprite 0 hit, line {} dot {}", ppu.line, ppu.dot));
    }
    if h.overflow {
        trace.point(Lane::Ppu, cycle, "overflow", || format!("sprite overflow, line {}", ppu.line));
    }
    // the DMAs
    let oam = bus.oam_dma;
    if oam.active || h.dma.oam.is_some() {
        trace.span(Lane::OamDma, cycle, "copy", oam.page as u64, || {
            format!("OAM DMA: {:02X}00-{:02X}FF to OAM", oam.page, oam.page)
        });
    }
    let dmc = &bus.apu.dmc;
    if b.dmc_remaining == 0 && dmc.remaining > 0 && h.dma.dmc.is_none() {
        trace.point(Lane::Dmc, cycle, "start", || format!("sample at {:04X}, {} bytes", dmc.addr, dmc.remaining));
    }
    if let Some(super::bus::DmaCycle::Get(from)) = h.dma.dmc {
        trace.point(Lane::Dmc, cycle, "fetch", || {
            format!("fetch {from:04X} = {:02X}, {} bytes left", dmc.buffer.unwrap_or(0), dmc.remaining)
        });
    }
    if h.dmc_irq {
        trace.point(Lane::Dmc, cycle, "irq", || "IRQ: the sample ended".into());
    }
    // the APU's frame counter
    if let Some((kind, text)) = frame_step(b, &bus.apu) {
        trace.point(Lane::Apu, cycle, kind, || text);
    }
    if h.frame_irq {
        trace.point(Lane::Apu, cycle, "irq", || "frame IRQ".into());
    }
    let Some(a) = h.access else { return };
    let write = a.kind.is_write();
    match a.addr {
        0x2000..=0x3FFF => {
            trace.point(Lane::Ppu, cycle, if write { "write" } else { "read" }, || ppu_access_text(a, ppu));
        }
        0x4014 if write => trace.point(Lane::OamDma, cycle, "start", || format!("$4014 = {:02X}: OAM DMA", a.value)),
        0x4016 if write => trace.point(Lane::Pad, cycle, "strobe", || {
            let p = &bus.pads.pads;
            format!(
                "strobe {}: pad 1 {}, pad 2 {}",
                a.value & 1,
                buttons_text(p[0].buttons),
                buttons_text(p[1].buttons)
            )
        }),
        0x4016 | 0x4017 if !write => trace.point(Lane::Pad, cycle, "read", || {
            let n = (a.addr & 1) as usize;
            format!("pad {} read: {} (holding {})", n + 1, a.value & 1, buttons_text(bus.pads.pads[n].buttons))
        }),
        0x4015 if !write => {
            trace.point(Lane::Apu, cycle, "read", || format!("status read = {:02X}", a.value));
        }
        0x4000..=0x4013 | 0x4015 | 0x4017 if write => {
            trace.point(Lane::Apu, cycle, "write", || apu_write_text(a.addr, a.value, &bus.apu));
        }
        _ if h.mapper => trace.point(Lane::Mapper, cycle, "bank", || {
            let c = &bus.cart;
            format!("{:04X} = {:02X}: {}, {} mirroring", a.addr, a.value, c.mapper.describe(), c.mirroring().name())
        }),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::tests::rom;
    use crate::{Machine, Point};

    #[test]
    fn thirteen_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            ["6502", "bus", "stall", "IRQ", "PPU", "dots", "line", "OAM DMA", "DMC", "APU", "Audio", "mapper", "pad"]
        );
    }

    /// LDA $2002; BPL back, three times: past the PPU's reset (at power-on the flag is set).
    const WAIT_RESET: [u8; 15] =
        [0xAD, 0x02, 0x20, 0x10, 0xFB, 0xAD, 0x02, 0x20, 0x10, 0xFB, 0xAD, 0x02, 0x20, 0x10, 0xFB];

    /// Runs `code` (see `rom`) for `cycles` with the trace on.
    fn traced(code: &[u8], cycles: u64) -> (Nes, Trace) {
        let mut n = Nes::new(&rom(code)).unwrap();
        let mut t = Trace::on();
        for _ in 0..cycles {
            n.tick(&mut t);
        }
        (n, t)
    }

    fn points(t: &Trace, lane: Lane) -> Vec<&Point> {
        t.points.iter().filter(|p| p.lane == lane).collect()
    }

    #[test]
    fn nothing_is_recorded_with_the_trace_off() {
        let mut n = Nes::new(&rom(&[0xA9, 0x80, 0x8D, 0x00, 0x20, 0x4C, 0x05, 0xC0])).unwrap();
        let mut t = Trace::default();
        for _ in 0..40_000 {
            n.tick(&mut t);
        }
        assert!(t.runs.is_empty() && t.points.is_empty());
    }

    #[test]
    fn ppu_register_accesses_are_decoded() {
        // wait out the PPU's reset (power-on's flag, then two vertical blanks), then LDA #$90;
        // STA $2000; LDA #$21; STA $2006; LDA #$08; STA $2006; LDA #$55; STA $2007; JMP *
        let mut code = WAIT_RESET.to_vec();
        code.extend([0xA9, 0x90, 0x8D, 0x00, 0x20, 0xA9, 0x21, 0x8D, 0x06, 0x20, 0xA9, 0x08, 0x8D, 0x06, 0x20]);
        code.extend([0xA9, 0x55, 0x8D, 0x07, 0x20, 0x4C, 0x23, 0xC0]);
        let (_, t) = traced(&code, 90_000);
        let all: Vec<String> = points(&t, Lane::Ppu).iter().map(|p| p.text.clone()).collect();
        assert!(all.iter().any(|s| s.starts_with("PPUSTATUS read = ") && s.ends_with(": vblank")), "{all:?}");
        assert!(
            all.contains(&"PPUCTRL = 90: NMI on, sprites 8x8, BG $1000, sprite table $0000, +1, NT $2000".into()),
            "{all:?}"
        );
        assert!(all.contains(&"PPUADDR high = 21".into()), "{all:?}");
        assert!(all.contains(&"PPUADDR low = 08: v = 2108".into()), "{all:?}");
        assert!(all.contains(&"PPUDATA = 55, v now 2109".into()), "{all:?}");
        assert!(points(&t, Lane::Ppu).iter().any(|p| p.kind == "vblank" && p.text == "vertical blank: NMI off"));
        assert!(points(&t, Lane::Ppu).iter().any(|p| p.kind == "vblank" && p.text == "vertical blank: NMI on"));
    }

    #[test]
    fn lines_and_dot_segments_are_runs() {
        // rendering on once the PPU has reset: LDA #$18; STA $2001; JMP *
        let mut code = WAIT_RESET.to_vec();
        code.extend([0xA9, 0x18, 0x8D, 0x01, 0x20, 0x4C, 0x14, 0xC0]);
        let (n, t) = traced(&code, 100_000);
        assert!(n.bus.ppu.rendering());
        let line = |kind: &str| t.runs.iter().filter(|r| r.lane == Lane::Line && r.kind == kind).count();
        assert!(line("visible") >= 240 && line("vblank") >= 20 && line("pre-render") >= 1 && line("post-render") >= 1);
        let first = t.runs.iter().find(|r| r.lane == Lane::Line).unwrap();
        assert!(first.text.starts_with("line 0 (visible), frame 0"), "{}", first.text);
        // a rendered visible line: 1-64, 65-256, 257-320, 321-336, 337-340 (dot 0's idle run only
        // when a cycle starts on it)
        let line_100: Vec<&str> = t
            .runs
            .iter()
            .filter(|r| r.lane == Lane::PpuDots && r.key >> 3 == (2 << 9 | 100) && r.kind != "idle")
            .map(|r| r.kind)
            .collect();
        assert_eq!(line_100, ["bg", "bg", "sprite", "prefetch", "nt"]);
        let eval = t.runs.iter().find(|r| r.lane == Lane::PpuDots && r.text.starts_with("dots 65-256")).unwrap();
        assert!(eval.text.contains("sprite evaluation for line"), "{}", eval.text);
        assert!(t.runs.iter().any(|r| r.lane == Lane::PpuDots && r.text == "no fetches: vertical blank"));
        // the lane stays light: a handful of runs a line
        let dots = t.runs.iter().filter(|r| r.lane == Lane::PpuDots).count();
        assert!(dots < 262 * 7 * 2, "{dots} runs");
    }

    #[test]
    fn oam_dma_is_a_run_from_the_write() {
        // LDA #$02; STA $4014; JMP *
        let (_, t) = traced(&[0xA9, 0x02, 0x8D, 0x14, 0x40, 0x4C, 0x05, 0xC0], 700);
        let runs: Vec<(u64, u64, &str)> =
            t.runs.iter().filter(|r| r.lane == Lane::OamDma).map(|r| (r.from, r.to, r.text.as_str())).collect();
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0].2, "OAM DMA: 0200-02FF to OAM");
        assert!((514..=515).contains(&(runs[0].1 - runs[0].0 + 1)), "the write, then 513 or 514: {runs:?}");
        let start = points(&t, Lane::OamDma);
        assert_eq!(start.len(), 1);
        assert_eq!((start[0].cycle, start[0].text.as_str()), (runs[0].0, "$4014 = 02: OAM DMA"));
    }

    #[test]
    fn the_dmc_shows_its_start_its_fetches_and_its_irq() {
        // LDA #$8F; STA $4010 (IRQ on, rate 15); LDA #0; STA $4013 (1 byte); LDA #$10; STA $4015;
        // CLI; JMP *
        let code = [0xA9, 0x8F, 0x8D, 0x10, 0x40, 0xA9, 0x00, 0x8D, 0x13, 0x40, 0xA9, 0x10, 0x8D, 0x15, 0x40, 0x58];
        let mut code = code.to_vec();
        code.extend([0x4C, 0x10, 0xC0]);
        let (_, t) = traced(&code, 200);
        let dmc: Vec<(&str, &str)> = points(&t, Lane::Dmc).iter().map(|p| (p.kind, p.text.as_str())).collect();
        assert_eq!(dmc[0], ("start", "sample at C000, 1 bytes"));
        assert_eq!(dmc[1], ("fetch", "fetch C000 = A9, 0 bytes left"));
        assert_eq!(dmc[2], ("irq", "IRQ: the sample ended"));
        assert_eq!(dmc.len(), 3, "{dmc:?}");
    }

    #[test]
    fn apu_writes_and_frame_steps_are_points() {
        // LDA #$BF; STA $4000; LDA #$08; STA $4015 (noise only); LDA #$C0; STA $4017; JMP *
        let code = [0xA9, 0xBF, 0x8D, 0x00, 0x40, 0xA9, 0x08, 0x8D, 0x15, 0x40, 0xA9, 0xC0, 0x8D, 0x17, 0x40];
        let mut code = code.to_vec();
        code.extend([0x4C, 0x0F, 0xC0]);
        let (_, t) = traced(&code, 30_000);
        let apu: Vec<(&str, &str)> = points(&t, Lane::Apu).iter().map(|p| (p.kind, p.text.as_str())).collect();
        assert_eq!(
            apu[0],
            ("write", "4000 = BF: pulse 1: duty 50%, constant volume 15, length halted (envelope loops)")
        );
        assert_eq!(apu[1], ("write", "4015 = 08: enable: noise"));
        assert_eq!(apu[2], ("write", "4017 = C0: frame counter: 5-step, IRQ inhibited"));
        assert_eq!(apu[3], ("reset", "frame counter reset: 5-step, quarter and half frame now"));
        assert_eq!(apu[4], ("quarter", "step 1: quarter frame"));
        assert_eq!(apu[5], ("half", "step 2: quarter and half frame"));
    }

    #[test]
    fn the_frame_irq_is_a_point() {
        let (_, t) = traced(&[0x4C, 0x00, 0xC0], 30_000);
        let irq: Vec<&Point> = points(&t, Lane::Apu).into_iter().filter(|p| p.kind == "irq").collect();
        assert_eq!(irq.len(), 1);
        assert_eq!(irq[0].text, "frame IRQ");
    }

    #[test]
    fn a_bank_switch_is_a_mapper_point() {
        // UxROM: LDA #$01; STA $8000; JMP *
        let mut f = rom(&[0xA9, 0x01, 0x8D, 0x00, 0x80, 0x4C, 0x05, 0xC0]);
        f[6] = 0x20; // mapper 2
        let mut n = Nes::new(&f).unwrap();
        let mut t = Trace::on();
        for _ in 0..30 {
            n.tick(&mut t);
        }
        let m: Vec<&str> = points(&t, Lane::Mapper).iter().map(|p| p.text.as_str()).collect();
        assert_eq!(m, ["8000 = 01: UxROM bank 01, horizontal mirroring"]);
    }

    #[test]
    fn the_pads_strobe_and_reads_are_points() {
        // LDA #1; STA $4016; LDA #0; STA $4016; LDA $4016; JMP *
        let code = [0xA9, 0x01, 0x8D, 0x16, 0x40, 0xA9, 0x00, 0x8D, 0x16, 0x40, 0xAD, 0x16, 0x40, 0x4C, 0x0D, 0xC0];
        let mut n = Nes::new(&rom(&code)).unwrap();
        n.input(0, super::super::pad::A as u32 | super::super::pad::START as u32);
        let mut t = Trace::on();
        for _ in 0..40 {
            n.tick(&mut t);
        }
        let pad: Vec<(&str, &str)> = points(&t, Lane::Pad).iter().map(|p| (p.kind, p.text.as_str())).collect();
        assert_eq!(
            pad,
            [
                ("strobe", "strobe 1: pad 1 A Start, pad 2 none"),
                ("strobe", "strobe 0: pad 1 A Start, pad 2 none"),
                ("read", "pad 1 read: 1 (holding A Start)"),
            ]
        );
    }

    #[test]
    fn sprite_0_hit_is_a_point() {
        let mut n = Nes::new(&rom(&[0x4C, 0x00, 0xC0])).unwrap();
        let b = Before::of(&n.bus);
        n.bus.ppu.status |= 0x40;
        let h = Happened::of(&b, &n.cpu, &n.bus, DmaWork::default());
        assert!(h.sprite0 && !h.vblank && !h.overflow);
        let mut t = Trace::on();
        trace(&mut t, 5, &n, &b, &h);
        let p = points(&t, Lane::Ppu);
        assert_eq!((p[0].kind, p[0].cycle), ("sprite0", 5));
        assert!(p[0].text.starts_with("sprite 0 hit, line "), "{}", p[0].text);
    }
}
