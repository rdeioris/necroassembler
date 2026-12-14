//! The Atari 2600's lanes, in display order: the 6502's four (`mos6502::debug`; the 6507 has no
//! interrupt pins, so `IRQ` shows only RESET and BRK), then the TIA's, the line, the RIOT's, the
//! sound and the controllers.
//!
//! - `TIA`: a point per write to a TIA register other than the sound's, decoded ("RESP0 at clock
//!   120: drawn from pixel 57", "HMOVE: P0 1 right ...", "GRP0 = 3C: ..XXXX.."), a point per read
//!   of a collision register, and a `collision` point when a collision latch sets.
//! - `line`: a run per line and part of one: `vsync`, `vblank` or `visible` (VSYNC and VBLANK as
//!   they are on the run's first cycle; a write changing them starts a new run), its text the
//!   line, the frame and the colour clock it starts on.
//! - `RIOT`: points for the timer's writes (the value and the interval), its underflow, the INTIM
//!   and TIMINT reads, and writes to the ports' output and direction registers.
//! - `TIA audio`: a point per AUDC, AUDF or AUDV write, decoded (the waveform, the divider and the
//!   note it makes, the volume).
//! - `Audio`: drawn from the audio log, not the trace.
//! - `pad`: a point per read of the controllers: SWCHA (the joysticks), SWCHB (the switches),
//!   INPT4 and INPT5 (the fire buttons), with what is held.
//!
//! The texts are built only when the trace records; what the breakpoints need (`Happened`) is a few
//! compares, made only when the trace records or a chip breakpoint is set.

use super::bus::{decode, Decoded};
use super::input::{Input, DOWN, FIRE, LEFT, RIGHT, UP};
use super::riot::Riot;
use super::tia::audio::{MODES, PERIODS};
use super::tia::video::{player_mode, BL, P0};
use super::tia::{reg, Tia};
use super::timing::*;
use super::{Atari2600, Bus};
use crate::mos6502::{BusKind, BusOp, Mos6502};
use crate::{Lane, Trace};

/// The 2600's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::Mos6502,
        Lane::Bus,
        Lane::Stall,
        Lane::Irq,
        Lane::Tia,
        Lane::Line,
        Lane::Riot,
        Lane::TiaAudio,
        Lane::Audio,
        Lane::Pad,
    ]
}

/// What the lanes and breakpoints compare against, taken before the CPU's cycle.
#[derive(Clone, Copy, Debug)]
pub struct Before {
    pub line: u16,
    pub clock: u8,
    pub frame: u64,
    pub vsync: bool,
    pub vblank: bool,
    pub collisions: [u8; 8],
    pub timer_flag: bool,
}

impl Before {
    pub fn of(bus: &Bus) -> Before {
        let t = &bus.tia;
        Before {
            line: t.line,
            clock: t.hclock,
            frame: t.frame_count,
            vsync: t.regs[reg::VSYNC as usize] & 2 != 0,
            vblank: t.regs[reg::VBLANK as usize] & 2 != 0,
            collisions: t.collisions,
            timer_flag: bus.riot.flag,
        }
    }
}

/// What a tick did that a breakpoint can stop on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Happened {
    /// The CPU's bus access, if it made one (not on a cycle WSYNC held it).
    pub access: Option<BusOp>,
    /// A frame ended (VSYNC turned off).
    pub frame: bool,
    /// The RIOT's timer went past 0.
    pub timer: bool,
    /// The collision latches that set, in the read registers' layout.
    pub collisions: [u8; 8],
}

impl Happened {
    pub fn of(b: &Before, cpu: &Mos6502, bus: &Bus) -> Happened {
        let mut collisions = [0; 8];
        for (n, c) in collisions.iter_mut().enumerate() {
            *c = bus.tia.collisions[n] & !b.collisions[n];
        }
        Happened {
            access: (!cpu.stalled).then_some(cpu.last),
            frame: bus.tia.frame_count != b.frame,
            timer: !b.timer_flag && bus.riot.flag,
            collisions,
        }
    }

    /// The TIA register the CPU wrote (A0-A5), if it wrote one.
    pub fn tia_write(&self) -> Option<u8> {
        let a = self.access.filter(|a| a.kind.is_write())?;
        match decode(a.addr) {
            Decoded::Tia(r) => Some(r),
            _ => None,
        }
    }

