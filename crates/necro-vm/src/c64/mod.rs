//! The Commodore 64 (PAL): a 6510 (the NMOS 6502 core, its I/O port in `bus`) at 985,248 Hz, 64 KB
//! of RAM under the BASIC, KERNAL and character ROMs, the 6569 VIC-II, the 6581 SID and two 6526
//! CIAs. One timeline cycle is one CPU cycle; the VIC-II draws 8 pixels a cycle, 63 cycles a line,
//! 312 lines a frame (`timing`).
//!
//! **A tick** (see `bus`): the VIC-II's phase 1 (`Bus::before_cpu`, which also sets BA, the CPU's
//! RDY), the CPU's access in phase 2, then the chips' step (`Bus::after_cpu`). The VIC-II (`vic`)
//! runs cycle by cycle: its badlines and sprite DMA hold BA low 3 cycles before it takes phase 2,
//! so the CPU's reads stall and its writes go on, which the core does. The SID (`sid`) is clocked
//! every cycle and makes an audio sample every 22 (`timing::SAMPLE_CYCLES`, 44,784 Hz).
//!
//! **The program** is a PRG file (what `necro -t c64` writes): its load address (LE16), then its
//! bytes, put in RAM there. If it is loaded at $0801 and starts with a BASIC line whose text is
//! `SYS nnnn` (spaces allowed around the token), the program starts at nnnn (`sys_address`);
//! otherwise at the load address. **The ROMs** are the stubs (`stub.rs`): the KERNAL stub sets the
//! machine up as the KERNAL leaves it and jumps to the start, patched in. Commodore's ROMs can be
//! given instead (`Roms`: KERNAL 8 KB, BASIC 8 KB, character ROM 4 KB), each in place of its stub;
//! with Commodore's KERNAL the machine boots as a real C64 does, the program already in RAM (to
//! `RUN` or `SYS` from BASIC; its cold start resets BASIC's pointers).
//!
//! **Power-on.** The RAM and colour RAM are 0, the port's lines are inputs (all ROMs and the I/O
//! in), the chips are reset, the beam at line 0 cycle 0. The CPU runs its RESET sequence (the
//! vector at $FFFC). Every run is the same.
//!
//! **A JAM** halts the machine with an error naming the opcode and its address.
//!
//! **The inputs** (`keyboard`): port 0 joystick 2, port 1 a key event, port 2 joystick 1.
//!
//! **The debugger** (`lanes`, `breakpoint`, `state`, `debuggable`): the 6502's lanes and breakpoints
//! and the chips' own. What the chips did in a tick is only worked out when the trace records or a
//! chip breakpoint is set, so a run with neither costs the emulation alone.

pub mod breakpoint;
pub mod bus;
pub mod cia;
pub mod debuggable;
pub mod keyboard;
pub mod lanes;
pub mod sid;
pub mod state;
pub mod stub;
pub mod timing;
pub mod vic;

use self::breakpoint::Breakpoint;
pub use self::bus::Bus;
pub use self::lanes::lanes;
use self::lanes::{Before, Happened};
use crate::mos6502::debug::{trace_cycle, CommonBreak};
use crate::mos6502::{Mos6502, Tick, Variant};
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// Commodore's ROMs, each taking its stub's place when given.
#[derive(Clone, Copy, Debug, Default)]
pub struct Roms<'a> {
    /// $E000-$FFFF, 8,192 bytes.
    pub kernal: Option<&'a [u8]>,
    /// $A000-$BFFF, 8,192 bytes.
    pub basic: Option<&'a [u8]>,
    /// The character ROM, 4,096 bytes.
    pub chargen: Option<&'a [u8]>,
}

/// The machine with a program in its RAM.
pub struct C64 {
    pub cpu: Mos6502,
    pub bus: Bus,
    /// The breakpoints, settings rather than machine state, in two lists as the NES's: the 6502's
    /// (`jam` always among them) and the chips' (`set_breakpoints` fills both), so that a tick with
    /// no chip breakpoint and no trace needn't work out what the chips did.
    pub common: Vec<CommonBreak>,
    pub chips: Vec<Breakpoint>,
    /// What the last tick's CPU cycle did.
    pub last_tick: Tick,
    /// The program's load address, length and start.
    pub load: u16,
    pub length: u16,
    pub start: u16,
    /// Commodore's KERNAL was given (else the stub).
    pub real_kernal: bool,
    stop: Option<Stop>,
    halted: Option<String>,
}

