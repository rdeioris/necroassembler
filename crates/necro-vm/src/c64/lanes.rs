//! The C64's lanes, in display order: the 6502's four (`mos6502::debug`; `stall` names what holds
//! BA, "badline" or "sprite N"), then the chips':
//!
//! - `VIC-II`: a point per CPU write to the VIC-II's registers ($D000-$D3FF with the I/O in), and
//!   per read of those a read changes ($D019, the collisions; RASTER polled in a loop would crowd
//!   out the other points of a replayed window), decoded ("SCROLY = 1B: YSCROLL 3, 25 rows, display
//!   on, standard text, compare bit 8 0"), and a point when an interrupt latch sets (the raster
//!   compare, the sprite collisions).
//! - `VIC DMA`: **a run per stretch BA is held for one cause** (`Vic::stall`): a badline's c-accesses
//!   (BA low from cycle 12 to 54), or sprite n's s-accesses (from 3 cycles before its p-access).
//!   Where two sprites' windows overlap, BA goes to the sprite nearest its access, so a run of
//!   several sprites in a row is cut where the cause changes. The access of every half-cycle (c,
//!   g, p, s, refresh, idle) is in the state's `vic.access` at any cycle; a run per access would
//!   be two a cycle.
//! - `line`: a run per raster line (`visible`, or `vblank` outside `timing::VISIBLE_*`), its text
//!   the line, the frame, whether it starts as a badline and the border's flip-flops.
//! - `SID`: a point per CPU write to the SID ($D400-$D7FF), decoded (the voice's frequency in Hz,
//!   the waveform and gate, ADSR with the datasheet's times, the filter), and a `gate` point when a
//!   voice's gate goes on or off. Reads (OSC3 and ENV3 polled every frame or faster) aren't
//!   recorded; `sidreg:NN` still stops on them.
//! - `Audio`: drawn from the audio log, not the trace.
//! - `CIA 1`, `CIA 2`: a point per register write and per read with a side effect (the TOD's
//!   latch, the ICR; not a timer polled in a loop), decoded (the timers' control, the ICR, CIA 2's
//!   VIC bank), timer underflows, and the /IRQ line going low (CIA 1's is the CPU's IRQ, CIA 2's
//!   its NMI).
//! - `bank`: a point when the 6510's port changes LORAM, HIRAM or CHAREN, or CIA 2 the VIC-II's
//!   bank, with what the CPU then sees at $A000, $D000 and $E000 and the VIC-II's bank (the `bank`
//!   breakpoint's text).
//! - `pad`: CIA 1's port reads, with the joysticks and the keys down: how the program scans them.
//!
//! The texts are built only when the trace records; what the breakpoints need (`Happened`) is a few
//! compares, made only when the trace records or a chip breakpoint is set.

use super::bus::Area;
use super::cia::{Cia, Timer, CRA_SPMODE, CRA_TODIN, CRB_ALARM, CR_LOAD, CR_ONESHOT, CR_PBON, CR_START, CR_TOGGLE};
use super::keyboard::KEY_NAMES;
use super::sid::{voice, Sid, REG_NAMES as SID_REGS};
use super::timing::{VISIBLE_HEIGHT, VISIBLE_Y};
use super::vic::{Stall, Vic};
use super::{Bus, C64};
use crate::mos6502::{BusKind, BusOp, Mos6502};
use crate::{Lane, Trace};

/// The C64's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    vec![
        Lane::Mos6502,
        Lane::Bus,
        Lane::Stall,
        Lane::Irq,
        Lane::Vic,
        Lane::VicDma,
        Lane::Line,
        Lane::Sid,
        Lane::Audio,
        Lane::Cia1,
        Lane::Cia2,
        Lane::Bank,
        Lane::Pad,
    ]
}

/// The VIC-II's registers' names ("Mapping the Commodore 64", as the assembler predefines them).
pub const VIC_REGS: [&str; 47] = [
    "SP0X", "SP0Y", "SP1X", "SP1Y", "SP2X", "SP2Y", "SP3X", "SP3Y", "SP4X", "SP4Y", "SP5X", "SP5Y", "SP6X", "SP6Y",
    "SP7X", "SP7Y", "MSIGX", "SCROLY", "RASTER", "LPENX", "LPENY", "SPENA", "SCROLX", "YXPAND", "VMCSB", "VICIRQ",
    "IRQMSK", "SPBGPR", "SPMC", "XXPAND", "SPSPCL", "SPBGCL", "EXTCOL", "BGCOL0", "BGCOL1", "BGCOL2", "BGCOL3",
    "SPMC0", "SPMC1", "SP0COL", "SP1COL", "SP2COL", "SP3COL", "SP4COL", "SP5COL", "SP6COL", "SP7COL",
];

