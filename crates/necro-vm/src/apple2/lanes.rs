//! The Apple II's lanes, in display order: the 6502's four (`mos6502::debug`; with no card in a
//! slot, `IRQ` shows only RESET and BRK, and nothing holds RDY), then the soft switches, the line,
//! the speaker, the sound and the keyboard.
//!
//! - `switches`: a point per CPU access to a soft switch other than the speaker's and the
//!   keyboard's, decoded ("TXTCLR read: graphics", "HISCR write: page 2", "SETAN0 read:
//!   annunciator 0 on"), with the floating byte a read gave.
//! - `line`: a run per line of the scanner, `visible` or `vblank`, its text the line (0-191 the
//!   picture, 192-261 vertical blanking), the frame and the scanner's vertical count.
//! - `speaker`: a point per toggle, with the cone's side and the cycles since the last one (half a
//!   period of the tone).
//! - `Audio`: drawn from the audio log, not the trace.
//! - `pad`: a point per access to the keyboard: KBD's reads (the key, the strobe) and KBDSTRB.
//!
//! The texts are built only when the trace records; what the breakpoints need (`Happened`) is a few
//! compares, made only when the trace records or a chip breakpoint is set.

use super::keyboard::key_text;
use super::{Apple2, Bus};
use crate::mos6502::{BusKind, BusOp, Mos6502};
use crate::{Lane, Trace};

/// The Apple II's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::Mos6502,
        Lane::Bus,
        Lane::Stall,
        Lane::Irq,
        Lane::Switches,
        Lane::Line,
        Lane::Speaker,
        Lane::Audio,
        Lane::Pad,
    ]
}

/// What the lanes and breakpoints compare against, taken before the CPU's cycle.
#[derive(Clone, Copy, Debug)]
pub struct Before {
    pub line: u16,
    pub hpos: u8,
    pub v: u16,
    pub frame: u64,
    pub toggles: u32,
    pub last_toggle: Option<u64>,
    pub strobe: bool,
}

impl Before {
    pub fn of(bus: &Bus) -> Before {
        Before {
            line: bus.video.line(),
            hpos: bus.video.hpos(),
            v: bus.video.v,
            frame: bus.video.frame_count,
            toggles: bus.speaker.toggles,
            last_toggle: bus.speaker.last_toggle,
            strobe: bus.keyboard.strobe,
        }
    }
}

/// What a tick did that a breakpoint can stop on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Happened {
    /// The CPU's bus access, if it made one.
    pub access: Option<BusOp>,
    /// The speaker toggled.
    pub toggled: bool,
    /// A frame's picture was completed.
    pub frame: bool,
    /// The scanner's line and cycle in it when the tick began (the speaker's toggle is on them).
    pub line: u16,
    pub hpos: u8,
}

impl Happened {
    pub fn of(b: &Before, cpu: &Mos6502, bus: &Bus) -> Happened {
        Happened {
            access: (!cpu.stalled).then_some(cpu.last),
            // a toggle in a cycle that ends a frame resets the count: the last toggle's cycle tells
            toggled: bus.speaker.last_toggle != b.last_toggle,
            frame: bus.video.frame_count != b.frame,
            line: b.line,
            hpos: b.hpos,
        }
    }

    /// The soft switch the CPU accessed ($C000-$C07F, as `canonical` names it), if it did.
    pub fn switch(&self) -> Option<u16> {
        let a = self.access.filter(|a| a.kind != BusKind::Fetch)?;
        (0xC000..=0xC07F).contains(&a.addr).then(|| canonical(a.addr))
    }
}

/// The address a soft switch is known by: the first of its mirrors. $C000-$C04F and $C070-$C07F
/// decode A4-A7 only (16 addresses each), $C060-$C06F A0-A2 (8 inputs, twice), $C050-$C05F A0-A3.
pub fn canonical(a: u16) -> u16 {
    match a & 0xF0 {
        0x50 => a,
        0x60 => a & 0xFFF7,
        _ => a & 0xFFF0,
    }
}

