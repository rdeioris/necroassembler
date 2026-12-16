//! What the four 6502 machines (the NES, the Atari 2600, the Apple II, the C64) share in the
//! debugger, as the Mega Drive's `lanes.rs`, `breakpoint.rs` and `state.rs` do for its 68000:
//!
//! - **The lanes** (`trace_cycle`, called by the machine after each CPU tick):
//!   - `6502`: one run per instruction, from its opcode fetch to its last cycle (RDY's stalls
//!     included), its text the disassembly; an interrupt sequence (RESET, IRQ, NMI) is a run too.
//!     A JAM adds a `jam` point when the chip stops.
//!   - `bus`: one run per cycle, `fetch`, `read`, `write` or `dummy` (a dummy read or the dummy
//!     write of a read-modify-write), with the address and the byte.
//!   - `stall`: a run while RDY holds the CPU, its text the cause the machine gives (OAM DMA,
//!     the VIC-II's badline...).
//!   - `IRQ`: a point when an interrupt's vector is taken (`irq`, `nmi`, `reset`, `brk`), naming an
//!     NMI's hijack of BRK or IRQ.
//! - **The breakpoints** every machine has (`CommonBreak`): `pc:ADDR`, `read:A-B`, `write:A-B`,
//!   `irq`, `nmi`, `jam`, and `return:SS`, VS Code's Step Out. A machine parses its own forms first
//!   and hands the others here.
//! - **The CPU's state** as JSON (`cpu_json`) for the right column and VS Code.
//!
//! Every address is 16 bits, written as 4 hex digits.

use super::dasm::disasm;
use super::ops::JAM_CYCLES;
use super::{BusKind, Mos6502, Program, Tick};
use crate::json::{obj, str};
use crate::{Lane, Trace};

/// The bus lane's kind of an access, and how its text starts.
fn bus_kind(k: BusKind) -> (&'static str, &'static str) {
    match k {
        BusKind::Fetch => ("fetch", "fetch"),
        BusKind::Read => ("read", "read"),
        BusKind::Dummy => ("dummy", "dummy read"),
        BusKind::Write => ("write", "write"),
        BusKind::DummyWrite => ("dummy", "dummy write"),
    }
}

/// The sequence a program is, if it is one.
fn sequence(p: Program) -> Option<&'static str> {
    match p {
        Program::Reset => Some("reset"),
        Program::Irq => Some("irq"),
        Program::Nmi => Some("nmi"),
        Program::Op(_) | Program::Next => None,
    }
}

/// Where the last vector came from: `base` still holds it after the sequence or BRK.
fn hijacked(cpu: &Mos6502) -> bool {
    cpu.base == 0xFFFA
}