/// CIA 1's and CIA 2's registers' names.
pub const CIA_REGS: [[&str; 16]; 2] = [
    [
        "CIAPRA", "CIAPRB", "CIDDRA", "CIDDRB", "TIMALO", "TIMAHI", "TIMBLO", "TIMBHI", "TODTEN", "TODSEC", "TODMIN",
        "TODHRS", "CIASDR", "CIAICR", "CIACRA", "CIACRB",
    ],
    [
        "CI2PRA", "CI2PRB", "C2DDRA", "C2DDRB", "TI2ALO", "TI2AHI", "TI2BLO", "TI2BHI", "TO2TEN", "TO2SEC", "TO2MIN",
        "TO2HRS", "CI2SDR", "CI2ICR", "CI2CRA", "CI2CRB",
    ],
];

/// The 16 colours' names.
pub const COLOURS: [&str; 16] = [
    "black",
    "white",
    "red",
    "cyan",
    "purple",
    "green",
    "blue",
    "yellow",
    "orange",
    "brown",
    "light red",
    "dark grey",
    "grey",
    "light green",
    "light blue",
    "light grey",
];

/// The ICR's flags' names, bits 0-4.
pub const ICR_FLAGS: [&str; 5] = ["timer A", "timer B", "alarm", "serial", "FLAG"];

/// The VIC-II's interrupt latches' names, $D019 bits 0-3.
pub const VIC_IRQS: [&str; 4] = ["raster", "sprite-background", "sprite-sprite", "light pen"];

/// The attack times of the rate nibbles, in ms (the 6581's datasheet); decay and release take 3
/// times as long.
pub const ATTACK_MS: [u32; 16] = [2, 8, 16, 24, 38, 56, 68, 80, 100, 250, 500, 800, 1000, 3000, 5000, 8000];

/// What the lanes and breakpoints compare against, taken before the CPU's cycle.
#[derive(Clone, Copy, Debug)]
pub struct Before {
    /// The beam: the line and the cycle (1-63) the tick runs, and the frame.
    pub line: u16,
    pub cycle: u8,
    pub frame: u64,
    /// The last cycle's badline condition.
    pub badline: bool,
    /// The VIC-II's interrupt latches ($D019 bits 0-3).
    pub irq_latch: u8,
    /// CIA 1's and CIA 2's /IRQ.
    pub cia_irq: [bool; 2],
    /// The voices' gate bits, bits 0-2.
    pub gates: u8,
    /// The 6510 port's lines (LORAM, HIRAM, CHAREN) and the VIC-II's bank.
    pub lines: u8,
    pub vic_bank: u8,
}

/// The voices' gate bits, bits 0-2.
fn gates(sid: &Sid) -> u8 {
    (0..3).fold(0, |g, n| g | ((sid.voices[n].control & voice::GATE != 0) as u8) << n)
}

impl Before {
    /// What the bus is before the tick.
    pub fn of(bus: &Bus) -> Before {
        let vic = &bus.vic;
        Before {
            line: vic.line,
            cycle: vic.cycle,
            frame: vic.frame_count,
            badline: vic.badline,
            irq_latch: vic.irq_latch,
            cia_irq: [bus.cia1.irq, bus.cia2.irq],
            gates: gates(&bus.sid),
            lines: bus.port.lines(),
            vic_bank: bus.vic_bank(),
        }
    }
}

/// The chip an access to the I/O area reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// The VIC-II, its register (0-$3F).
    Vic(u8),
    /// The SID, its register (0-$1F).
    Sid(u8),
    /// The colour RAM.
    Colour,
    /// CIA 1 (0) or 2 (1), its register (0-15).
    Cia(u8, u8),
    /// I/O 1 and 2: nothing.
    Open,
}

/// The chip and register of the I/O area's address `a` ($D000-$DFFF).
pub fn chip(a: u16) -> Chip {
    match a & 0x0F00 {
        0x000..=0x300 => Chip::Vic(a as u8 & 0x3F),
        0x400..=0x700 => Chip::Sid(a as u8 & 0x1F),
        0x800..=0xB00 => Chip::Colour,
        0xC00 => Chip::Cia(0, a as u8 & 0x0F),
        0xD00 => Chip::Cia(1, a as u8 & 0x0F),
        _ => Chip::Open,
    }
}

/// What a tick did that a breakpoint can stop on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Happened {
    /// The CPU's access, if it made one (not on a stalled cycle), other than an opcode fetch.
    pub access: Option<BusOp>,
    /// The access reached the I/O chips ($D000-$DFFF with the I/O in).
    pub io: bool,
    /// The beam when the tick began: the line, its cycle (1-63), the frame.
    pub line: u16,
    pub cycle: u8,
    pub frame: u64,
    /// The badline condition became true.
    pub badline: bool,
    /// The VIC-II's interrupt latches that set.
    pub vic_irqs: u8,
    /// CIA 1's and CIA 2's /IRQ went low.
    pub cia_irq: [bool; 2],
    /// The timers that underflowed: [CIA][A, B].
    pub underflows: [[bool; 2]; 2],
    /// The voices whose gate went on and off, bits 0-2.
    pub gate_on: u8,
    pub gate_off: u8,
    /// The CPU's banking or the VIC-II's bank changed.
    pub bank: bool,
}

