//! The Amiga's state at the cursor as JSON, for the debugger's panels: the 68000 (registers, SR
//! and its flags by name, IRD and IRC, the instruction running and its source line, the bus cycle
//! in progress and the real cause of a wait), the beam, DMACON by name and the owner of the
//! current colour clock, the copper (its PC, state and the position a WAIT waits for), the
//! blitter (registers decoded, progress and the channel it runs next), Denise (BPLCON0-2 decoded,
//! the display window, the fetch window, the 32 colours, the 8 sprites), Paula (INTENA and INTREQ
//! by name, the 4 audio channels), both CIAs (ports, timers, TOD, ICR and mask), the overlay and
//! the controllers.
//!
//! Every 68000 address is 24 bits, written as 6 hex digits; chip RAM pointers (19 bits) too.

use super::agnus::copper::CopState;
use super::agnus::dmacon;
use super::agnus::sprites::SprState;
use super::bus::HELD;
use super::cia::Cia;
use super::denise::{bplcon0, PF2PRI};
use super::input::{DOWN, FIRE, LEFT, RIGHT, UP};
use super::paula::{int, state as audio};
use super::Amiga;
use crate::genesis::m68k::bus::Kind;
use crate::json::{arr, hex, obj, str};
use crate::Machine;

const MASK: u32 = 0xFF_FFFF;

fn h2(v: u8) -> String {
    format!("\"{v:02X}\"")
}

fn h3(v: u16) -> String {
    format!("\"{:03X}\"", v & 0xFFF)
}

fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

fn h6(v: u32) -> String {
    format!("\"{:06X}\"", v & MASK)
}

fn null() -> String {
    "null".to_string()
}

/// The names of `v`'s set bits, `names[i]` naming bit `i` (an empty name is skipped).
fn bits(v: u32, names: &[&str]) -> String {
    arr(names.iter().enumerate().filter(|(i, n)| !n.is_empty() && v >> i & 1 != 0).map(|(_, n)| str(n)))
}

/// SR's set flags by name, and the interrupt mask always: `S I=7 Z`.
fn flags(sr: u16) -> String {
    let mut f = vec![];
    if sr & 0x8000 != 0 {
        f.push("T".to_string());
    }
    if sr & 0x2000 != 0 {
        f.push("S".to_string());
    }
    f.push(format!("I={}", sr >> 8 & 7));
    for (bit, name) in [(4, "X"), (3, "N"), (2, "Z"), (1, "V"), (0, "C")] {
        if sr >> bit & 1 != 0 {
            f.push(name.to_string());
        }
    }
    f.join(" ")
}

/// DMACON(R)'s bits by number.
const DMACON_NAMES: [&str; 15] = [
    "AUD0EN", "AUD1EN", "AUD2EN", "AUD3EN", "DSKEN", "SPREN", "BLTEN", "COPEN", "BPLEN", "DMAEN", "BLTPRI", "", "",
    "BZERO", "BBUSY",
];

/// The 8520's interrupt sources (ICR and its mask) by bit.
const ICR_NAMES: [&str; 5] = ["TA", "TB", "ALRM", "SP", "FLG"];