    /// A collision latch set.
    pub fn collided(&self) -> bool {
        self.collisions.iter().any(|&c| c != 0)
    }
}

/// The TIA's write registers' names, by address (A0-A5); $2D-$3F are unused.
pub const TIA_WRITE: [&str; 0x2D] = [
    "VSYNC", "VBLANK", "WSYNC", "RSYNC", "NUSIZ0", "NUSIZ1", "COLUP0", "COLUP1", "COLUPF", "COLUBK", "CTRLPF", "REFP0",
    "REFP1", "PF0", "PF1", "PF2", "RESP0", "RESP1", "RESM0", "RESM1", "RESBL", "AUDC0", "AUDC1", "AUDF0", "AUDF1",
    "AUDV0", "AUDV1", "GRP0", "GRP1", "ENAM0", "ENAM1", "ENABL", "HMP0", "HMP1", "HMM0", "HMM1", "HMBL", "VDELP0",
    "VDELP1", "VDELBL", "RESMP0", "RESMP1", "HMOVE", "HMCLR", "CXCLR",
];

/// The TIA's read registers' names, by address (A0-A3).
pub const TIA_READ: [&str; 16] = [
    "CXM0P",
    "CXM1P",
    "CXP0FB",
    "CXP1FB",
    "CXM0FB",
    "CXM1FB",
    "CXBLPF",
    "CXPPMM",
    "INPT0",
    "INPT1",
    "INPT2",
    "INPT3",
    "INPT4",
    "INPT5",
    "unused 0E",
    "unused 0F",
];

/// The movable objects' names, by index.
pub const OBJECTS: [&str; 5] = ["P0", "P1", "M0", "M1", "BL"];

/// The collisions, by read register and bit (7, then 6).
pub const COLLISIONS: [[&str; 2]; 8] = [
    ["M0-P1", "M0-P0"],
    ["M1-P0", "M1-P1"],
    ["P0-PF", "P0-BL"],
    ["P1-PF", "P1-BL"],
    ["M0-PF", "M0-BL"],
    ["M1-PF", "M1-BL"],
    ["BL-PF", ""],
    ["P0-P1", "M0-M1"],
];

/// The write register `a`'s name.
pub fn tia_write_name(a: u8) -> String {
    TIA_WRITE.get(a as usize).map_or_else(|| format!("unused {a:02X}"), |n| n.to_string())
}

/// The collisions set in `latches` (the read registers' layout), by name.
pub fn collision_names(latches: &[u8; 8]) -> Vec<&'static str> {
    let mut v = vec![];
    for (n, l) in latches.iter().enumerate() {
        for (i, bit) in [0x80, 0x40].iter().enumerate() {
            if l & bit != 0 && !COLLISIONS[n][i].is_empty() {
                v.push(COLLISIONS[n][i]);
            }
        }
    }
    v
}

fn on(b: bool) -> &'static str {
    if b {
        "on"
    } else {
        "off"
    }
}

/// The pixel the beam's next counted clock draws: the motion clock is held through HBLANK, so
/// during it the next is the one HBLANK ends on (68, or 76 after an HMOVE).
fn next_pixel(t: &Tia) -> u8 {
    // (on clock 0 the flag still holds the last line's state: HBLANK starts as the clock runs)
    if !t.hblank && t.hclock >= HBLANK_CLOCKS {
        return t.hclock - HBLANK_CLOCKS;
    }
    let end = if t.hclock < HBLANK_DECODE {
        if t.hmove_latch {
            HMOVE_HBLANK_CLOCKS
        } else {
            HBLANK_CLOCKS
        }
    } else {
        t.hblank_end
    };
    end - HBLANK_CLOCKS
}

/// Object `o`'s position: the pixel its main copy starts on (a player's left edge), from its
/// counter, as it stands (an HMOVE still running moves it on).
pub fn position(t: &Tia, o: usize) -> u8 {
    let delay = match o {
        P0 | 1 => {
            let (_, scale) = player_mode(t.regs[(reg::NUSIZ0 as usize) + o]);
            PLAYER_DELAY + if scale > 1 { WIDE_PLAYER_EXTRA } else { 0 }
        }
        BL => BALL_DELAY,
        _ => MISSILE_DELAY,
    };
    let w = WIDTH as i32;
    (next_pixel(t) as i32 - t.objects[o].count as i32 + delay as i32).rem_euclid(w) as u8
}