impl Happened {
    /// What the tick did: `b` taken before it, `cpu` and `bus` after.
    pub fn of(b: &Before, cpu: &Mos6502, bus: &Bus) -> Happened {
        let access = (!cpu.stalled && cpu.last.kind != BusKind::Fetch).then_some(cpu.last);
        let io = access.is_some_and(|a| (0xD000..=0xDFFF).contains(&a.addr)) && bus.banking()[1] == Area::Io;
        let g = gates(&bus.sid);
        let (c1, c2) = (&bus.cia1, &bus.cia2);
        Happened {
            access,
            io,
            line: b.line,
            cycle: b.cycle,
            frame: b.frame,
            badline: !b.badline && bus.vic.badline,
            vic_irqs: bus.vic.irq_latch & !b.irq_latch,
            cia_irq: [!b.cia_irq[0] && c1.irq, !b.cia_irq[1] && c2.irq],
            underflows: [[c1.ta.underflow, c1.tb.underflow], [c2.ta.underflow, c2.tb.underflow]],
            gate_on: g & !b.gates,
            gate_off: b.gates & !g,
            bank: b.lines != bus.port.lines() || b.vic_bank != bus.vic_bank(),
        }
    }

    /// The chip the CPU's access reached, if it reached one, with the access.
    pub fn chip(&self) -> Option<(Chip, BusOp)> {
        let a = self.access.filter(|_| self.io)?;
        Some((chip(a.addr), a))
    }
}

/// What the CPU sees in a switched area, by name.
pub fn area_name(a: Area) -> &'static str {
    match a {
        Area::Ram => "RAM",
        Area::Basic => "BASIC",
        Area::Kernal => "KERNAL",
        Area::Chargen => "CHARGEN",
        Area::Io => "I/O",
    }
}

/// The banking as the `bank` lane and breakpoint name it: what the CPU sees at $A000, $D000 and
/// $E000, and the VIC-II's bank.
pub fn bank_text(bus: &Bus) -> String {
    let [a, d, e] = bus.banking().map(area_name);
    format!("banking {a}, {d}, {e}; VIC bank {}", bus.vic_bank())
}

/// A raster line's kind: in the visible area (`timing::VISIBLE_*`) or in the vertical blank.
pub fn line_kind(line: u16) -> &'static str {
    if (VISIBLE_Y..VISIBLE_Y + VISIBLE_HEIGHT).contains(&(line as usize)) {
        "visible"
    } else {
        "vblank"
    }
}

fn on(v: bool) -> &'static str {
    if v {
        "on"
    } else {
        "off"
    }
}

/// The sprites of a mask: "0, 3, 7", or "none".
pub fn sprite_list(mask: u8) -> String {
    let n: Vec<String> = (0..8).filter(|n| mask >> n & 1 != 0).map(|n| n.to_string()).collect();
    if n.is_empty() {
        "none".into()
    } else {
        n.join(", ")
    }
}

/// The names of the bits set in `mask`, from `names`, joined; or "none".
pub fn flag_list(mask: u8, names: &[&str]) -> String {
    let on: Vec<&str> = names.iter().enumerate().filter(|(i, _)| mask >> i & 1 != 0).map(|(_, n)| *n).collect();
    if on.is_empty() {
        "none".into()
    } else {
        on.join(", ")
    }
}

/// The graphics mode of ECM, BMM and MCM (`vic::graphics::mode`).
pub fn mode_name(mode: u8) -> &'static str {
    [
        "standard text",
        "multicolour text",
        "standard bitmap",
        "multicolour bitmap",
        "ECM text",
        "invalid text",
        "invalid bitmap 1",
        "invalid bitmap 2",
    ][mode as usize & 7]
}