/// Records the tick the CPU just ran, at `cycle`: its instruction's run, its bus cycle, a stall
/// (`stall` names what holds RDY), an interrupt taken. `peek` reads memory for the disassembly.
pub fn trace_cycle(trace: &mut Trace, cycle: u64, cpu: &Mos6502, tick: Tick, stall: &str, peek: &dyn Fn(u16) -> u8) {
    if !trace.enabled {
        return;
    }
    let r = cpu.running;
    let start = cycle + 1 - r.cycles.max(1) as u64;
    match r.prog {
        Program::Op(_) => trace.span(Lane::Mos6502, cycle, "instr", start, || disasm(peek, r.pc).0),
        Program::Next => {}
        p => trace.span(Lane::Mos6502, cycle, "interrupt", start, || sequence(p).unwrap_or("").to_uppercase()),
    }
    if let Tick::Stalled { addr } = tick {
        // a change of cause starts a new run
        let cause = stall.bytes().fold(0u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
        let key = (cause << 16) | addr as u64;
        trace.span(Lane::Stall, cycle, "stall", key, || format!("{stall}: read at {addr:04X} held"));
    } else {
        let b = cpu.last;
        let (kind, text) = bus_kind(b.kind);
        trace.span(Lane::Bus, cycle, kind, cycle, || format!("{text} {:04X} = {:02X}", b.addr, b.value));
    }
    match tick {
        Tick::Interrupt { vector } => {
            let name = sequence(r.prog).unwrap_or("reset");
            let how = if name == "irq" && hijacked(cpu) { "IRQ, hijacked by NMI".into() } else { name.to_uppercase() };
            trace.point(Lane::Irq, cycle, name, || format!("{how} → {vector:04X}"));
        }
        Tick::Retired { pc } if r.prog == Program::Op(0x00) => {
            let how = if hijacked(cpu) { "BRK, hijacked by NMI" } else { "BRK" };
            trace.point(Lane::Irq, cycle, "brk", || format!("{how} at {pc:04X} → {:04X}", cpu.pc));
        }
        Tick::Jammed if r.cycles == JAM_CYCLES => {
            trace.point(Lane::Mos6502, cycle, "jam", || format!("jammed on {:02X} at {:04X}", cpu.opcode, r.pc));
        }
        _ => {}
    }
}

/// The breakpoints every 6502 machine has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommonBreak {
    /// `pc:ADDR`: the instruction at ADDR retires.
    Pc(u16),
    /// `read:A-B` (or `read:A`): a read cycle in the inclusive range, operand and dummy reads
    /// included, opcode fetches not.
    Read(u16, u16),
    /// `write:A-B`: a write cycle in the range, a read-modify-write's dummy write included.
    Write(u16, u16),
    /// `irq`: an IRQ's vector is taken.
    Irq,
    /// `nmi`: an NMI's vector is taken, a hijack of BRK or IRQ included.
    Nmi,
    /// `jam`: a JAM opcode stops the chip.
    Jam,
    /// `return:SS`: an RTS or RTI retires and leaves S above SS. Given S inside a function, that is
    /// the function's own return: a deeper call's return leaves S at or below where it was. (A
    /// stack that wraps past $01FF defeats it.)
    Return(u8),
}

/// The opcodes of RTS and RTI.
const RETURNS: [u8; 2] = [0x60, 0x40];

/// A 16-bit hex number, with or without `0x` or `$`.
pub(crate) fn hex(s: &str) -> Result<u16, String> {
    u16::from_str_radix(s.trim_start_matches("0x").trim_start_matches('$'), 16)
        .map_err(|_| format!("'{s}' is not a 16-bit hex number"))
}

fn range(s: &str) -> Result<(u16, u16), String> {
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (hex(a)?, hex(b)?),
        None => (hex(s)?, hex(s)?),
    };
    if a > b {
        return Err("the range ends before it starts".into());
    }
    Ok((a, b))
}

impl CommonBreak {
    /// One of the common forms, or None if `s` is none of them (the machine's own, or unknown). An
    /// error quotes the whole entry.
    pub fn parse(s: &str) -> Option<Result<CommonBreak, String>> {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let parsed = match (kind, arg.is_empty()) {
            ("pc", _) => hex(arg).map(CommonBreak::Pc),
            ("read", _) => range(arg).map(|(a, b)| CommonBreak::Read(a, b)),
            ("write", _) => range(arg).map(|(a, b)| CommonBreak::Write(a, b)),
            ("irq", true) => Ok(CommonBreak::Irq),
            ("nmi", true) => Ok(CommonBreak::Nmi),
            ("jam", true) => Ok(CommonBreak::Jam),
            ("return", false) => match hex(arg) {
                Ok(sp) if sp <= 0xFF => Ok(CommonBreak::Return(sp as u8)),
                _ => Err("expected a stack pointer, 00-FF".into()),
            },
            _ => return None,
        };
        Some(parsed.map_err(|e| format!("'{s}': {e}")))
    }