/// The signed motion of an HMxx value: positive moves left.
pub fn motion(v: u8) -> i8 {
    (v as i8) >> 4
}

fn motion_text(v: u8) -> String {
    match motion(v) {
        0 => "none".into(),
        m if m > 0 => format!("{m} left"),
        m => format!("{} right", -m),
    }
}

/// NUSIZx decoded.
pub fn nusiz_text(v: u8) -> String {
    let copies = [
        "one copy",
        "two copies close",
        "two copies medium",
        "three copies close",
        "two copies wide",
        "double size",
        "three copies medium",
        "quad size",
    ][(v & 7) as usize];
    format!("{copies}, missile {} px", 1 << ((v >> 4) & 3))
}

/// CTRLPF decoded.
pub fn ctrlpf_text(v: u8) -> String {
    let mut p = vec![if v & 1 != 0 { "reflected" } else { "repeated" }.to_string()];
    if v & 2 != 0 {
        p.push("score".into());
    }
    if v & 4 != 0 {
        p.push("playfield priority".into());
    }
    p.push(format!("ball {} px", 1 << ((v >> 4) & 3)));
    p.join(", ")
}

/// A colour register decoded: hue and luminance.
pub fn colour_text(v: u8) -> String {
    format!("hue {}, luminance {}", v >> 4, (v >> 1) & 7)
}

/// A graphics byte as pixels, bit 7 first.
pub fn bits_text(v: u8) -> String {
    (0..8).rev().map(|i| if v >> i & 1 != 0 { 'X' } else { '.' }).collect()
}

/// A write of `v` to TIA register `a` (not the sound's), decoded, from the TIA after it took
/// effect.
pub fn tia_write_text(a: u8, v: u8, t: &Tia) -> String {
    let name = tia_write_name(a);
    let r = |x: u8| t.regs[x as usize];
    let body = match a {
        reg::VSYNC => format!("VSYNC {}", on(v & 2 != 0)),
        reg::VBLANK => {
            let mut p = vec![format!("blank {}", on(v & 2 != 0))];
            if v & 0x40 != 0 {
                p.push("fire buttons latched".into());
            }
            if v & 0x80 != 0 {
                p.push("paddles grounded".into());
            }
            p.join(", ")
        }
        reg::WSYNC => "the CPU waits for the line's end".into(),
        reg::RSYNC => "the line restarts".into(),
        reg::NUSIZ0 | reg::NUSIZ1 => nusiz_text(v),
        reg::COLUP0..=reg::COLUBK => colour_text(v),
        reg::CTRLPF => ctrlpf_text(v),
        reg::REFP0 | reg::REFP1 => format!("reflect {}", on(v & 8 != 0)),
        reg::PF0 => format!("{} (bits 4-7)", bits_text(v)),
        reg::PF1 | reg::PF2 => bits_text(v),
        0x10..=0x14 => {
            let o = (a - reg::RESP0) as usize;
            format!("at clock {}: drawn from pixel {}", t.hclock, position(t, o))
        }
        reg::GRP0 | reg::GRP1 => {
            let p = (a - reg::GRP0) as usize;
            let vdel = if r(reg::VDELP0 + p as u8) & 1 != 0 { ", delayed (VDELP)" } else { "" };
            format!("{}{vdel}", bits_text(v))
        }
        reg::ENAM0 | 0x1E | reg::ENABL => on(v & 2 != 0).into(),
        reg::HMP0..=reg::HMBL => motion_text(v),
        reg::VDELP0..=reg::VDELBL => format!("vertical delay {}", on(v & 1 != 0)),
        reg::RESMP0 | 0x29 => format!("missile locked to its player {}", on(v & 2 != 0)),
        reg::HMOVE => {
            let moves: Vec<String> =
                (0..5).map(|o| format!("{} {}", OBJECTS[o], motion_text(r(reg::HMP0 + o as u8)))).collect();
            let comb = if t.hmove_latch && t.hclock <= HBLANK_DECODE { ", HBLANK extended (comb)" } else { "" };
            format!("at clock {}: {}{comb}", t.hclock, moves.join(", "))
        }
        reg::HMCLR => "motions cleared".into(),
        reg::CXCLR => "collisions cleared".into(),
        _ => "unused".into(),
    };
    if matches!(a, reg::WSYNC | reg::RSYNC | reg::HMOVE | reg::HMCLR | reg::CXCLR | 0x10..=0x14) {
        format!("{name} {body}")
    } else {
        format!("{name} = {v:02X}: {body}")
    }
}