/// A soft switch's name, by its canonical address.
pub fn switch_name(a: u16) -> &'static str {
    const SWITCHES: [&str; 16] = [
        "TXTCLR", "TXTSET", "MIXCLR", "MIXSET", "LOWSCR", "HISCR", "LORES", "HIRES", "CLRAN0", "SETAN0", "CLRAN1",
        "SETAN1", "CLRAN2", "SETAN2", "CLRAN3", "SETAN3",
    ];
    const INPUTS: [&str; 8] = ["TAPEIN", "BUTN0", "BUTN1", "BUTN2", "PADDL0", "PADDL1", "PADDL2", "PADDL3"];
    match a & 0xF0 {
        0x00 => "KBD",
        0x10 => "KBDSTRB",
        0x20 => "TAPEOUT",
        0x30 => "SPKR",
        0x40 => "STROBE",
        0x50 => SWITCHES[(a & 15) as usize],
        0x60 => INPUTS[(a & 7) as usize],
        0x70 => "PTRIG",
        _ => "slot I/O",
    }
}

/// What an access to the switch `a` (canonical) does; `ptrig` is whether PTRIG has been accessed
/// (`Bus::ptrig`), this access included.
pub fn switch_effect(a: u16, ptrig: bool) -> String {
    let n = (a & 15) as u8;
    match a & 0xF0 {
        0x20 => "cassette output toggled".into(),
        0x40 => "game port strobe".into(),
        0x50 => match n >> 1 {
            0 => ["graphics", "text"][(n & 1) as usize].into(),
            1 => ["full screen", "mixed (4 text rows)"][(n & 1) as usize].into(),
            2 => ["page 1", "page 2"][(n & 1) as usize].into(),
            3 => ["lo-res", "hi-res"][(n & 1) as usize].into(),
            an => format!("annunciator {} {}", an - 4, ["off", "on"][(n & 1) as usize]),
        },
        0x60 if n & 4 == 0 => "input: not pressed (bit 7 clear)".into(),
        0x60 if ptrig => "paddle timer running, no paddle: it never runs out (bit 7 set)".into(),
        0x60 => "paddle timer not started (bit 7 clear)".into(),
        0x70 => "paddle timers started, no paddles: they never run out".into(),
        _ => String::new(),
    }
}

fn access_word(a: &BusOp) -> &'static str {
    match a.kind {
        BusKind::Dummy => "dummy read",
        BusKind::DummyWrite => "dummy write",
        k if k.is_write() => "write",
        _ => "read",
    }
}