/// A PRG file's load address and bytes.
pub fn parse_prg(prg: &[u8]) -> Result<(u16, &[u8]), String> {
    if prg.len() < 2 {
        return Err("a PRG file starts with its 2-byte load address".into());
    }
    let load = u16::from_le_bytes([prg[0], prg[1]]);
    let body = &prg[2..];
    if load as usize + body.len() > bus::RAM_SIZE {
        return Err(format!("{} bytes loaded at ${load:04X} go past $FFFF", body.len()));
    }
    Ok((load, body))
}

/// The address of `SYS nnnn` if the program, loaded at `load`, starts with a BASIC line whose text
/// is that: the next line's address and the line number (2 bytes each), then the token $9E and
/// the number in PETSCII digits, spaces allowed around them.
pub fn sys_address(load: u16, body: &[u8]) -> Option<u16> {
    if load != 0x0801 || body.len() < 5 || body[..2] == [0, 0] {
        return None;
    }
    let mut text = body[4..].iter().copied().take_while(|&b| b != 0).skip_while(|&b| b == b' ');
    if text.next() != Some(0x9E) {
        return None;
    }
    let digits: Vec<u8> = text.skip_while(|&b| b == b' ').take_while(u8::is_ascii_digit).collect();
    let n: u32 = std::str::from_utf8(&digits).ok()?.parse().ok()?;
    u16::try_from(n).ok()
}

impl C64 {
    /// The machine at power-on with the PRG file `prg` in its RAM, with the stub ROMs or the
    /// given ones.
    pub fn new(prg: &[u8], roms: Roms) -> Result<C64, String> {
        let (load, body) = parse_prg(prg)?;
        let start = sys_address(load, body).unwrap_or(load);
        let rom = |given: Option<&[u8]>, size: usize, name: &str, stub: &dyn Fn() -> Vec<u8>| match given {
            Some(r) if r.len() == size => Ok(r.to_vec()),
            Some(r) => Err(format!("the {name} ROM is {size} bytes, not {}", r.len())),
            None => Ok(stub()),
        };
        let kernal = rom(roms.kernal, stub::KERNAL_SIZE, "KERNAL", &|| stub::kernal(start))?;
        let basic = rom(roms.basic, stub::BASIC_SIZE, "BASIC", &stub::basic)?;
        let chargen = rom(roms.chargen, stub::CHARGEN_SIZE, "character", &stub::chargen)?;
        let mut bus = Bus::new(kernal, basic, chargen);
        bus.mem.ram.write_slice(load as usize, body);
        Ok(C64 {
            cpu: Mos6502::new(Variant::Nmos),
            bus,
            common: vec![CommonBreak::Jam],
            chips: vec![],
            last_tick: Tick::Busy,
            load,
            length: body.len() as u16,
            start,
            real_kernal: roms.kernal.is_some(),
            stop: None,
            halted: None,
        })
    }

    /// The CPU's view of memory without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek_at(addr)
    }

    /// The picture's visible part (`timing::VISIBLE_WIDTH` x `timing::VISIBLE_HEIGHT`) as RGB
    /// pixels, from the VIC-II's frame as it is now (lines not yet drawn this frame are last
    /// frame's).
    pub fn picture(&self) -> Vec<u8> {
        self.bus.vic.visible().iter().flat_map(|&c| vic::PALETTE[c as usize & 15]).collect()
    }
}

impl Machine for C64 {
    fn cycle(&self) -> u64 {
        self.bus.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        let cycle = self.bus.cycle;
        // what the chips did is only worked out for the trace or a chip breakpoint
        let watch = trace.enabled || !self.chips.is_empty();
        let before = watch.then(|| Before::of(&self.bus));
        self.bus.before_cpu();
        let tick = self.cpu.tick(&mut self.bus);
        self.last_tick = tick;
        if let Tick::Stalled { addr } = tick {
            // RDY holds the CPU's read: it makes no access, but its address is on the bus and the
            // memory there drives the data bus (what the VIC reads before it has AEC: Bauer §3.14.6)
            self.bus.float = self.bus.peek_at(addr);
        }
        self.bus.after_cpu();
        let bus = &self.bus;
        trace_cycle(trace, cycle, &self.cpu, tick, bus.vic.stall_cause(), &|a| bus.peek_at(a));
        let mut why = self.common.iter().find_map(|b| b.hit(&self.cpu, tick));
        if let Some(before) = before {
            let happened = Happened::of(&before, &self.cpu, &self.bus);
            lanes::trace(trace, cycle, self, &before, &happened);
            why = why.or_else(|| self.chips.iter().find_map(|b| b.hit(self, tick, &happened)));
        }
        if let Some(why) = why {
            self.stop = Some(Stop::Breakpoint(why));
        }
        if let (Some(op), Tick::Jammed) = (self.cpu.jammed, tick) {
            let why = format!("JAM opcode {op:02X} at {:04X}", self.cpu.running.pc);
            self.halted = Some(why.clone());
            self.stop = Some(Stop::Error(why));
        }
    }