/// A sound register's write decoded; `regs` the TIA's registers after it.
pub fn audio_write_text(a: u8, v: u8, regs: &[u8]) -> String {
    let n = ((a - 0x15) % 2) as usize;
    let name = tia_write_name(a);
    let audc = regs[0x15 + n] & 15;
    let audf = regs[0x17 + n] & 31;
    let tone = || {
        let hz = SAMPLE_RATE as f64 / (audf as f64 + 1.0) / PERIODS[audc as usize] as f64;
        format!("{hz:.1} Hz")
    };
    match a {
        0x15 | 0x16 => format!("{name} = {v:02X}: {}, {}", MODES[(v & 15) as usize], tone()),
        0x17 | 0x18 => format!("{name} = {v:02X}: divide by {}, {}", audf + 1, tone()),
        _ => format!("{name} = {v:02X}: volume {}", v & 15),
    }
}

/// The RIOT's register at `a` (its I/O and timer side), for an access of kind `write`.
pub fn riot_name(a: u16, write: bool) -> &'static str {
    if a & 4 == 0 {
        return ["SWCHA", "SWACNT", "SWCHB", "SWBCNT"][(a & 3) as usize];
    }
    match (write, a & 0x10 != 0) {
        (false, _) => ["INTIM", "TIMINT"][(a & 1) as usize],
        (true, true) => ["TIM1T", "TIM8T", "TIM64T", "T1024T"][(a & 3) as usize],
        (true, false) => ["PA7 edge falling", "PA7 edge rising"][(a & 1) as usize],
    }
}

/// An access to the RIOT's I/O and timer side, decoded.
pub fn riot_text(a: BusOp, riot: &Riot) -> String {
    let write = a.kind.is_write();
    let r = a.addr & 0x2FF;
    let name = riot_name(r, write);
    let v = a.value;
    let what = if a.kind == BusKind::Dummy { "dummy read" } else { "read" };
    match (write, r & 4 != 0) {
        (true, true) if r & 0x10 != 0 => {
            format!("{name} = {v:02X}: {v} × {} cycles, flag cleared", riot.interval)
        }
        (true, true) => {
            format!("{name}: PA7's interrupt flag on its {} edge", if r & 1 != 0 { "rising" } else { "falling" })
        }
        (true, false) => format!("{name} = {v:02X}"),
        (false, true) if r & 1 == 0 => format!("{name} {what} = {v:02X}, timer flag cleared"),
        (false, _) => format!("{name} {what} = {v:02X}"),
    }
}

/// A joystick's directions and button by name.
pub fn joystick_text(j: u16) -> String {
    let held: Vec<&str> = [(UP, "up"), (DOWN, "down"), (LEFT, "left"), (RIGHT, "right"), (FIRE, "fire")]
        .iter()
        .filter(|(m, _)| j & m != 0)
        .map(|&(_, n)| n)
        .collect();
    if held.is_empty() {
        "none".into()
    } else {
        held.join(" ")
    }
}

/// The console's switches by name.
pub fn switches_text(s: u8) -> String {
    use super::input::{BW, LEFT_PRO, RESET, RIGHT_PRO, SELECT};
    let mut p = vec![];
    if s & RESET != 0 {
        p.push("RESET");
    }
    if s & SELECT != 0 {
        p.push("SELECT");
    }
    p.push(if s & BW != 0 { "B/W" } else { "colour" });
    p.push(if s & LEFT_PRO != 0 { "left A" } else { "left B" });
    p.push(if s & RIGHT_PRO != 0 { "right A" } else { "right B" });
    p.join(", ")
}