    /// Why it stops after the tick the CPU just ran, if it does.
    pub fn hit(&self, cpu: &Mos6502, tick: Tick) -> Option<String> {
        let b = cpu.last;
        match *self {
            CommonBreak::Pc(a) => match tick {
                Tick::Retired { pc } if pc == a => Some(format!("breakpoint at {pc:04X}")),
                _ => None,
            },
            CommonBreak::Read(lo, hi) => {
                (!cpu.stalled && matches!(b.kind, BusKind::Read | BusKind::Dummy) && (lo..=hi).contains(&b.addr))
                    .then(|| format!("read at {:04X}", b.addr))
            }
            CommonBreak::Write(lo, hi) => (!cpu.stalled && b.kind.is_write() && (lo..=hi).contains(&b.addr))
                .then(|| format!("write at {:04X}", b.addr)),
            CommonBreak::Irq => match tick {
                Tick::Interrupt { vector } if cpu.running.prog == Program::Irq && !hijacked(cpu) => {
                    Some(format!("IRQ taken → {vector:04X}"))
                }
                _ => None,
            },
            CommonBreak::Nmi => {
                let nmi = match tick {
                    Tick::Interrupt { .. } => {
                        cpu.running.prog == Program::Nmi || cpu.running.prog == Program::Irq && hijacked(cpu)
                    }
                    Tick::Retired { .. } => cpu.running.prog == Program::Op(0x00) && hijacked(cpu),
                    _ => false,
                };
                nmi.then(|| format!("NMI taken → {:04X}", cpu.pc))
            }
            CommonBreak::Jam => (tick == Tick::Jammed && cpu.running.cycles == JAM_CYCLES)
                .then(|| format!("jammed on {:02X} at {:04X}", cpu.opcode, cpu.running.pc)),
            CommonBreak::Return(s) => match (tick, cpu.running.prog) {
                (Tick::Retired { pc }, Program::Op(op)) if RETURNS.contains(&op) && cpu.s > s => {
                    Some(format!("returned at {pc:04X}"))
                }
                _ => None,
            },
        }
    }
}

/// A byte as a JSON string of 2 hex digits.
pub(crate) fn h2(v: u8) -> String {
    format!("\"{v:02X}\"")
}

/// A word as a JSON string of 4 hex digits.
pub(crate) fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

/// P as `NV-BDIZC`: a set flag's letter in upper case, a clear one's in lower case; bit 5 is `-`.
pub fn flags(p: u8) -> String {
    "NV-BDIZC"
        .chars()
        .enumerate()
        .map(|(i, c)| match (c, p >> (7 - i) & 1) {
            ('-', _) => '-',
            (c, 1) => c,
            (c, _) => c.to_ascii_lowercase(),
        })
        .collect()
}

/// The CPU's part of a machine's state, as a JSON object:
/// - `a x y s p pc`, `flags` (see `flags`);
/// - `instr`: the instruction the last tick worked on, `{pc, text, after, file, line}`, `after`
///   being the address that follows it (a JSR's return, for a step over); null in a sequence;
/// - `retired`: `instr` when it ended on the last tick, else null; `running`: `instr` while it
///   hasn't ended, else null (VS Code's frames: one of them, then `next`);
/// - `sequence`: `reset`, `irq` or `nmi` while one runs, else null; `cycles`: the cycles the
///   instruction or sequence has taken so far; `done`: it ended on the last tick;
/// - `next`: once it ended, `{pc, file, line}` of the next instruction (or the sequence that comes
///   instead, named in `sequence`);
/// - `bus`: the last cycle's `{kind, addr, value}`; `stalled`; `jammed`: the JAM opcode, or null.
///
/// `line_of` gives the source file and line of an address, `peek` reads memory without side effects.
pub fn cpu_json(cpu: &Mos6502, line_of: &dyn Fn(u32) -> Option<(String, u32)>, peek: &dyn Fn(u16) -> u8) -> String {
    let source = |f: &mut Vec<(&str, String)>, pc: u16| {
        if let Some((file, line)) = line_of(pc as u32) {
            f.push(("file", str(&file)));
            f.push(("line", line.to_string()));
        }
    };
    let r = cpu.running;
    let instr = match r.prog {
        Program::Op(_) => {
            let (text, len) = disasm(peek, r.pc);
            let mut f = vec![("pc", h4(r.pc)), ("text", str(&text)), ("after", h4(r.pc.wrapping_add(len as u16)))];
            source(&mut f, r.pc);
            obj(&f)
        }
        _ => "null".into(),
    };
    let next = if cpu.fresh {
        let mut f = vec![("pc", h4(cpu.instr_pc()))];
        if let Some(name) = sequence(cpu.prog) {
            f.push(("sequence", str(name)));
        } else {
            source(&mut f, cpu.instr_pc());
        }
        obj(&f)
    } else {
        "null".into()
    };
    let b = cpu.last;
    let bus = obj(&[("kind", str(bus_kind(b.kind).1)), ("addr", h4(b.addr)), ("value", h2(b.value))]);
    let opt = |s: Option<String>| s.unwrap_or_else(|| "null".into());
    obj(&[
        ("a", h2(cpu.a)),
        ("x", h2(cpu.x)),
        ("y", h2(cpu.y)),
        ("s", h2(cpu.s)),
        ("p", h2(cpu.p)),
        ("pc", h4(cpu.pc)),
        ("flags", str(&flags(cpu.p))),
        ("instr", instr.clone()),
        ("retired", if cpu.fresh { instr.clone() } else { "null".into() }),
        ("running", if cpu.fresh { "null".into() } else { instr }),
        ("sequence", opt(sequence(r.prog).map(str))),
        ("cycles", r.cycles.to_string()),
        ("done", cpu.fresh.to_string()),
        ("next", next),
        ("bus", bus),
        ("stalled", cpu.stalled.to_string()),
        ("jammed", opt(cpu.jammed.map(h2))),
    ])
}