fn cpu_json(m: &Amiga, line_of: &dyn Fn(u32) -> Option<u32>) -> String {
    let cpu = &m.cpu;
    let sys = &m.sys;
    let line = |pc: u32| line_of(pc & MASK).map_or_else(null, |l| l.to_string());
    let instr = match cpu.opcode() {
        None => null(),
        Some(op) => {
            let pc = m.instr_pc();
            obj(&[("pc", h6(pc)), ("text", str(&cpu.instr_text(op, sys))), ("line", line(pc))])
        }
    };
    // a cycle is 4 clocks, and wait clocks after the third while it waits
    let bus = match cpu.current {
        None => null(),
        Some((a, clock)) => {
            let size = if a.byte { "b" } else { "w" };
            let what = match a.kind {
                Kind::Fetch => "fetch",
                Kind::Read if a.rmw => "tas",
                Kind::Read => "read",
                Kind::Write => "write",
                Kind::Iack => "iack",
            };
            let k = clock as u32 + 1;
            let at =
                if cpu.waiting.is_some() && k >= 3 { format!("clock {k}, waiting") } else { format!("clock {k} of 4") };
            str(&format!("{what}.{size} {:06X} ({at})", a.addr & MASK))
        }
    };
    // every Amiga wait answers HELD to the core: the bus knows the real cause
    let wait = match cpu.waiting {
        Some(w) if w == HELD => Some(sys.wait_cause.unwrap_or(w)),
        w => w,
    };
    // A7 is the active stack pointer; the field of the active one is stale
    let (usp, ssp) = if cpu.supervisor() { (cpu.usp, cpu.a[7]) } else { (cpu.a[7], cpu.ssp) };
    // the instruction running; between instructions, the next one (IRD's address), which is the
    // address a Pc breakpoint on it stops at, so `line` shows the line the stop names
    let pc = if cpu.opcode().is_some() { m.instr_pc() } else { cpu.ird_pc };
    obj(&[
        ("d", arr(cpu.d.iter().map(|&v| hex(v)))),
        ("a", arr(cpu.a.iter().map(|&v| hex(v)))),
        ("usp", h6(usp)),
        ("ssp", h6(ssp)),
        ("sr", h4(cpu.sr)),
        ("flags", str(&flags(cpu.sr))),
        ("pc", h6(cpu.pc)),
        ("ird", h4(cpu.ird)),
        ("irc", h4(cpu.irc)),
        ("instr", instr),
        ("line", line(pc)),
        ("bus", bus),
        ("wait", wait.map_or_else(null, str)),
        ("halted", cpu.halted.as_deref().map_or_else(null, str)),
    ])
}

fn copper_json(m: &Amiga) -> String {
    let c = &m.sys.agnus.copper;
    let state = match c.state {
        CopState::Fetch1 => "fetching the first word".to_string(),
        CopState::Fetch2 => "fetching the second word".to_string(),
        CopState::Waiting => "waiting".to_string(),
        CopState::Wake(n) => format!("woken, fetching in {n} CCKs"),
        CopState::Stopped => "stopped".to_string(),
    };
    let waiting_for = if c.state == CopState::Waiting {
        let (vp, hp) = (c.ir1 >> 8, c.ir1 & 0xFE);
        let (vm, hm) = (0x80 | (c.ir2 >> 8 & 0x7F), c.ir2 & 0xFE);
        // BFD (bit 15 of the second word) clear: it also waits for the blitter to finish
        let blitter = c.ir2 & 0x8000 == 0;
        obj(&[
            ("v", vp.to_string()),
            ("h", hp.to_string()),
            ("vmask", h2(vm as u8)),
            ("hmask", h2(hm as u8)),
            ("blitter", blitter.to_string()),
        ])
    } else {
        null()
    };
    obj(&[
        ("pc", h6(c.pc)),
        ("lc1", h6(c.lc1)),
        ("lc2", h6(c.lc2)),
        ("ir1", h4(c.ir1)),
        ("ir2", h4(c.ir2)),
        ("state", str(&state)),
        ("waiting_for", waiting_for),
        ("skip", c.skip.to_string()),
        ("danger", c.danger.to_string()),
    ])
}