/// A read of the controllers, decoded, or None if `a` isn't one.
fn pad_text(a: BusOp, input: &Input) -> Option<String> {
    let v = a.value;
    let what = if a.kind == BusKind::Dummy { "dummy read" } else { "read" };
    match decode(a.addr) {
        Decoded::Tia(r) if matches!(r & 0x0F, 0x0C | 0x0D) => {
            let n = (r & 1) as usize;
            Some(format!(
                "INPT{} {what} = {v:02X}: fire {} (joystick {n} {})",
                4 + n,
                if v & 0x80 != 0 { "up" } else { "down" },
                joystick_text(input.joysticks >> (8 * n))
            ))
        }
        Decoded::Riot(r) if r & 4 == 0 && r & 1 == 0 => Some(if r & 2 == 0 {
            format!(
                "SWCHA {what} = {v:02X}: joystick 0 {}, joystick 1 {}",
                joystick_text(input.joysticks & 0xFF),
                joystick_text(input.joysticks >> 8)
            )
        } else {
            format!("SWCHB {what} = {v:02X}: {}", switches_text(input.switches))
        }),
        _ => None,
    }
}

/// The line's kind from VSYNC and VBLANK.
pub fn line_kind(vsync: bool, vblank: bool) -> &'static str {
    if vsync {
        "vsync"
    } else if vblank {
        "vblank"
    } else {
        "visible"
    }
}