/// For the machines' tests: every path a `DESCRIPTION` names (the frames' keys, the status values,
/// the scopes' keys, the step's `returnAt` and `returnStack`) must be in their state.
#[cfg(test)]
pub(crate) mod description_paths {
    /// A JSON value, enough to look up paths.
    #[derive(Debug)]
    pub enum Json {
        Obj(Vec<(String, Json)>),
        Arr(Vec<Json>),
        Str(String),
        Other,
    }

    fn parse(t: &[u8], i: &mut usize) -> Json {
        let ws = |i: &mut usize| {
            while t[*i].is_ascii_whitespace() {
                *i += 1
            }
        };
        ws(i);
        match t[*i] {
            b'{' | b'[' => {
                let is_obj = t[*i] == b'{';
                *i += 1;
                let (mut fields, mut items) = (vec![], vec![]);
                loop {
                    ws(i);
                    if matches!(t[*i], b'}' | b']') {
                        *i += 1;
                        break;
                    }
                    if is_obj {
                        let Json::Str(k) = parse(t, i) else { panic!("a key at {i}") };
                        ws(i);
                        assert_eq!(t[*i], b':');
                        *i += 1;
                        fields.push((k, parse(t, i)));
                    } else {
                        items.push(parse(t, i));
                    }
                    ws(i);
                    if t[*i] == b',' {
                        *i += 1;
                    }
                }
                if is_obj {
                    Json::Obj(fields)
                } else {
                    Json::Arr(items)
                }
            }
            b'"' => {
                let start = *i + 1;
                *i = start;
                while t[*i] != b'"' {
                    *i += if t[*i] == b'\\' { 2 } else { 1 };
                }
                *i += 1;
                Json::Str(String::from_utf8_lossy(&t[start..*i - 1]).into_owned())
            }
            _ => {
                while !matches!(t[*i], b',' | b'}' | b']') {
                    *i += 1;
                }
                Json::Other
            }
        }
    }

    pub fn json(s: &str) -> Json {
        parse(s.as_bytes(), &mut 0)
    }