fn blitter_json(m: &Amiga) -> String {
    use super::agnus::blitter::{DESC, EFE, FCI, IFE, LINE, SIGN, SING};
    let b = &m.sys.agnus.blitter;
    let channels: String =
        ["A", "B", "C", "D"].iter().enumerate().filter(|(i, _)| b.con0 >> (11 - i) & 1 != 0).map(|(_, c)| *c).collect();
    let line = b.con1 & LINE != 0;
    let mut mode = vec![];
    if line {
        mode.push(("octant", (b.con1 >> 2 & 7).to_string()));
        mode.push(("sing", (b.con1 & SING != 0).to_string()));
        mode.push(("sign", (b.con1 & SIGN != 0).to_string()));
    } else {
        let fill = if b.con1 & IFE != 0 {
            "inclusive"
        } else if b.con1 & EFE != 0 {
            "exclusive"
        } else {
            "none"
        };
        mode.push(("desc", (b.con1 & DESC != 0).to_string()));
        mode.push(("fill", str(fill)));
        mode.push(("fci", (b.con1 & FCI != 0).to_string()));
    }
    let mut f = vec![
        ("bltcon0", h4(b.con0)),
        ("bltcon1", h4(b.con1)),
        ("ash", (b.con0 >> 12).to_string()),
        ("bsh", (b.con1 >> 12).to_string()),
        ("use", str(&channels)),
        ("minterm", h2(b.con0 as u8)),
        ("mode", str(if line { "line" } else { "area" })),
    ];
    f.extend(mode);
    f.extend([
        ("afwm", h4(b.afwm)),
        ("alwm", h4(b.alwm)),
        ("pt", arr(b.pt.iter().map(|&p| h6(p)))),
        ("mod", arr(b.modulo.iter().map(|&v| v.to_string()))),
        ("dat", arr(b.dat.iter().map(|&v| h4(v)))),
        ("width", b.width.to_string()),
        ("height", b.height.to_string()),
        ("busy", b.busy.to_string()),
        ("starting", b.starting.to_string()),
        ("zero", b.zero.to_string()),
        ("line_mode", b.line_mode.to_string()),
        ("x", b.x.to_string()),
        ("y", b.y.to_string()),
        ("channel", b.channel().map_or_else(null, |c| str(&c.to_string()))),
    ]);
    obj(&f)
}

fn denise_json(m: &Amiga) -> String {
    let d = &m.sys.denise;
    let a = &m.sys.agnus;
    let c0 = d.bplcon0;
    let bplcon0 = obj(&[
        ("value", h4(c0)),
        ("planes", (c0 >> 12 & 7).to_string()),
        ("hires", (c0 & bplcon0::HIRES != 0).to_string()),
        ("ham", (c0 & bplcon0::HOMOD != 0).to_string()),
        ("dual", (c0 & bplcon0::DBLPF != 0).to_string()),
        ("color", (c0 & 1 << 9 != 0).to_string()),
        ("lace", (c0 & bplcon0::LACE != 0).to_string()),
    ]);
    let bplcon1 = obj(&[
        ("value", h4(d.bplcon1)),
        ("pf1", (d.bplcon1 & 15).to_string()),
        ("pf2", (d.bplcon1 >> 4 & 15).to_string()),
    ]);
    let bplcon2 = obj(&[
        ("value", h4(d.bplcon2)),
        ("pf2pri", (d.bplcon2 & PF2PRI != 0).to_string()),
        ("pf1p", (d.bplcon2 & 7).to_string()),
        ("pf2p", (d.bplcon2 >> 3 & 7).to_string()),
    ]);
    // DIWSTOP's H8 is always 1 and its V8 is the complement of V7 (HRM)
    let diw = obj(&[
        ("strt", h4(d.diwstrt)),
        ("stop", h4(d.diwstop)),
        ("hstart", (d.diwstrt & 0xFF).to_string()),
        ("vstart", (d.diwstrt >> 8).to_string()),
        ("hstop", (d.diwstop & 0xFF | 0x100).to_string()),
        ("vstop", (d.diwstop >> 8 | if d.diwstop & 0x8000 == 0 { 0x100 } else { 0 }).to_string()),
    ]);
    let ddf = obj(&[("strt", h4(a.bpl.ddfstrt)), ("stop", h4(a.bpl.ddfstop))]);
    let sprites = arr(d.sprites.iter().enumerate().map(|(n, s)| {
        let state = match a.spr.state[n] {
            SprState::Control => "control",
            SprState::Waiting => "waiting",
            SprState::Data => "data",
            SprState::Done => "done",
        };
        obj(&[
            ("pos", h4(s.pos)),
            ("ctl", h4(s.ctl)),
            ("data", h4(s.data)),
            ("datb", h4(s.datb)),
            ("hstart", s.hstart().to_string()),
            ("vstart", a.spr.vstart[n].to_string()),
            ("vstop", a.spr.vstop[n].to_string()),
            ("attached", (s.ctl & 0x80 != 0).to_string()),
            ("armed", s.armed.to_string()),
            ("pt", h6(a.spr.pt[n])),
            ("dma", str(state)),
        ])
    }));
    obj(&[
        ("bplcon0", bplcon0),
        ("bplcon1", bplcon1),
        ("bplcon2", bplcon2),
        ("diw", diw),
        ("ddf", ddf),
        ("bplpt", arr(a.bpl.pt.iter().map(|&p| h6(p)))),
        ("bpl1mod", a.bpl.mod1.to_string()),
        ("bpl2mod", a.bpl.mod2.to_string()),
        ("colors", arr(d.color.iter().map(|&c| h3(c)))),
        ("sprites", sprites),
        ("clxcon", h4(d.clxcon)),
    ])
}