    fn retired(&self) -> Option<u32> {
        match self.last_tick {
            Tick::Retired { pc } => Some(pc as u32),
            _ => None,
        }
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        self.cpu.save(w);
        self.bus.save(w);
        save_tick(w, self.last_tick);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cpu.restore(r);
        self.bus.restore(r);
        self.last_tick = restore_tick(r);
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
    }

    /// The 64 KB of RAM, the colour RAM and the VIC-II's frame.
    fn memories(&self) -> Vec<&PagedMem> {
        self.bus.memories()
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        self.bus.memories_mut()
    }

    /// The SID's sample, every `timing::SAMPLE_CYCLES` cycles.
    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.bus.sid.sample.take()
    }

    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / timing::SAMPLE_CYCLES) as usize
    }

    /// Port 0: joystick 2; port 1: a key event; port 2: joystick 1 (`keyboard`).
    fn input(&mut self, port: u32, value: u32) {
        match port {
            0 => self.bus.keyboard.joystick[1] = value as u8 & 0x1F,
            1 => self.bus.keyboard.key(value),
            2 => self.bus.keyboard.joystick[0] = value as u8 & 0x1F,
            _ => {}
        }
    }
}

fn save_tick(w: &mut Writer, t: Tick) {
    let (kind, v) = match t {
        Tick::Busy => (0, 0),
        Tick::Retired { pc } => (1, pc),
        Tick::Interrupt { vector } => (2, vector),
        Tick::Stalled { addr } => (3, addr),
        Tick::Jammed => (4, 0),
    };
    w.u8(kind);
    w.u16(v);
}