/// A VIC-II register written with `v`, decoded; `vic` is the chip after the write, `bank` its bank.
pub fn vic_write_text(reg: u8, v: u8, vic: &Vic, bank: u8) -> String {
    let r = reg as usize & 0x3F;
    let Some(name) = VIC_REGS.get(r) else { return format!("{:04X} = {v:02X}: unused", 0xD000 + r) };
    let n = r / 2;
    let what = match r {
        0x00..=0x0F if r & 1 == 0 => format!("sprite {n} X {:03X}", vic.sprite_x(n)),
        0x00..=0x0F => format!("sprite {n} Y {v:02X}"),
        0x10 => format!("X bit 8: sprites {}", sprite_list(v)),
        0x11 => format!(
            "YSCROLL {}, {} rows, display {}, {}, compare bit 8 {}",
            v & 7,
            if v & 8 != 0 { 25 } else { 24 },
            on(v & 0x10 != 0),
            mode_name(super::vic::graphics::mode(v, vic.regs[0x16])),
            v >> 7
        ),
        0x12 => format!("compare line {:03X}", vic.compare),
        0x15 => format!("sprites on: {}", sprite_list(v)),
        0x16 => format!(
            "XSCROLL {}, {} columns, {}",
            v & 7,
            if v & 8 != 0 { 40 } else { 38 },
            mode_name(super::vic::graphics::mode(vic.regs[0x11], v))
        ),
        0x17 => format!("Y expanded: sprites {}", sprite_list(v)),
        0x18 => {
            let base = bank as u16 * 0x4000;
            let screen = base + ((v as u16 >> 4) << 10);
            let bitmap = vic.regs[0x11] & 0x20 != 0;
            let (what, at) =
                if bitmap { ("bitmap", (v as u16 & 0x08) << 10) } else { ("characters", (v as u16 & 0x0E) << 10) };
            let rom = if bank & 1 == 0 && at & 0x3000 == 0x1000 { " (character ROM)" } else { "" };
            format!("screen {screen:04X}, {what} {:04X}{rom}", base + at)
        }
        0x19 => format!("acknowledge {}", flag_list(v & 15, &VIC_IRQS)),
        0x1A => format!("interrupts on: {}", flag_list(v & 15, &VIC_IRQS)),
        0x1B => format!("behind the graphics: sprites {}", sprite_list(v)),
        0x1C => format!("multicolour: sprites {}", sprite_list(v)),
        0x1D => format!("X expanded: sprites {}", sprite_list(v)),
        0x13 | 0x14 | 0x1E | 0x1F => "read-only: no effect".into(),
        0x20 => format!("border {}", COLOURS[v as usize & 15]),
        0x21..=0x24 => format!("background {} {}", r - 0x21, COLOURS[v as usize & 15]),
        0x25 | 0x26 => format!("sprite multicolour {} {}", r - 0x25, COLOURS[v as usize & 15]),
        _ => format!("sprite {} {}", r - 0x27, COLOURS[v as usize & 15]),
    };
    format!("{name} = {v:02X}: {what}")
}

/// A VIC-II register read, decoded: `v` what it gave.
pub fn vic_read_text(reg: u8, v: u8, word: &str) -> String {
    let r = reg as usize & 0x3F;
    let name = VIC_REGS.get(r).copied().unwrap_or("unused");
    let what = match r {
        0x19 => format!(": {}{}", flag_list(v & 15, &VIC_IRQS), if v & 0x80 != 0 { ", IRQ" } else { "" }),
        0x1E | 0x1F => format!(": sprites {}, cleared", sprite_list(v)),
        _ => String::new(),
    };
    format!("{name} {word} = {v:02X}{what}")
}

/// A rate nibble's time: the attack's, or 3 times it for the decay and release.
fn rate_ms(n: u8, attack: bool) -> String {
    let ms = ATTACK_MS[n as usize & 15] * if attack { 1 } else { 3 };
    if ms >= 1000 {
        format!("{} s", ms as f64 / 1000.0)
    } else {
        format!("{ms} ms")
    }
}

/// A SID register written with `v`, decoded; `sid` is the chip after the write.
pub fn sid_write_text(reg: u8, v: u8, sid: &Sid) -> String {
    let r = reg as usize & 0x1F;
    let Some(name) = SID_REGS.get(r) else { return format!("{:04X} = {v:02X}: unused", 0xD400 + r) };
    let what = if r < 0x15 {
        let n = r / 7;
        let s = sid.voice_state(n);
        let n = n + 1;
        match r % 7 {
            0 | 1 => format!("voice {n} frequency {:04X}, {:.1} Hz", s.freq, s.hz),
            2 | 3 => format!("voice {n} pulse width {:03X} ({:.1}%)", s.pw, s.pw as f64 * 100.0 / 4096.0),
            4 => {
                let mut t = format!("voice {n} {}, gate {}", s.waveform, on(s.gate));
                for (set, what) in [(s.sync, "sync"), (s.ring, "ring"), (s.test, "test")] {
                    if set {
                        t += ", ";
                        t += what;
                    }
                }
                t
            }
            5 => format!(
                "voice {n} attack {} ({}), decay {} ({})",
                v >> 4,
                rate_ms(v >> 4, true),
                v & 15,
                rate_ms(v & 15, false)
            ),
            _ => format!("voice {n} sustain {}, release {} ({})", v >> 4, v & 15, rate_ms(v & 15, false)),
        }
    } else {
        let f = sid.filter_state();
        match r {
            0x15 | 0x16 => format!("filter cutoff {:03X}, {:.0} Hz", f.fc, f.hz),
            0x17 => {
                let voices = flag_list(f.routing, &["voice 1", "voice 2", "voice 3", "external"]);
                format!("resonance {}, filtered: {voices}", f.resonance)
            }
            0x18 => {
                let off = if f.voice3_off { ", voice 3 off" } else { "" };
                format!("filter {}{off}, volume {}", f.mode, f.volume)
            }
            _ => "read-only: no effect".into(),
        }
    };
    format!("{name} = {v:02X}: {what}")
}