fn paula_json(m: &Amiga) -> String {
    let p = &m.sys.paula;
    let dma = m.sys.agnus.dmacon;
    let channels = arr(p.ch.iter().enumerate().map(|(n, c)| {
        let state = match c.state {
            audio::IDLE => "idle",
            audio::START => "start",
            audio::SECOND => "second",
            audio::HIGH => "high byte",
            audio::LOW => "low byte",
            _ => "?",
        };
        obj(&[
            ("dma", (dma & dmacon::DMAEN != 0 && dma >> n & 1 != 0).to_string()),
            ("state", str(state)),
            ("lc", h6(c.lc)),
            ("len", c.len.to_string()),
            ("per", c.per.to_string()),
            ("vol", c.vol.to_string()),
            ("dat", h4(c.dat)),
            ("pt", h6(c.pt)),
            ("left", c.left.to_string()),
            ("count", c.count.to_string()),
            ("output", c.output.to_string()),
        ])
    }));
    obj(&[
        (
            "intena",
            obj(&[
                ("value", h4(p.intena)),
                ("inten", (p.intena & int::INTEN != 0).to_string()),
                ("bits", bits(p.intena as u32, &int::NAMES)),
            ]),
        ),
        ("intreq", obj(&[("value", h4(p.intreq)), ("bits", bits(p.intreq as u32, &int::NAMES))])),
        ("level", p.level().to_string()),
        ("adkcon", h4(p.adkcon)),
        ("channels", channels),
    ])
}

/// One CIA: its ports, timers, TOD and serial register; `icr` is the interrupt data register (the
/// sources that fired, by name) and `mask` the interrupt enable mask, by the same names.
fn cia_json(c: &Cia) -> String {
    let timer = |count: u16, latch: u16, cr: u8| {
        obj(&[
            ("count", h4(count)),
            ("latch", h4(latch)),
            ("cr", h2(cr)),
            ("running", (cr & 1 != 0).to_string()),
            ("oneshot", (cr & 8 != 0).to_string()),
        ])
    };
    obj(&[
        ("pra", h2(c.peek(0))),
        ("prb", h2(c.peek(1))),
        ("ddra", h2(c.ddra)),
        ("ddrb", h2(c.ddrb)),
        ("ta", timer(c.ta, c.ta_latch, c.cra)),
        ("tb", timer(c.tb, c.tb_latch, c.crb)),
        ("tod", h6(c.tod)),
        ("tod_latched", c.tod_latch.map_or_else(null, h6)),
        ("tod_stopped", c.tod_stopped.to_string()),
        ("alarm", h6(c.alarm)),
        ("sdr", h2(c.sdr)),
        ("icr", bits(c.icr as u32, &ICR_NAMES)),
        ("mask", bits(c.mask as u32, &ICR_NAMES)),
        ("irq", c.irq().to_string()),
    ])
}