/// Records the chips' lanes for the tick that ran at `cycle`. Nothing when the trace is off.
pub fn trace(trace: &mut Trace, cycle: u64, m: &Apple2, b: &Before, h: &Happened) {
    if !trace.enabled {
        return;
    }
    let bus = &m.bus;
    let visible = b.line < 192;
    let kind = if visible { "visible" } else { "vblank" };
    trace.span(Lane::Line, cycle, kind, b.frame << 9 | b.line as u64, || {
        format!("line {} ({kind}), frame {}, scanner V {:03X}", b.line, b.frame, b.v)
    });
    if h.toggled {
        trace.point(Lane::Speaker, cycle, "toggle", || {
            let side = if bus.speaker.level { "high" } else { "low" };
            match b.last_toggle {
                Some(last) => format!("speaker {side}, {} cycles after the last toggle", cycle - last),
                None => format!("speaker {side}, the first toggle"),
            }
        });
    }
    let (Some(s), Some(a)) = (h.switch(), h.access) else { return };
    let word = access_word(&a);
    let rw = if a.kind.is_write() { "write" } else { "read" };
    match s {
        0xC000 => trace.point(Lane::Pad, cycle, rw, || {
            if a.kind.is_write() {
                return format!("KBD {word}: no effect");
            }
            let what = if a.value & 0x80 != 0 { "a new key" } else { "no new key, last" };
            format!("KBD {word} = {:02X}: {what} {}", a.value, key_text(a.value))
        }),
        0xC010 => trace.point(Lane::Pad, cycle, rw, || {
            let was = if b.strobe {
                format!("strobe cleared ({} taken)", key_text(bus.keyboard.code))
            } else {
                "strobe already clear".into()
            };
            format!("KBDSTRB {word}: {was}")
        }),
        0xC030 => {}
        _ => trace.point(Lane::Switches, cycle, rw, || {
            let value = if a.kind.is_write() { String::new() } else { format!(" = {:02X} (floating)", a.value) };
            format!("{} {word}{value}: {}", switch_name(s), switch_effect(s, bus.ptrig))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apple2::tests::{bin, STUB_CYCLES};
    use crate::{Machine, Point};

    #[test]
    fn nine_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(names, ["6502", "bus", "stall", "IRQ", "switches", "line", "speaker", "Audio", "pad"]);
    }

    fn traced(code: &[u8], cycles: u64, key: Option<u8>) -> Trace {
        let mut m = Apple2::new(&bin(code), None, None).unwrap();
        let mut t = Trace::default();
        for _ in 0..STUB_CYCLES {
            m.tick(&mut t);
        }
        if let Some(k) = key {
            m.input(0, k as u32);
        }
        let mut t = Trace::on();
        for _ in 0..cycles {
            m.tick(&mut t);
        }
        t
    }

    fn points(t: &Trace, lane: Lane) -> Vec<&Point> {
        t.points.iter().filter(|p| p.lane == lane).collect()
    }

    fn texts(t: &Trace, lane: Lane) -> Vec<String> {
        points(t, lane).iter().map(|p| p.text.clone()).collect()
    }

    #[test]
    fn switch_accesses_are_decoded() {
        // BIT TXTCLR; STA HIRES; LDA SETAN2; BIT BUTN0; BIT PTRIG; BIT $C0E8; JMP *
        let mut code = vec![0x2C, 0x50, 0xC0, 0x8D, 0x57, 0xC0, 0xAD, 0x5D, 0xC0, 0x2C, 0x69, 0xC0];
        code.extend([0x2C, 0x7F, 0xC0, 0x2C, 0xE8, 0xC0, 0x4C, 0x15, 0x08]);
        let t = traced(&code, 40, None);
        let s = texts(&t, Lane::Switches);
        assert_eq!(s.len(), 5, "{s:?}");
        assert!(s[0].starts_with("TXTCLR read = ") && s[0].ends_with(" (floating): graphics"), "{}", s[0]);
        assert_eq!(s[1], "HIRES write: hi-res");
        assert!(s[2].starts_with("SETAN2 read = ") && s[2].ends_with("annunciator 2 on"), "{}", s[2]);
        assert!(s[3].starts_with("BUTN0 read = "), "{}: $C069 is BUTN0's mirror", s[3]);
        assert!(s[4].starts_with("PTRIG read") && s[4].ends_with("they never run out"), "{}", s[4]);
        assert_eq!(canonical(0xC03F), 0xC030);
        assert_eq!(canonical(0xC06D), 0xC065);
    }

    #[test]
    fn the_keyboard_and_the_speaker() {
        // LDA KBD; BIT KBDSTRB; BIT SPKR; LDX #20; loop: DEX; BNE loop; BIT SPKR; JMP *
        let code =
            [0xAD, 0x00, 0xC0, 0x2C, 0x10, 0xC0, 0x2C, 0x30, 0xC0, 0xA2, 0x14, 0xCA, 0xD0, 0xFD, 0x2C, 0x30, 0xC0];
        let mut code = code.to_vec();
        code.extend([0x4C, 0x14, 0x08]);
        let t = traced(&code, 200, Some(b'A'));
        assert_eq!(texts(&t, Lane::Pad), ["KBD read = C1: a new key 'A'", "KBDSTRB read: strobe cleared ('A' taken)"]);
        let sp = texts(&t, Lane::Speaker);
        // the 20 loops: 19 × 5 + 4, then BIT's 4 cycles, LDX's 2
        assert_eq!(sp, ["speaker high, the first toggle", "speaker low, 105 cycles after the last toggle"]);
        assert!(texts(&t, Lane::Switches).is_empty());
    }

    #[test]
    fn a_run_per_line() {
        let t = traced(&[0x4C, 0x03, 0x08], 65 * 3, None);
        let runs: Vec<(u64, u64, &str)> =
            t.runs.iter().filter(|r| r.lane == Lane::Line).map(|r| (r.from, r.to, r.text.as_str())).collect();
        // the stub's cycles from the scanner's start (line 192's long cycle)
        let (line, into) = ((192 + STUB_CYCLES / 65) % 262, STUB_CYCLES % 65);
        assert_eq!(runs.len(), if into == 0 { 3 } else { 4 });
        assert_eq!(runs[1].0, STUB_CYCLES + 65 - into);
        let kind = if line < 192 { "visible" } else { "vblank" };
        let v = if line < 256 { 0x100 + line } else { 0xFA + line - 256 };
        assert_eq!(runs[0].2, format!("line {line} ({kind}), frame 0, scanner V {v:03X}"));
    }
}