    pub fn get<'a>(j: &'a Json, key: &str) -> Option<&'a Json> {
        match j {
            Json::Obj(f) => f.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn strs(j: &Json) -> Vec<String> {
        match j {
            Json::Str(s) => vec![s.clone()],
            Json::Arr(a) => a.iter().flat_map(strs).collect(),
            Json::Obj(f) => f.iter().flat_map(|(_, v)| strs(v)).collect(),
            Json::Other => vec![],
        }
    }

    /// The value at `path` (keys joined by dots) in `state`, if there is one.
    pub fn at<'a>(state: &'a Json, path: &str) -> Option<&'a Json> {
        path.split('.').try_fold(state, |j, k| get(j, k))
    }

    /// Panics naming the first path of `description` missing from `state`; returns how many
    /// paths it checked.
    pub fn check(description: &str, state: &str) -> usize {
        let (d, state) = (json(description), json(state));
        let list = |key: &str| match get(&d, key) {
            Some(Json::Arr(a)) => a,
            _ => panic!("{key}"),
        };
        let mut paths: Vec<String> = vec![];
        for f in list("frames") {
            paths.extend(strs(get(f, "key").unwrap()));
        }
        paths.extend(strs(get(&d, "status").unwrap()));
        for sc in list("scopes") {
            paths.extend(strs(get(sc, "keys").unwrap()));
        }
        let step = get(&d, "step").unwrap();
        paths.extend(strs(get(step, "returnAt").unwrap()));
        paths.extend(strs(get(step, "returnStack").unwrap()));
        for p in &paths {
            assert!(at(&state, p).is_some(), "{p} isn't in the state");
        }
        paths.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mos6502::{Mos6502Bus, Variant};

    /// 64 KB of RAM and the lines.
    struct Ram {
        mem: Vec<u8>,
        irq: bool,
        rdy: bool,
    }

    impl Mos6502Bus for Ram {
        fn read(&mut self, addr: u16) -> u8 {
            self.mem[addr as usize]
        }
        fn write(&mut self, addr: u16, v: u8) {
            self.mem[addr as usize] = v;
        }
        fn rdy(&self) -> bool {
            self.rdy
        }
        fn irq(&self) -> bool {
            self.irq
        }
        fn nmi(&self) -> bool {
            false
        }
        fn peek(&self, addr: u16) -> u8 {
            self.mem[addr as usize]
        }
    }

    /// A tiny machine: the CPU, RAM, a cycle count, a trace and the common breakpoints, ticked as
    /// a machine ticks it.
    struct Tiny {
        cpu: Mos6502,
        bus: Ram,
        cycle: u64,
        trace: Trace,
        breaks: Vec<CommonBreak>,
    }

    impl Tiny {
        /// `code` at $0200, the IRQ vector at $0400 (an RTI there), I clear.
        fn new(code: &[u8]) -> Tiny {
            let mut mem = vec![0u8; 0x10000];
            mem[0x0200..0x0200 + code.len()].copy_from_slice(code);
            (mem[0xFFFE], mem[0xFFFF], mem[0x0400]) = (0x00, 0x04, 0x40);
            let mut cpu = Mos6502::new(Variant::Nmos);
            cpu.set_pc(0x0200);
            (cpu.s, cpu.p) = (0xFF, 0x20);
            Tiny { cpu, bus: Ram { mem, irq: false, rdy: true }, cycle: 0, trace: Trace::on(), breaks: vec![] }
        }

        /// One cycle; a breakpoint's reason if one hits.
        fn tick(&mut self) -> Option<String> {
            let tick = self.cpu.tick(&mut self.bus);
            let mem = &self.bus.mem;
            trace_cycle(&mut self.trace, self.cycle, &self.cpu, tick, "test DMA", &|a| mem[a as usize]);
            self.cycle += 1;
            self.breaks.iter().find_map(|b| b.hit(&self.cpu, tick))
        }

        fn runs(&self, lane: Lane) -> Vec<(u64, u64, String)> {
            self.trace.runs.iter().filter(|r| r.lane == lane).map(|r| (r.from, r.to, r.text.clone())).collect()
        }
    }

    #[test]
    fn jsr_and_rts_make_one_run_each_and_a_bus_run_per_cycle() {
        // JSR $0300; NOP ... $0300: RTS
        let mut m = Tiny::new(&[0x20, 0x00, 0x03, 0xEA]);
        m.bus.mem[0x0300] = 0x60;
        for _ in 0..14 {
            m.tick();
        }
        let runs = m.runs(Lane::Mos6502);
        assert_eq!(
            runs,
            [(0, 5, "JSR $0300".to_string()), (6, 11, "RTS".to_string()), (12, 13, "NOP".to_string())]
        );
        let bus: Vec<(&str, String)> =
            m.trace.runs.iter().filter(|r| r.lane == Lane::Bus).take(6).map(|r| (r.kind, r.text.clone())).collect();
        assert_eq!(
            bus,
            [
                ("fetch", "fetch 0200 = 20".to_string()),
                ("read", "read 0201 = 00".to_string()),
                ("dummy", "dummy read 01FF = 00".to_string()),
                ("write", "write 01FF = 02".to_string()),
                ("write", "write 01FE = 02".to_string()),
                ("read", "read 0202 = 03".to_string()),
            ]
        );
        assert_eq!(m.runs(Lane::Bus).len(), 14);
    }

    #[test]
    fn a_stall_is_one_run_and_the_instruction_spans_it() {
        // LDA $1234; NOP: RDY held for 3 cycles on the operand read
        let mut m = Tiny::new(&[0xAD, 0x34, 0x12, 0xEA]);
        for _ in 0..3 {
            m.tick();
        }
        m.bus.rdy = false;
        for _ in 0..3 {
            m.tick();
        }
        m.bus.rdy = true;
        for _ in 0..3 {
            m.tick();
        }
        assert_eq!(m.runs(Lane::Stall), [(3, 5, "test DMA: read at 1234 held".to_string())]);
        assert_eq!(m.runs(Lane::Mos6502), [(0, 6, "LDA $1234".to_string()), (7, 8, "NOP".to_string())]);
        assert_eq!(m.runs(Lane::Bus).len(), 6, "no bus cycle while stalled");
    }

    #[test]
    fn breakpoints_parse_and_hit() {
        assert_eq!(CommonBreak::parse("pc:0203"), Some(Ok(CommonBreak::Pc(0x203))));
        assert_eq!(CommonBreak::parse("read:10-1F"), Some(Ok(CommonBreak::Read(0x10, 0x1F))));
        assert_eq!(CommonBreak::parse("write:$2000"), Some(Ok(CommonBreak::Write(0x2000, 0x2000))));
        assert_eq!(CommonBreak::parse("irq"), Some(Ok(CommonBreak::Irq)));
        assert_eq!(CommonBreak::parse("jam"), Some(Ok(CommonBreak::Jam)));
        assert_eq!(CommonBreak::parse("dma"), None, "a machine's own form");
        assert!(matches!(CommonBreak::parse("pc:zz"), Some(Err(_))));
        assert!(matches!(CommonBreak::parse("read:20-10"), Some(Err(_))));
        assert_eq!(CommonBreak::parse("return:000000FD"), Some(Ok(CommonBreak::Return(0xFD))), "VS Code's hex8");
        assert!(matches!(CommonBreak::parse("return:100"), Some(Err(_))));
        assert_eq!(CommonBreak::parse("return"), None);
        // LDA $10; STA $2000; NOP; NOP: a breakpoint at the second NOP stops when it retires
        let mut m = Tiny::new(&[0xA5, 0x10, 0x8D, 0x00, 0x20, 0xEA, 0xEA]);
        m.breaks = vec![CommonBreak::Read(0x10, 0x10), CommonBreak::Write(0x2000, 0x2000), CommonBreak::Pc(0x206)];
        let stops: Vec<(u64, String)> = (0..13).filter_map(|_| m.tick().map(|why| (m.cycle - 1, why))).collect();
        assert_eq!(
            stops,
            [(2, "read at 0010".to_string()), (6, "write at 2000".to_string()), (10, "breakpoint at 0206".to_string())]
        );
    }

    #[test]
    fn an_irq_makes_a_point_and_hits_its_breakpoint() {
        let mut m = Tiny::new(&[0xEA, 0xEA]);
        m.breaks = vec![CommonBreak::Irq, CommonBreak::Nmi];
        m.bus.irq = true;
        let stops: Vec<String> = (0..9).filter_map(|_| m.tick()).collect();
        assert_eq!(stops, ["IRQ taken → 0400"]);
        let points: Vec<(&str, String)> =
            m.trace.points.iter().filter(|p| p.lane == Lane::Irq).map(|p| (p.kind, p.text.clone())).collect();
        assert_eq!(points, [("irq", "IRQ → 0400".to_string())]);
        assert_eq!(m.runs(Lane::Mos6502)[1], (2, 8, "IRQ".to_string()));
    }

    #[test]
    fn a_jam_stops_once() {
        let mut m = Tiny::new(&[0x02]);
        m.breaks = vec![CommonBreak::Jam];
        let stops: Vec<(u64, String)> = (0..10).filter_map(|_| m.tick().map(|why| (m.cycle - 1, why))).collect();
        assert_eq!(stops, [(4, "jammed on 02 at 0200".to_string())]);
        // the jammed chip still reads $FFFF every cycle
        m.breaks = vec![CommonBreak::Read(0xFFFF, 0xFFFF)];
        assert_eq!(m.tick(), Some("read at FFFF".to_string()));
        assert_eq!(m.trace.points.iter().filter(|p| p.kind == "jam").count(), 1);
    }

    #[test]
    fn the_state_names_the_registers_the_instruction_and_the_bus() {
        let mut m = Tiny::new(&[0x20, 0x00, 0x03]);
        m.cpu.p = 0xA1;
        for _ in 0..3 {
            m.tick();
        }
        let mem = &m.bus.mem;
        let s = cpu_json(&m.cpu, &|pc| (pc == 0x200).then(|| ("main.s".to_string(), 4)), &|a| mem[a as usize]);
        assert!(s.contains("\"p\":\"A1\",\"pc\":\"0202\",\"flags\":\"Nv-bdizC\""), "{s}");
        let instr = r#""instr":{"pc":"0200","text":"JSR $0300","after":"0203","file":"main.s","line":4}"#;
        assert!(s.contains(instr), "{s}");
        assert!(s.contains("\"sequence\":null,\"cycles\":3,\"done\":false,\"next\":null"), "{s}");
        assert!(s.contains("\"retired\":null,\"running\":{\"pc\":\"0200\""), "{s}");
        assert!(s.contains("\"bus\":{\"kind\":\"dummy read\",\"addr\":\"01FF\",\"value\":\"00\"}"), "{s}");
        assert!(s.contains("\"stalled\":false,\"jammed\":null"), "{s}");
        for _ in 0..3 {
            m.tick();
        }
        let mem = &m.bus.mem;
        let s = cpu_json(&m.cpu, &|_| None, &|a| mem[a as usize]);
        assert!(s.contains("\"done\":true,\"next\":{\"pc\":\"0300\"}"), "{s}");
        let retired = r#""retired":{"pc":"0200","text":"JSR $0300","after":"0203"},"running":null"#;
        assert!(s.contains(retired), "{s}");
    }

    #[test]
    fn return_stops_on_the_return_of_the_function_it_started_in() {
        // $0200: JSR f; NOP; JMP $0204 ... f ($0300): JSR g; RTS ... g ($0310): RTS
        let mut m = Tiny::new(&[0x20, 0x00, 0x03, 0xEA, 0x4C, 0x04, 0x02]);
        m.bus.mem[0x0300..0x0304].copy_from_slice(&[0x20, 0x10, 0x03, 0x60]);
        m.bus.mem[0x0310] = 0x60;
        m.breaks = vec![CommonBreak::Pc(0x0200)];
        while m.tick().is_none() {}
        let s = m.cpu.s;
        assert_eq!(s, 0xFD, "in f: its return address pushed");
        m.breaks = vec![CommonBreak::Return(s)];
        let mut stops = vec![];
        for _ in 0..40 {
            if let Some(why) = m.tick() {
                stops.push((why, m.cpu.s, m.cpu.pc));
            }
        }
        assert_eq!(stops, [("returned at 0303".to_string(), 0xFF, 0x0203)], "g's RTS leaves S at f's");
    }
}