/// The TOD's registers as a time: "1:00:00.0 AM".
pub fn tod_text(t: [u8; 4]) -> String {
    let pm = if t[3] & 0x80 != 0 { "PM" } else { "AM" };
    format!("{:X}:{:02X}:{:02X}.{:X} {pm}", t[3] & 0x1F, t[2], t[1], t[0])
}

/// What timer B counts (CRB bits 5-6).
pub fn timer_b_input(cr: u8) -> &'static str {
    ["φ2", "CNT", "timer A", "timer A with CNT"][(cr >> 5 & 3) as usize]
}

/// A control register decoded: timer A's (`b` false) or B's.
pub fn control_text(cr: u8, b: bool) -> String {
    let mut t = format!(
        "{}, {}",
        if cr & CR_START != 0 { "started" } else { "stopped" },
        if cr & CR_ONESHOT != 0 { "one-shot" } else { "continuous" }
    );
    let extra: [(bool, &str); 5] = [
        (cr & CR_LOAD != 0, "load"),
        (cr & CR_PBON != 0, if cr & CR_TOGGLE != 0 { "PB toggles" } else { "PB pulses" }),
        (!b && cr & CRA_SPMODE != 0, "serial out"),
        (!b && cr & CRA_TODIN != 0, "TOD 50 Hz"),
        (b && cr & CRB_ALARM != 0, "TOD writes the alarm"),
    ];
    for (set, what) in extra {
        if set {
            t += ", ";
            t += what;
        }
    }
    if b {
        t += ", counts ";
        t += timer_b_input(cr);
    } else if cr & 0x20 != 0 {
        t += ", counts CNT";
    }
    t
}

/// A CIA's register `reg` written with `v`, decoded: `n` is the CIA (0, 1), `bus` the machine after
/// the write.
pub fn cia_write_text(n: usize, reg: u8, v: u8, bus: &Bus) -> String {
    let c = if n == 0 { &bus.cia1 } else { &bus.cia2 };
    let r = reg as usize & 15;
    let timer = |t: &Timer, which: &str| format!("timer {which} latch {:04X}", t.latch);
    let what = match r {
        0 if n == 1 => {
            let bank = bus.vic_bank();
            format!("VIC bank {bank} ({:04X}-{:04X})", bank as u32 * 0x4000, bank as u32 * 0x4000 + 0x3FFF)
        }
        0 => format!("keyboard columns driven low: {:08b}", !c.pa_out()),
        1 => format!("port B {:08b}", c.pb_out()),
        2 | 3 => format!("outputs {v:08b}"),
        4 | 5 => timer(&c.ta, "A"),
        6 | 7 => timer(&c.tb, "B"),
        8..=11 if c.tb.cr & CRB_ALARM != 0 => format!("alarm {}", tod_text(c.alarm)),
        8..=11 => format!("TOD {}{}", tod_text(c.tod), if c.tod_running { "" } else { ", stopped" }),
        12 => format!("serial data {v:02X}"),
        13 => format!("interrupts on: {}", flag_list(c.mask, &ICR_FLAGS)),
        14 => format!("timer A {}", control_text(v, false)),
        _ => format!("timer B {}", control_text(v, true)),
    };
    format!("{} = {v:02X}: {what}", CIA_REGS[n][r])
}

/// A CIA's register read, decoded.
pub fn cia_read_text(n: usize, reg: u8, v: u8, word: &str) -> String {
    let r = reg as usize & 15;
    let what = match r {
        13 => format!(": {}{}, cleared", flag_list(v & 0x1F, &ICR_FLAGS), if v & 0x80 != 0 { ", IRQ" } else { "" }),
        _ => String::new(),
    };
    format!("{} {word} = {v:02X}{what}", CIA_REGS[n][r])
}

/// A joystick's bits (0 up, 1 down, 2 left, 3 right, 4 fire) as words, or "centred".
pub fn joystick_text(bits: u8) -> String {
    let t = flag_list(bits & 0x1F, &["up", "down", "left", "right", "fire"]);
    if t == "none" {
        "centred".into()
    } else {
        t
    }
}

/// The keys down, by name.
pub fn keys_down(bus: &Bus) -> Vec<&'static str> {
    (0..64u8).filter(|&k| bus.keyboard.is_down(k)).map(|k| KEY_NAMES[k as usize]).collect()
}

/// A CIA 1 port read, with what the joysticks and the keys do to it.
fn pad_text(reg: u8, v: u8, bus: &Bus) -> String {
    let keys = keys_down(bus);
    let keys = if keys.is_empty() { "no key".into() } else { keys.join(", ") };
    // joystick 2 is on port A, joystick 1 on port B (`Keyboard::joystick` is [1, 2])
    let (name, stick) = if reg & 1 == 0 { ("CIAPRA", 1) } else { ("CIAPRB", 0) };
    format!("{name} read = {v:02X}: joystick {} {}; {keys}", stick + 1, joystick_text(bus.keyboard.joystick[stick]))
}

fn access_word(a: &BusOp) -> &'static str {
    match a.kind {
        BusKind::Dummy => "dummy read",
        BusKind::DummyWrite => "dummy write",
        k if k.is_write() => "write",
        _ => "read",
    }
}