/// Records the chips' lanes for the tick that ran at `cycle`. Nothing when the trace is off.
pub fn trace(trace: &mut Trace, cycle: u64, vcs: &Atari2600, b: &Before, h: &Happened) {
    if !trace.enabled {
        return;
    }
    let bus = &vcs.bus;
    let tia = &bus.tia;
    let kind = line_kind(b.vsync, b.vblank);
    let key = ((b.frame << 9 | b.line as u64) << 2) | (b.vsync as u64) << 1 | b.vblank as u64;
    trace.span(Lane::Line, cycle, kind, key, || {
        format!("line {} ({kind}), frame {}, from clock {}", b.line, b.frame, b.clock)
    });
    if h.collided() {
        trace.point(Lane::Tia, cycle, "collision", || {
            format!("collision {} at line {} clock {}", collision_names(&h.collisions).join(", "), tia.line, tia.hclock)
        });
    }
    if h.timer {
        trace.point(Lane::Riot, cycle, "underflow", || {
            format!("timer underflow: now counting every cycle (interval was {})", bus.riot.interval)
        });
    }
    let Some(a) = h.access else { return };
    let write = a.kind.is_write();
    if let Some(text) = (!write).then(|| pad_text(a, &bus.input)).flatten() {
        trace.point(Lane::Pad, cycle, "read", || text);
        return;
    }
    match decode(a.addr) {
        Decoded::Tia(r @ 0x15..=0x1A) if write => {
            trace.point(Lane::TiaAudio, cycle, "write", || audio_write_text(r, a.value, &tia.regs));
        }
        Decoded::Tia(r) if write => trace.point(Lane::Tia, cycle, "write", || tia_write_text(r, a.value, tia)),
        Decoded::Tia(r) if a.kind == BusKind::Read && r & 0x0F < 8 => trace.point(Lane::Tia, cycle, "read", || {
            let names = collision_names(&{
                let mut l = [0; 8];
                l[(r & 7) as usize] = a.value & 0xC0;
                l
            });
            let what = if names.is_empty() { "none".to_string() } else { names.join(", ") };
            format!("{} read = {:02X}: {what}", TIA_READ[(r & 0x0F) as usize], a.value)
        }),
        Decoded::Riot(_) if a.kind != BusKind::Fetch => {
            trace.point(Lane::Riot, cycle, if write { "write" } else { "read" }, || riot_text(a, &bus.riot));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atari2600::tests::rom;
    use crate::atari2600::tia::video::M0;
    use crate::{Machine, Point};

    #[test]
    fn ten_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(names, ["6502", "bus", "stall", "IRQ", "TIA", "line", "RIOT", "TIA audio", "Audio", "pad"]);
    }

    fn traced(code: &[u8], cycles: u64) -> (Atari2600, Trace) {
        let mut m = Atari2600::new(&rom(code)).unwrap();
        let mut t = Trace::on();
        for _ in 0..cycles {
            m.tick(&mut t);
        }
        (m, t)
    }

    fn points(t: &Trace, lane: Lane) -> Vec<&Point> {
        t.points.iter().filter(|p| p.lane == lane).collect()
    }

    fn texts(t: &Trace, lane: Lane) -> Vec<String> {
        points(t, lane).iter().map(|p| p.text.clone()).collect()
    }

    #[test]
    fn nothing_is_recorded_with_the_trace_off() {
        let mut m = Atari2600::new(&rom(&[0x85, 0x02, 0x4C, 0x00, 0xF0])).unwrap();
        let mut t = Trace::default();
        for _ in 0..20_000 {
            m.tick(&mut t);
        }
        assert!(t.runs.is_empty() && t.points.is_empty());
    }

    #[test]
    fn tia_writes_are_decoded() {
        // LDA #$3C; STA GRP0; LDA #$F0; STA HMP0; LDA #$05; STA NUSIZ0; STA WSYNC; STA RESP0;
        // STA WSYNC; STA HMOVE; LDA #$31; STA CTRLPF; JMP *
        let code = [
            0xA9, 0x3C, 0x85, 0x1B, 0xA9, 0xF0, 0x85, 0x20, 0xA9, 0x05, 0x85, 0x04, 0x85, 0x02, 0x85, 0x10, 0x85, 0x02,
            0x85, 0x2A, 0xA9, 0x31, 0x85, 0x0A, 0x4C, 0x18, 0xF0,
        ];
        let (_, t) = traced(&code, 400);
        let all = texts(&t, Lane::Tia);
        assert_eq!(all[0], "GRP0 = 3C: ..XXXX..");
        assert_eq!(all[1], "HMP0 = F0: 1 right");
        assert_eq!(all[2], "NUSIZ0 = 05: double size, missile 1 px");
        assert_eq!(all[3], "WSYNC the CPU waits for the line's end");
        // STA RESP0's write in the line's cycle 2 takes effect on clock 9, in HBLANK: drawn from
        // pixel 3 (the HBLANK reset), plus the double-size player's extra pixel
        assert_eq!(all[4], "RESP0 at clock 9: drawn from pixel 4");
        assert!(all[6].starts_with("HMOVE at clock 9: P0 1 right, P1 none"), "{}", all[6]);
        assert!(all[6].ends_with("HBLANK extended (comb)"), "{}", all[6]);
        assert_eq!(all[7], "CTRLPF = 31: reflected, ball 8 px");
    }

    #[test]
    fn lines_are_runs_split_by_vsync_and_vblank() {
        // LDA #2; STA VSYNC; STA WSYNC; STA WSYNC; LDA #0; STA VSYNC; LDA #2; STA VBLANK; STA WSYNC;
        // LDA #0; STA VBLANK; JMP *
        let code = [
            0xA9, 0x02, 0x85, 0x00, 0x85, 0x02, 0x85, 0x02, 0xA9, 0x00, 0x85, 0x00, 0xA9, 0x02, 0x85, 0x01, 0x85, 0x02,
            0xA9, 0x00, 0x85, 0x01, 0x4C, 0x16, 0xF0,
        ];
        let (m, t) = traced(&code, 76 * 6);
        let runs: Vec<(&str, &str)> =
            t.runs.iter().filter(|r| r.lane == Lane::Line).map(|r| (r.kind, r.text.as_str())).collect();
        assert_eq!(runs[0], ("visible", "line 0 (visible), frame 0, from clock 0"));
        assert_eq!(runs[1], ("vsync", "line 0 (vsync), frame 0, from clock 36"));
        assert_eq!(runs[2], ("vsync", "line 1 (vsync), frame 0, from clock 0"));
        assert!(runs.contains(&("vblank", "line 0 (vblank), frame 1, from clock 30")), "{runs:?}");
        assert_eq!(runs.last().unwrap().0, "visible");
        assert_eq!(m.bus.tia.frame_count, 1);
    }

    #[test]
    fn the_timer_its_underflow_and_the_ports() {
        // LDA #2; STA TIM8T; LDA INTIM; LDA SWCHA; LDA INPT4; STA SWACNT; JMP *
        let code = [
            0xA9, 0x02, 0x8D, 0x95, 0x02, 0xAD, 0x84, 0x02, 0xAD, 0x80, 0x02, 0xA5, 0x0C, 0x8D, 0x81, 0x02, 0x4C, 0x10,
            0xF0,
        ];
        let mut m = Atari2600::new(&rom(&code)).unwrap();
        m.input(0, (FIRE | LEFT) as u32);
        let mut t = Trace::on();
        for _ in 0..60 {
            m.tick(&mut t);
        }
        let riot = texts(&t, Lane::Riot);
        assert_eq!(riot[0], "TIM8T = 02: 2 × 8 cycles, flag cleared");
        assert_eq!(riot[1], "INTIM read = 01, timer flag cleared");
        assert_eq!(riot[2], "SWACNT = 0C", "the open bus left by INPT4's read");
        assert!(riot[3].starts_with("timer underflow"), "{riot:?}");
        let pad = texts(&t, Lane::Pad);
        assert_eq!(pad[0], "SWCHA read = BF: joystick 0 left fire, joystick 1 none");
        assert_eq!(pad[1], "INPT4 read = 0C: fire down (joystick 0 left fire)");
    }

    #[test]
    fn sound_writes_go_to_the_tia_audio_lane() {
        // LDA #12; STA AUDC0; LDA #15; STA AUDF0; LDA #8; STA AUDV1; JMP *
        let code = [0xA9, 0x0C, 0x85, 0x15, 0xA9, 0x0F, 0x85, 0x17, 0xA9, 0x08, 0x85, 0x1A, 0x4C, 0x0C, 0xF0];
        let (_, t) = traced(&code, 40);
        assert_eq!(
            texts(&t, Lane::TiaAudio),
            ["AUDC0 = 0C: div 6: pure tone, 5233.2 Hz", "AUDF0 = 0F: divide by 16, 327.1 Hz", "AUDV1 = 08: volume 8"]
        );
        assert!(texts(&t, Lane::Tia).is_empty());
    }

    #[test]
    fn a_collision_is_a_point_and_its_register_read_decoded() {
        let mut m = Atari2600::new(&rom(&[0x4C, 0x00, 0xF0])).unwrap();
        let b = Before::of(&m.bus);
        m.bus.tia.collisions[7] = 0x80;
        let h = Happened::of(&b, &m.cpu, &m.bus);
        assert!(h.collided());
        let mut t = Trace::on();
        trace(&mut t, 5, &m, &b, &h);
        let p = points(&t, Lane::Tia);
        assert_eq!((p[0].kind, p[0].text.as_str()), ("collision", "collision P0-P1 at line 0 clock 0"));
        // BIT CXPPMM with P0-P1 latched
        let (_, t) = {
            let mut m = Atari2600::new(&rom(&[0x24, 0x07, 0x4C, 0x02, 0xF0])).unwrap();
            m.bus.tia.collisions[7] = 0x80;
            let mut t = Trace::on();
            for _ in 0..12 {
                m.tick(&mut t);
            }
            (m, t)
        };
        assert_eq!(texts(&t, Lane::Tia), ["CXPPMM read = 87: P0-P1"]);
    }

    #[test]
    fn positions_follow_the_counters() {
        let mut t = Tia::new();
        // the beam in the picture at pixel 40, a player reset there: its count is 0, drawn at 45
        t.hblank = false;
        t.hclock = HBLANK_CLOCKS + 40;
        assert_eq!(position(&t, P0), 45);
        assert_eq!(position(&t, M0), 44);
        assert_eq!(position(&t, BL), 44);
        t.objects[P0].count = 50;
        assert_eq!(position(&t, P0), 155);
        // in HBLANK after an HMOVE, the count starts at pixel 8
        t.hblank = true;
        t.hclock = 10;
        t.hmove_latch = true;
        t.objects[P0].count = 0;
        assert_eq!(position(&t, P0), 13);
        assert_eq!(motion(0x70), 7);
        assert_eq!(motion(0x80), -8);
    }
}