fn restore_tick(r: &mut Reader) -> Tick {
    let (kind, v) = (r.u8(), r.u16());
    match kind {
        0 => Tick::Busy,
        1 => Tick::Retired { pc: v },
        2 => Tick::Interrupt { vector: v },
        3 => Tick::Stalled { addr: v },
        _ => Tick::Jammed,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mos6502::BusKind;
    use necroassembler::assemble_str;
    use necroassembler::source::NoFs;

    /// A PRG of `code` loaded at $C000.
    pub(crate) fn prg(code: &[u8]) -> Vec<u8> {
        let mut f = vec![0x00, 0xC0];
        f.extend(code);
        f
    }

    pub(crate) fn run(m: &mut C64, cycles: u64) {
        let mut t = Trace::default();
        for _ in 0..cycles {
            m.tick(&mut t);
        }
    }

    /// Runs until the program's first instruction is about to be fetched: the cycles the VIC-II
    /// stalled the CPU for on the way.
    pub(crate) fn to_program(m: &mut C64) -> u64 {
        let mut t = Trace::default();
        let mut stalls = 0;
        while m.retired() != Some(stub::START_JUMP as u32) {
            m.tick(&mut t);
            stalls += matches!(m.last_tick, Tick::Stalled { .. }) as u64;
        }
        stalls
    }

    /// Cycles the stub's instructions take from power-on to the end of its JMP to the program
    /// (the VIC-II's stalls aside): RESET (7); SEI,
    /// CLD and S (8); the port (10); the CIAs and their ports (18 + 14 + 16 + 18 + 24); the VIC's 47 registers (2, then
    /// 14 a loop, 13 the last); the SID's 25 (4, then 10 a loop, 9 the last); INX; the screen's
    /// 256 loops of 2 LDAs, 8 STAs, INX and BNE (49, 48 the last); the 3 vectors (2, then 14 a loop
    /// for 6 bytes, 13 the last); CLI and the JMP.
    const STUB_CYCLES: u64 = 7
        + 8
        + 10
        + (18 + 14 + 16 + 18 + 24)
        + (2 + 47 * 14 - 1)
        + (4 + 25 * 10 - 1)
        + 2
        + (256 * 49 - 1)
        + (2 + 6 * 14 - 1)
        + 2
        + 3;

    #[test]
    fn the_start_is_the_sys_line_or_the_load_address() {
        // 10 SYS 2061, as `.basic_sys` writes it
        let line = [0x0B, 0x08, 0x0A, 0x00, 0x9E, b'2', b'0', b'6', b'1', 0x00, 0x00, 0x00];
        assert_eq!(sys_address(0x0801, &line), Some(2061));
        // spaces around the token, a longer number
        let spaced = [0x0E, 0x08, 0x0A, 0x00, b' ', 0x9E, b' ', b'4', b'9', b'1', b'5', b'2', 0x00, 0x00, 0x00];
        assert_eq!(sys_address(0x0801, &spaced), Some(49152));
        // not SYS, not at $0801, past 65535, no digits
        assert_eq!(sys_address(0x0801, &[0x0B, 0x08, 0x0A, 0x00, 0x99, b'1', 0x00]), None);
        assert_eq!(sys_address(0x0800, &line), None);
        assert_eq!(sys_address(0x0801, &[0x0B, 0x08, 0x0A, 0x00, 0x9E, b'7', b'0', b'0', b'0', b'0', 0]), None);
        assert_eq!(sys_address(0x0801, &[0x0B, 0x08, 0x0A, 0x00, 0x9E, 0x00]), None);
        assert_eq!(sys_address(0x0801, &[0x00, 0x00, 0x0A, 0x00, 0x9E, b'1', 0x00]), None, "no program");
        let mut f = vec![0x01, 0x08];
        f.extend(line);
        assert_eq!(C64::new(&f, Roms::default()).unwrap().start, 2061);
        assert_eq!(C64::new(&prg(&[0xEA]), Roms::default()).unwrap().start, 0xC000);
        // what the assembler writes
        let out = assemble_str(".org $0801\n.basic_sys\nstart: INC $D020\n", "c64", &NoFs).unwrap();
        let m = C64::new(&out.bytes, Roms::default()).unwrap();
        assert_eq!((m.load, m.start), (0x0801, 0x0801 + 12));
        assert_eq!(m.bus.mem.ram.read8(m.start as usize), 0xEE);
    }

    #[test]
    fn the_stub_sets_the_machine_up_and_reaches_the_program() {
        // INC $D020; JMP $C000
        let mut m = C64::new(&prg(&[0xEE, 0x20, 0xD0, 0x4C, 0x00, 0xC0]), Roms::default()).unwrap();
        m.bus.mem.ram.write_slice(0x0400, &[0x55; 0x400]);
        let stalls = to_program(&mut m);
        // the badlines from $33 on (DEN is set before line $30) hold it 43 cycles each, less when
        // BA falls during a write
        assert_eq!((m.cycle(), stalls), (STUB_CYCLES + 983, 983));
        assert_eq!((m.cpu.s, m.cpu.pc, m.cpu.p & 0x04), (0xFF, 0xC000, 0), "S, PC and I clear");
        assert_eq!((m.peek(0x0000), m.peek(0x0001)), (0x2F, 0x37));
        assert!(m.bus.mem.ram.bytes()[0x0400..0x07E8].iter().all(|&b| b == 0x20));
        assert!(m.bus.mem.colour.bytes()[..1000].iter().all(|&b| b == 0x0E));
        assert_eq!(m.bus.mem.ram.read8(0x07E8), 0x55, "the sprite pointers are left");
        let vic = |r: u16| m.peek(0xD000 + r);
        assert_eq!((vic(0x11), vic(0x16), vic(0x18), vic(0x20), vic(0x21)), (0x1B, 0xC8, 0x15, 0xFE, 0xF6));
        let c1 = &m.bus.cia1;
        assert_eq!((c1.ta.latch, c1.ta.cr, c1.mask, c1.ddra, c1.ddrb), (0x4025, 0x01, 0x01, 0xFF, 0x00));
        assert_eq!((m.bus.cia2.mask, m.bus.vic_bank()), (0, 0));
        assert_eq!(&m.bus.mem.ram.bytes()[0x0314..0x031A], &[0xAC, 0xFE, 0xAF, 0xFE, 0xB9, 0xFE]);
        run(&mut m, 6);
        assert_eq!(m.peek(0xD020), 0xFF, "the program's INC");
    }

    /// The program hooks CINV and counts the CIA's IRQs: every $4025 + 1 cycles, its registers
    /// pushed and pulled as the KERNAL's are.
    #[test]
    fn the_cia_timer_irq_goes_through_cinv() {
        let code = [
            0x78, // SEI
            0xA9, 0x1A, 0x8D, 0x14, 0x03, // LDA #<handler; STA $0314
            0xA9, 0xC0, 0x8D, 0x15, 0x03, // LDA #>handler; STA $0315
            0xA9, 0x55, 0xA2, 0x66, 0xA0, 0x77, // LDA #$55; LDX #$66; LDY #$77
            0x58, // CLI
            0x4C, 0x12, 0xC0, // loop: JMP loop
            0x00, 0x00, 0x00, 0x00, 0x00, // padding to $C01A
            0xE6, 0x02, // handler: INC $02
            0xAD, 0x0D, 0xDC, // LDA $DC0D
            0x68, 0xA8, 0x68, 0xAA, 0x68, 0x40, // PLA; TAY; PLA; TAX; PLA; RTI
        ];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let (rises, taken) = count_irqs(&mut m, 4);
        let gaps: Vec<u64> = rises.windows(2).map(|w| w[1] - w[0]).collect();
        assert_eq!(gaps, [0x4026; 3]);
        assert_eq!(taken, 4);
        assert_eq!(m.bus.mem.ram.read8(0x02), 4);
        assert_eq!((m.cpu.a, m.cpu.x, m.cpu.y, m.cpu.s), (0x55, 0x66, 0x77, 0xFF));
    }

    /// Runs until CIA 1's /IRQ has gone low `n` times, and 200 cycles more: the cycles it went
    /// low on, and how many IRQ sequences the CPU took.
    fn count_irqs(m: &mut C64, n: usize) -> (Vec<u64>, usize) {
        let mut t = Trace::default();
        let (mut rises, mut taken, mut after) = (vec![], 0, 0);
        while after < 200 {
            let was = m.bus.cia1.irq;
            m.tick(&mut t);
            if m.bus.cia1.irq && !was {
                rises.push(m.cycle());
            }
            taken += (m.last_tick == Tick::Interrupt { vector: stub::IRQ_ENTRY }) as usize;
            after += (rises.len() >= n) as u32;
        }
        (rises, taken)
    }

    #[test]
    fn the_default_handlers_return_and_brk_goes_on() {
        // BRK (and its padding byte); INC $03; JMP *
        let mut m = C64::new(&prg(&[0x00, 0xEA, 0xE6, 0x03, 0x4C, 0x04, 0xC0]), Roms::default()).unwrap();
        to_program(&mut m);
        run(&mut m, 200);
        assert_eq!((m.bus.mem.ram.read8(0x03), m.cpu.s), (1, 0xFF));
        // the default IRQ handler acknowledges CIA 1: the IRQs keep coming, the program keeps running
        let (_, taken) = count_irqs(&mut m, 3);
        assert_eq!((taken, m.cpu.s, m.bus.mem.ram.read8(0x03)), (3, 0xFF, 1));
    }

    /// CIA 2's timer pulls NMI; the default NMINV handler acknowledges it, so each underflow is an
    /// edge again.
    #[test]
    fn cia2_makes_nmis() {
        let code = [
            0xA9, 0xE7, 0x8D, 0x04, 0xDD, // LDA #$E7; STA $DD04
            0xA9, 0x03, 0x8D, 0x05, 0xDD, // LDA #$03; STA $DD05: $03E7, 1000 cycles
            0xA9, 0x81, 0x8D, 0x0D, 0xDD, // LDA #$81; STA $DD0D
            0xA9, 0x11, 0x8D, 0x0E, 0xDD, // LDA #$11; STA $DD0E
            0x4C, 0x14, 0xC0, // JMP *
        ];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let mut t = Trace::default();
        let (mut rises, mut taken) = (vec![], 0);
        for _ in 0..5600 {
            let was = m.bus.cia2.irq;
            m.tick(&mut t);
            if m.bus.cia2.irq && !was {
                rises.push(m.cycle());
            }
            taken += (m.last_tick == Tick::Interrupt { vector: stub::NMI_ENTRY }) as usize;
        }
        assert_eq!((rises.len(), taken), (5, 5));
        assert!(rises.windows(2).all(|w| w[1] - w[0] == 1000));
        assert_eq!(m.cpu.s, 0xFF);
    }

    /// The CPU's write starting the timer, then the IRQ line: latch 5, so the underflow is at the
    /// end of the cycle 7 after the write (the load and the start a cycle late, 5 counts to 0, the
    /// underflow), and the line a cycle after that.
    #[test]
    fn the_irq_line_follows_the_cpus_write_by_the_documented_delays() {
        let code = [
            0x78, // SEI
            0xA9, 0x7F, 0x8D, 0x0D, 0xDC, 0xAD, 0x0D, 0xDC, // no CIA 1 IRQ, none pending
            0xA9, 0x05, 0x8D, 0x04, 0xDC, 0xA9, 0x00, 0x8D, 0x05, 0xDC, // latch 5
            0xA9, 0x81, 0x8D, 0x0D, 0xDC, // timer A's IRQ on
            0xA9, 0x19, 0x8D, 0x0E, 0xDC, // one-shot, loaded, started
            0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0x4C, 0x25, 0xC0,
        ];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let mut t = Trace::default();
        let mut write = None;
        let mut line = vec![];
        for _ in 0..100 {
            let c = m.cycle();
            m.tick(&mut t);
            if m.cpu.last.kind == BusKind::Write && m.cpu.last.addr == 0xDC0E {
                write = Some(c);
            }
            if let Some(w) = write {
                line.push((c - w, m.bus.cia1.icr, m.bus.cia1.irq));
            }
        }
        assert_eq!(&line[6..10], &[(6, 0, false), (7, 1, false), (8, 1, true), (9, 1, true)]);
    }

    #[test]
    fn text_s_writes_the_screen_ram() {
        let src = include_str!("../../../../examples/c64/text.s");
        let out = assemble_str(src, "c64", &NoFs).unwrap_or_else(|f| panic!("{}", f.render()));
        let mut m = C64::new(&out.bytes, Roms::default()).unwrap();
        assert_eq!(m.start, 2061);
        let mut t = Trace::default();
        while m.bus.vic.frame_count < 10 {
            m.tick(&mut t);
            assert!(m.take_stop().is_none());
        }
        let ram = m.bus.mem.ram.bytes();
        let screen_codes = |s: &str| -> Vec<u8> { s.bytes().map(|b| if b >= 0x40 { b & 0x3F } else { b }).collect() };
        let title = screen_codes("COMMODORE 64 TEXT MODE: 40 X 25");
        assert_eq!(&ram[0x0400 + 40 + 4..][..title.len()], &title[..]);
        assert_eq!(m.bus.mem.colour.read8(40 + 4), 1, "the title in white");
        // the 256 characters, 32 a row from row 10, column 4
        assert!((0..256).all(|c| ram[0x0400 + (10 + c / 32) * 40 + 4 + c % 32] == c as u8));
        assert_eq!((m.peek(0xD020) & 15, m.peek(0xD021) & 15), (0, 11));
        // the rainbow row's colours move once a frame
        let row5: Vec<u8> = m.bus.mem.colour.bytes()[200..240].to_vec();
        while m.bus.vic.frame_count < 11 {
            m.tick(&mut t);
        }
        assert_ne!(&m.bus.mem.colour.bytes()[200..240], &row5[..]);
        // the picture: the title's T, bit 7 first, in white on dark grey
        let p = m.picture();
        let px = |x: usize, y: usize| &p[(y * timing::VISIBLE_WIDTH + x) * 3..][..3];
        assert_eq!(px(0, 0), vic::PALETTE[0], "the border");
        // the window's X $18 is 48 pixels into the visible area ($1E0), its line $33 is 35 lines
        let (x0, y0) = (48 + 4 * 8, 0x33 - timing::VISIBLE_Y + 8);
        for x in 0..8 {
            let on = m.bus.mem.chargen[(b'C' & 0x3F) as usize * 8] & 0x80 >> x != 0;
            assert_eq!(px(x0 + x, y0), vic::PALETTE[if on { 1 } else { 11 }]);
        }
    }

    /// The stalled cycles in each line of a frame, from the line the machine is in.
    fn stalls_per_line(m: &mut C64) -> Vec<u32> {
        let mut t = Trace::default();
        let mut per_line = vec![0; 312];
        while m.bus.vic.cycle != 1 {
            m.tick(&mut t);
        }
        for _ in 0..timing::CYCLES_PER_FRAME {
            let line = m.bus.vic.line as usize;
            m.tick(&mut t);
            per_line[line] += matches!(m.last_tick, Tick::Stalled { .. }) as u32;
        }
        per_line
    }

    #[test]
    fn a_badline_takes_43_cycles_from_a_reading_cpu() {
        // SEI; loop: LDA $C100; JMP loop: every cycle a read
        let mut m = C64::new(&prg(&[0x78, 0xAD, 0x00, 0xC1, 0x4C, 0x01, 0xC0]), Roms::default()).unwrap();
        to_program(&mut m);
        let per_line = stalls_per_line(&mut m);
        for (line, &n) in per_line.iter().enumerate() {
            let badline = (0x30..=0xF7).contains(&line) && line & 7 == 3;
            assert_eq!(n, if badline { 43 } else { 0 }, "line ${line:X}");
        }
        // with writes in the loop (INC $C100: 2 of its 6 cycles), BA can fall while the CPU
        // writes: it goes on writing, and loses fewer, never fewer than the 40 c-accesses
        let mut m = C64::new(&prg(&[0x78, 0xEE, 0x00, 0xC1, 0x4C, 0x01, 0xC0]), Roms::default()).unwrap();
        to_program(&mut m);
        let per_line = stalls_per_line(&mut m);
        let badlines: Vec<u32> = (0x33..=0xF7).step_by(8).map(|l| per_line[l]).collect();
        assert!(badlines.iter().all(|&n| (40..=43).contains(&n)), "{badlines:?}");
        assert!(badlines.iter().any(|&n| n < 43), "{badlines:?}");
    }

    /// The cycles a sprite's DMA takes from a CPU that only reads, per line: BA low from 3 cycles
    /// before its p-access to the cycle after (Bauer §3.6.3's diagrams), so 5 for one sprite and 2
    /// more for the next one's when they follow each other (sprites 0-2 in cycles 55-63, 3-7 in
    /// 61-10); 19 for all 8.
    #[test]
    fn sprite_dma_takes_its_cycles_from_a_reading_cpu() {
        const COMBINATIONS: [(u8, u32); 8] =
            [(0x01, 5), (0x02, 5), (0x80, 5), (0x03, 7), (0x07, 9), (0x05, 9), (0x09, 10), (0xFF, 19)];
        for (enabled, per_line) in COMBINATIONS {
            let mut m = C64::new(&prg(&[0x78, 0xAD, 0x00, 0xC1, 0x4C, 0x01, 0xC0]), Roms::default()).unwrap();
            to_program(&mut m);
            // no badlines (DEN off); the enabled sprites at Y $80
            m.bus.vic.write(0x11, 0x0B);
            for n in 0..8 {
                m.bus.vic.write(2 * n + 1, 0x80);
            }
            m.bus.vic.write(0x15, enabled);
            let mut t = Trace::default();
            while m.bus.vic.line != 0x100 {
                m.tick(&mut t);
            }
            let per_frame: u32 = stalls_per_line(&mut m).iter().sum();
            assert_eq!(per_frame, 21 * per_line, "sprites {enabled:08b}");
        }
    }

    /// Bauer §3.14.6: a badline made mid-line (here by a YSCROLL write in line $3A) pulls BA, and
    /// for the 3 cycles before the VIC has the bus its c-accesses read $FF as the screen code and
    /// the low nibble of the CPU's next opcode as the colour (the CPU, held, puts its address out).
    #[test]
    fn a_late_badline_reads_ff_and_the_next_opcode() {
        #[rustfmt::skip]
        let code = [
            0x78, // SEI
            0xAD, 0x12, 0xD0, 0xC9, 0x3A, 0xD0, 0xF9, // wait: LDA $D012; CMP #$3A; BNE wait
            0xA9, 0x1A, // LDA #$1A: DEN, 25 rows, YSCROLL 2
            0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, 0xEA, // 20 cycles into the line
            0x8D, 0x11, 0xD0, // STA $D011: line $3A is a badline from the next cycle
            0x18, // CLC, the next opcode: $18, colour 8
            0x4C, 0x18, 0xC0, // JMP *
        ];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let mut t = Trace::default();
        while (m.bus.vic.line, m.bus.vic.cycle) != (0x3B, 1) {
            m.tick(&mut t);
        }
        // the stub left the screen spaces ($20) in light blue (14)
        let late: Vec<usize> = (0..40).filter(|&i| m.bus.vic.matrix[i] == 0x8FF).collect();
        assert_eq!(late.len(), 3, "{:03X?}", m.bus.vic.matrix);
        assert_eq!(late[2] - late[0], 2);
        assert!(m.bus.vic.matrix[late[2] + 1..].iter().all(|&c| c == 0xE20));
    }

    #[test]
    fn the_raster_irq_reaches_the_cpu() {
        // SEI; no CIA IRQ; raster line $80; its IRQ on; CINV = handler; CLI; JMP *
        // handler: LDA $D012; STA $02; LDA #1; STA $D019; then the KERNAL's return
        #[rustfmt::skip]
        let code = [
            0x78, 0xA9, 0x7F, 0x8D, 0x0D, 0xDC, 0xAD, 0x0D, 0xDC, // $C000
            0xA9, 0x80, 0x8D, 0x12, 0xD0, 0xA9, 0x1B, 0x8D, 0x11, 0xD0, // $C009
            0xA9, 0x01, 0x8D, 0x1A, 0xD0, // $C013
            0xA9, 0x26, 0x8D, 0x14, 0x03, 0xA9, 0xC0, 0x8D, 0x15, 0x03, // $C018
            0x58, 0x4C, 0x23, 0xC0, // $C022: CLI; JMP *
            0xAD, 0x12, 0xD0, 0x85, 0x02, 0xA9, 0x01, 0x8D, 0x19, 0xD0, // $C026
            0x4C, stub::IRQ_RETURN as u8, (stub::IRQ_RETURN >> 8) as u8, // JMP irq_return
        ];
        let mut m = C64::new(&prg(&code), Roms::default()).unwrap();
        to_program(&mut m);
        let mut t = Trace::default();
        // the cycle the VIC raises IRQ and the cycle the CPU starts its sequence
        let (mut raised, mut taken) = (None, None);
        while taken.is_none() {
            let was = m.bus.vic.irq();
            let at = (m.bus.vic.line, m.bus.vic.cycle);
            m.tick(&mut t);
            if m.bus.vic.irq() && !was {
                raised = Some(at);
            }
            if m.last_tick == (Tick::Interrupt { vector: stub::IRQ_ENTRY }) {
                taken = Some(at);
            }
        }
        assert_eq!(raised, Some((0x80, 1)), "at the end of line $80's first cycle");
        // the CPU sees the line from cycle 2; JMP * polls it on its third cycle, so the 7-cycle
        // sequence ends in cycle 9 to 11: here the JMP ended in cycle 1, just too early
        assert_eq!(taken, Some((0x80, 11)));
        run(&mut m, 200);
        assert_eq!(m.bus.mem.ram.read8(0x02), 0x80);
    }

    #[test]
    fn a_jam_halts_the_machine() {
        let mut m = C64::new(&prg(&[0xEA, 0x02]), Roms::default()).unwrap();
        to_program(&mut m);
        run(&mut m, 30);
        assert_eq!(m.halted().as_deref(), Some("JAM opcode 02 at C001"));
        assert!(matches!(m.take_stop(), Some(Stop::Error(_))));
        let c = m.cycle();
        run(&mut m, 10);
        assert_eq!(m.cycle(), c, "halted");
    }

    #[test]
    fn save_and_restore_continue_identically() {
        // INC $D020; LDA $DC0D; INC $C100; JMP $C000, with the CIA's IRQs and the TOD running
        let p = prg(&[0xEE, 0x20, 0xD0, 0xAD, 0x0D, 0xDC, 0xEE, 0x00, 0xC1, 0x4C, 0x00, 0xC0]);
        let mut a = C64::new(&p, Roms::default()).unwrap();
        run(&mut a, 33_333);
        a.input(1, 10 | keyboard::KEY_DOWN);
        a.input(0, 0x10);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut c = C64::new(&p, Roms::default()).unwrap();
        let mut rd = Reader::new(&w.buf);
        c.restore(&mut rd);
        assert!(rd.done());
        for (mc, ma) in c.memories_mut().into_iter().zip(a.memories()) {
            mc.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), c.state_hash());
        run(&mut a, 60_000);
        run(&mut c, 60_000);
        assert_eq!(a.state_hash(), c.state_hash());
    }

    #[test]
    fn the_file_and_the_roms_are_checked() {
        assert!(C64::new(&[0x01], Roms::default()).is_err());
        assert!(C64::new(&[0xFF, 0xFF, 1, 2], Roms::default()).err().unwrap().contains("past $FFFF"));
        let bad = Roms { kernal: Some(&[0; 100]), ..Default::default() };
        assert!(C64::new(&prg(&[]), bad).err().unwrap().contains("KERNAL"));
        let bad = Roms { chargen: Some(&[0; 2048]), ..Default::default() };
        assert!(C64::new(&prg(&[]), bad).is_err());
        // Commodore's KERNAL is used as given: its reset vector
        let mut kernal = vec![0xEA; 0x2000];
        kernal[0x1FFC..0x1FFE].copy_from_slice(&[0x00, 0xE0]);
        let chargen = vec![0x7F; 0x1000];
        let roms = Roms { kernal: Some(&kernal), chargen: Some(&chargen), ..Default::default() };
        let mut m = C64::new(&prg(&[0xEA]), roms).unwrap();
        run(&mut m, 9);
        assert_eq!(m.cpu.running.pc, 0xE000);
        assert_eq!(m.bus.mem.vic_read(0, 0x1000), 0x7F);
        assert_eq!(m.bus.mem.ram.read8(0xC000), 0xEA);
        assert!(m.real_kernal);
    }

    #[test]
    fn inputs_reach_cia1() {
        let mut m = C64::new(&prg(&[0x4C, 0x00, 0xC0]), Roms::default()).unwrap();
        to_program(&mut m);
        m.input(0, 0x04); // joystick 2 left
        m.input(2, 0x01); // joystick 1 up
        m.bus.cia1.pra = 0xFF;
        assert_eq!((m.peek(0xDC00), m.peek(0xDC01)), (0xFB, 0xFE));
        m.input(0, 0);
        m.input(2, 0);
        m.input(1, 63 | keyboard::KEY_DOWN); // RUN/STOP: column 7, row 7
        m.bus.cia1.pra = 0x7F;
        assert_eq!(m.peek(0xDC01), 0x7F);
        m.input(1, 63);
        assert_eq!(m.peek(0xDC01), 0xFF);
    }
}