/// What a fetch window of the VIC-II is: a badline's, or sprite n's.
fn window(vic: &Vic) -> Option<(&'static str, u64)> {
    match vic.stall {
        Stall::None => None,
        Stall::Badline => Some(("badline", 8)),
        Stall::Sprite(n) => Some(("sprite", n as u64)),
    }
}

/// Records the chips' lanes for the tick that ran at `cycle`. Nothing when the trace is off.
pub fn trace(trace: &mut Trace, cycle: u64, m: &C64, b: &Before, h: &Happened) {
    if !trace.enabled {
        return;
    }
    let bus = &m.bus;
    let vic = &bus.vic;
    let kind = line_kind(b.line);
    trace.span(Lane::Line, cycle, kind, b.frame << 9 | b.line as u64, || {
        let bl = if vic.badline { ", badline" } else { "" };
        let (main, vertical) = (vic.border.main, vic.border.vertical);
        format!(
            "line {:03X} ({kind}), frame {}{bl}, border: main {}, vertical {}",
            b.line,
            b.frame,
            on(main),
            on(vertical)
        )
    });
    if let Some((kind, key)) = window(vic) {
        trace.span(Lane::VicDma, cycle, kind, key, || match vic.stall {
            Stall::Sprite(n) => {
                let s = &vic.sprites[n as usize];
                format!("sprite {n} DMA, line {:03X} from cycle {}: MC {}", b.line, b.cycle, s.mc)
            }
            _ => format!("badline {:03X} from cycle {}: VCBASE {:03X}", b.line, b.cycle, vic.vcbase),
        });
    }
    if let Some((chip, a)) = h.chip() {
        let word = access_word(&a);
        let write = a.kind.is_write();
        let rw = if write { "write" } else { "read" };
        match chip {
            // a read without a side effect (RASTER, a timer polled in a loop) would be a point
            // every few cycles, crowding the others out of a replayed window: not recorded
            Chip::Vic(r) if !write && !matches!(r, 0x19 | 0x1E | 0x1F) => {}
            Chip::Cia(_, r) if !write && !matches!(r, 0 | 1 | 8 | 11 | 13) => {}
            Chip::Vic(r) => trace.point(Lane::Vic, cycle, rw, || {
                if write {
                    vic_write_text(r, a.value, vic, bus.vic_bank())
                } else {
                    vic_read_text(r, a.value, word)
                }
            }),
            Chip::Sid(_) if !write => {}
            Chip::Sid(r) => trace.point(Lane::Sid, cycle, rw, || sid_write_text(r, a.value, &bus.sid)),
            Chip::Cia(0, r @ (0 | 1)) if !write => trace.point(Lane::Pad, cycle, rw, || pad_text(r, a.value, bus)),
            Chip::Cia(n, r) => trace.point(if n == 0 { Lane::Cia1 } else { Lane::Cia2 }, cycle, rw, || {
                if write {
                    cia_write_text(n as usize, r, a.value, bus)
                } else {
                    cia_read_text(n as usize, r, a.value, word)
                }
            }),
            Chip::Colour | Chip::Open => {}
        }
    }
    if h.bank {
        trace.point(Lane::Bank, cycle, "bank", || bank_text(bus));
    }
    for i in 0..4 {
        if h.vic_irqs >> i & 1 != 0 {
            let enabled = if vic.regs[0x1A] >> i & 1 != 0 { "IRQ" } else { "masked" };
            let kind = if i == 0 { "raster" } else { "collision" };
            trace.point(Lane::Vic, cycle, kind, || match i {
                0 => format!("raster interrupt, line {:03X} ({enabled})", vic.compare),
                1 => format!("sprite-background collision: sprites {} ({enabled})", sprite_list(vic.md_collision)),
                2 => format!("sprite-sprite collision: sprites {} ({enabled})", sprite_list(vic.mm_collision)),
                _ => format!("light pen ({enabled})"),
            });
        }
    }
    for v in 0..3 {
        if (h.gate_on | h.gate_off) >> v & 1 != 0 {
            trace.point(Lane::Sid, cycle, "gate", || {
                let s = bus.sid.voice_state(v);
                let what = if s.gate { "attack" } else { "release" };
                format!("voice {} gate {}: {what} from level {}", v + 1, on(s.gate), s.level)
            });
        }
    }
    for (n, lane) in [(0, Lane::Cia1), (1, Lane::Cia2)] {
        let c: &Cia = if n == 0 { &bus.cia1 } else { &bus.cia2 };
        for (t, timer) in [(0, &c.ta), (1, &c.tb)] {
            if h.underflows[n][t] {
                trace.point(lane, cycle, "underflow", || {
                    let stop = if timer.cr & CR_START == 0 { ", stopped (one-shot)" } else { "" };
                    format!("timer {} underflow, reloaded {:04X}{stop}", ["A", "B"][t], timer.latch)
                });
            }
        }
        if h.cia_irq[n] {
            let line = if n == 0 { "IRQ" } else { "NMI" };
            trace.point(lane, cycle, "irq", || format!("{line}: {}", flag_list(c.icr & c.mask, &ICR_FLAGS)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::c64::tests::{prg, to_program};
    use crate::c64::Roms;
    use crate::{Machine, Point};

    #[test]
    fn thirteen_lanes_with_distinct_names() {
        let names: Vec<String> = lanes().iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "6502", "bus", "stall", "IRQ", "VIC-II", "VIC DMA", "line", "SID", "Audio", "CIA 1", "CIA 2", "bank",
                "pad"
            ]
        );
    }

    /// Runs `code` from the program's start for `cycles`, tracing.
    fn traced(code: &[u8], cycles: u64) -> (C64, Trace) {
        let mut m = C64::new(&prg(code), Roms::default()).unwrap();
        to_program(&mut m);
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
        let mut m = C64::new(&prg(&[0xEE, 0x20, 0xD0, 0x4C, 0x00, 0xC0]), Roms::default()).unwrap();
        let mut t = Trace::default();
        for _ in 0..40_000 {
            m.tick(&mut t);
        }
        assert!(t.runs.is_empty() && t.points.is_empty());
    }

    #[test]
    fn vic_writes_are_decoded() {
        // LDA #$1B; STA $D011; LDA #$14; STA $D018; LDA #$06; STA $D020; LDA #$81; STA $D015;
        // LDA $D012; JMP *
        let code = [
            0xA9, 0x1B, 0x8D, 0x11, 0xD0, 0xA9, 0x14, 0x8D, 0x18, 0xD0, 0xA9, 0x06, 0x8D, 0x20, 0xD0, 0xA9, 0x81, 0x8D,
            0x15, 0xD0, 0xAD, 0x12, 0xD0, 0x4C, 0x17, 0xC0,
        ];
        let (_, t) = traced(&code, 60);
        let v = texts(&t, Lane::Vic);
        assert_eq!(v[0], "SCROLY = 1B: YSCROLL 3, 25 rows, display on, standard text, compare bit 8 0");
        assert_eq!(v[1], "VMCSB = 14: screen 0400, characters 1000 (character ROM)");
        assert_eq!(v[2], "EXTCOL = 06: border blue");
        assert_eq!(v[3], "SPENA = 81: sprites on: 0, 7");
        assert_eq!(v.len(), 4, "RASTER's read is left out");
    }

    #[test]
    fn sid_writes_and_gates_are_decoded() {
        // LDA #$1C; STA $D401; LDA #$09; STA $D405; LDA #$41; STA $D404; LDA #$1F; STA $D418;
        // LDA #$40; STA $D404; JMP *
        let code = [
            0xA9, 0x1C, 0x8D, 0x01, 0xD4, 0xA9, 0x09, 0x8D, 0x05, 0xD4, 0xA9, 0x41, 0x8D, 0x04, 0xD4, 0xA9, 0x1F, 0x8D,
            0x18, 0xD4, 0xA9, 0x40, 0x8D, 0x04, 0xD4, 0x4C, 0x19, 0xC0,
        ];
        let (_, t) = traced(&code, 60);
        let s = texts(&t, Lane::Sid);
        assert_eq!(s[0], "FREHI1 = 1C: voice 1 frequency 1C00, 420.9 Hz");
        assert_eq!(s[1], "ATDCY1 = 09: voice 1 attack 0 (2 ms), decay 9 (750 ms)");
        assert_eq!(s[2], "VCREG1 = 41: voice 1 pulse, gate on");
        assert_eq!(s[3], "voice 1 gate on: attack from level 0");
        assert_eq!(s[4], "SIGVOL = 1F: filter LP, volume 15");
        assert_eq!(s[5], "VCREG1 = 40: voice 1 pulse, gate off");
        assert!(s[6].starts_with("voice 1 gate off: release from level "), "{}", s[6]);
        assert_eq!(points(&t, Lane::Sid).iter().filter(|p| p.kind == "gate").count(), 2);
    }

    #[test]
    fn cia_timers_and_interrupts() {
        // SEI; LDA #$7F; STA $DC0D (no CIA 1 IRQ); LDA #$20; STA $DD04; LDA #0; STA $DD05; LDA #$81;
        // STA $DD0D; LDA #$19; STA $DD0E (one-shot, loaded, started); JMP *
        let code = [
            0x78, 0xA9, 0x7F, 0x8D, 0x0D, 0xDC, 0xA9, 0x20, 0x8D, 0x04, 0xDD, 0xA9, 0x00, 0x8D, 0x05, 0xDD, 0xA9, 0x81,
            0x8D, 0x0D, 0xDD, 0xA9, 0x19, 0x8D, 0x0E, 0xDD, 0x4C, 0x1A, 0xC0,
        ];
        let (_, t) = traced(&code, 200);
        assert_eq!(texts(&t, Lane::Cia1), ["CIAICR = 7F: interrupts on: none"]);
        let c2 = texts(&t, Lane::Cia2);
        assert_eq!(c2[0], "TI2ALO = 20: timer A latch FF20");
        assert_eq!(c2[1], "TI2AHI = 00: timer A latch 0020");
        assert_eq!(c2[2], "CI2ICR = 81: interrupts on: timer A");
        assert_eq!(c2[3], "CI2CRA = 19: timer A started, one-shot, load");
        assert_eq!(c2[4], "timer A underflow, reloaded 0020, stopped (one-shot)");
        assert_eq!(c2[5], "NMI: timer A");
        // the NMI handler reads CI2ICR (the stub's default handler acknowledges it)
        assert!(c2[6].starts_with("CI2ICR read = 81: timer A, IRQ, cleared"), "{}", c2[6]);
    }

    #[test]
    fn the_keyboard_and_joysticks_on_the_pad_lane() {
        // LDA #$FD; STA $DC00; LDA $DC01; JMP *
        let code = [0xA9, 0xFD, 0x8D, 0x00, 0xDC, 0xAD, 0x01, 0xDC, 0x4C, 0x08, 0xC0];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        m.input(1, 10 | crate::c64::keyboard::KEY_DOWN); // A: column 1, row 2
        m.input(2, 0x11); // joystick 1 up and fire
        let mut t = Trace::on();
        for _ in 0..20 {
            m.tick(&mut t);
        }
        assert_eq!(texts(&t, Lane::Cia1), ["CIAPRA = FD: keyboard columns driven low: 00000010"]);
        // row 2 by the key, rows 0 and 4 by the joystick
        assert_eq!(texts(&t, Lane::Pad), ["CIAPRB read = EA: joystick 1 up, fire; A"]);
    }

    #[test]
    fn badlines_and_sprites_are_dma_windows_and_lines_are_runs() {
        // SEI; sprite 0 on at Y $80; JMP *
        let code = [0x78, 0xA9, 0x80, 0x8D, 0x01, 0xD0, 0xA9, 0x01, 0x8D, 0x15, 0xD0, 0x4C, 0x0B, 0xC0];
        let (_, t) = traced(&code, 63 * 312);
        let runs = |lane| -> Vec<(u64, u64, &str, String)> {
            t.runs.iter().filter(|r| r.lane == lane).map(|r| (r.from, r.to, r.kind, r.text.clone())).collect()
        };
        let dma = runs(Lane::VicDma);
        let badlines: Vec<_> = dma.iter().filter(|r| r.2 == "badline").collect();
        assert_eq!(badlines.len(), 25, "the 25 character rows");
        assert!(badlines.iter().all(|r| r.1 - r.0 == 42), "cycles 12-54: {badlines:?}");
        assert!(badlines.iter().any(|r| r.3 == "badline 033 from cycle 12: VCBASE 000"), "{badlines:?}");
        let sprites: Vec<_> = dma.iter().filter(|r| r.2 == "sprite").collect();
        assert_eq!(sprites.len(), 21, "21 lines of sprite 0");
        assert!(sprites.iter().all(|r| r.1 - r.0 == 4 && r.3.starts_with("sprite 0 DMA, line ")), "{sprites:?}");
        let lines = runs(Lane::Line);
        assert!((312..=313).contains(&lines.len()));
        assert!(lines.iter().all(|r| r.1 - r.0 <= 62));
        assert!(lines.iter().any(|r| r.3.starts_with("line 033 (visible), frame ") && r.3.contains(", badline, ")));
        assert!(lines.iter().any(|r| r.2 == "vblank" && r.3.ends_with("border: main on, vertical on")));
    }

    #[test]
    fn bank_changes_are_points() {
        // LDA #$35; STA $01 (BASIC and KERNAL out); LDA #$02; STA $DD00 (VIC bank 1); STA $01 again; JMP *
        let code = [0xA9, 0x35, 0x85, 0x01, 0xA9, 0x02, 0x8D, 0x00, 0xDD, 0xA9, 0x35, 0x85, 0x01, 0x4C, 0x0D, 0xC0];
        let (_, t) = traced(&code, 60);
        assert_eq!(texts(&t, Lane::Bank), ["banking RAM, I/O, RAM; VIC bank 0", "banking RAM, I/O, RAM; VIC bank 1"]);
    }

    #[test]
    fn the_raster_interrupt_is_a_point() {
        // SEI; LDA #$80; STA $D012; LDA #$1B; STA $D011; JMP *
        let code = [0x78, 0xA9, 0x80, 0x8D, 0x12, 0xD0, 0xA9, 0x1B, 0x8D, 0x11, 0xD0, 0x4C, 0x0B, 0xC0];
        let (_, t) = traced(&code, 63 * 312);
        let raster: Vec<&Point> = points(&t, Lane::Vic).into_iter().filter(|p| p.kind == "raster").collect();
        assert_eq!(raster.len(), 1);
        assert_eq!(raster[0].text, "raster interrupt, line 080 (masked)");
    }
}