fn input_json(m: &Amiga) -> String {
    let i = &m.sys.input;
    let joy = [(UP, "up"), (DOWN, "down"), (LEFT, "left"), (RIGHT, "right"), (FIRE, "fire")]
        .iter()
        .filter(|(b, _)| i.joy & b != 0)
        .map(|(_, n)| str(n));
    obj(&[
        ("joystick", arr(joy)),
        ("joy1dat", h4(i.joy1dat())),
        ("mouse_x", i.mouse_x.to_string()),
        ("mouse_y", i.mouse_y.to_string()),
        ("left", i.lmb.to_string()),
        ("right", i.rmb.to_string()),
        ("joy0dat", h4(i.joy0dat())),
        ("potgo", h4(i.potgo)),
        ("potgor", h4(i.potgor())),
    ])
}

/// The machine's state as one JSON object; `line_of` gives the source line of a 24-bit address.
pub fn state_json(m: &Amiga, line_of: &dyn Fn(u32) -> Option<u32>) -> String {
    let a = &m.sys.agnus;
    let dmaconr = a.dmaconr();
    obj(&[
        ("machine", str("amiga")),
        ("cycle", m.cycle().to_string()),
        ("cpu", cpu_json(m, line_of)),
        ("beam", obj(&[("v", a.v.to_string()), ("h", a.h.to_string()), ("lof", a.lof.to_string())])),
        ("dmacon", obj(&[("value", h4(dmaconr)), ("bits", bits(dmaconr as u32, &DMACON_NAMES))])),
        ("owner", str(&a.owner.name())),
        ("copper", copper_json(m)),
        ("blitter", blitter_json(m)),
        ("denise", denise_json(m)),
        ("paula", paula_json(m)),
        ("cia_a", cia_json(&m.sys.cia_a)),
        ("cia_b", cia_json(&m.sys.cia_b)),
        ("overlay", m.sys.overlay().to_string()),
        ("input", input_json(m)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_flags_and_the_set_bits() {
        assert_eq!(flags(0x2704), "S I=7 Z");
        assert_eq!(flags(0x8011), "T I=0 X C");
        assert_eq!(bits(0x0380, &DMACON_NAMES), r#"["COPEN","BPLEN","DMAEN"]"#);
        assert_eq!(bits(0x6000, &DMACON_NAMES), r#"["BZERO","BBUSY"]"#);
        assert_eq!(bits(0x13, &ICR_NAMES), r#"["TA","TB","FLG"]"#);
    }

    #[test]
    fn a_powered_on_machine_has_the_overlay_on_and_the_68000_in_reset() {
        let m = Amiga::new(&[0; 256 * 1024]).unwrap();
        let s = state_json(&m, &|_| None);
        assert!(s.starts_with(r#"{"machine":"amiga","cycle":0,"cpu":{"#), "{s}");
        assert!(s.contains(r#""overlay":true"#), "{s}");
        assert!(s.contains(r#""owner":"free""#), "{s}");
        assert!(s.contains(r#""copper":{"pc":"000000","lc1":"000000","lc2":"000000""#), "{s}");
        assert!(s.contains(r#""state":"stopped""#), "{s}");
        assert!(s.contains(r#""blitter":{"bltcon0":"0000""#), "{s}");
    }

    #[test]
    fn the_cycle_is_the_machines_the_next_tick_runs() {
        let mut m = Amiga::new(&[0; 256 * 1024]).unwrap();
        let mut t = crate::Trace::default();
        for _ in 0..3 {
            m.tick(&mut t);
        }
        assert_eq!(m.cycle(), 3);
        assert!(state_json(&m, &|_| None).starts_with(r#"{"machine":"amiga","cycle":3,"#));
    }
}
