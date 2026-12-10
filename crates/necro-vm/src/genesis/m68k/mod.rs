//! The Mega Drive's 68000, clock by clock. Each instruction (and reset, and each exception's
//! processing) is a program: a list of bus cycles, idle clocks and computations the sequencer
//! steps through one clock a tick. A bus cycle takes `BUS_CYCLE` clocks: the address goes out on
//! the first, DTACK is sampled on `DTACK_CLOCK` and on every wait clock after it, and the cycle
//! ends on the clock after the bus answered. Another master (the VDP's DMA) that asserts BR gets
//! the bus as soon as no bus cycle runs (`bus_granted`); the 68000 goes on with its internal
//! clocks, and before starting a bus cycle it checks BR and waits on the cycle's first clock
//! until the bus comes back. TAS's read-modify-write is the exception: the 68000
//! keeps the bus from its read to its write (AS stays asserted), so the write never yields to BR,
//! and the bus lane shows the pair as one span.
//!
//! The prefetch queue is IRD (the opcode being executed) and IRC (the word after it). `Np`
//! fetches the word at PC into IRC; `Ir` moves IRC into IRD, which is how the next instruction's
//! opcode gets latched before the current one ends.
//!
//! When a program ends, the 68000 takes, in this order: a trace (the instruction began with T
//! set), an interrupt (IPL above the mask, or level 7 on its rising edge), STOP's wait, or the
//! instruction in IRD. Exceptions and interrupts are programs too (`exceptions.rs`).

pub mod bus;
pub mod disasm;
pub mod ea;
pub mod exceptions;
pub mod exec;
#[cfg(test)]
pub mod testbus;

use self::bus::{Access, CpuBus, Kind, Reply};
use self::exceptions::SR_T;
use super::timing::{DTACK_CLOCK, RESET_IDLE};
use crate::{Component, Lane, Reader, Trace, Writer};
use std::sync::OnceLock;

/// The size of one bus cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sz {
    Byte,
    Word,
}

/// Where a bus op's address comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The temporary address `t.ea` plus a byte offset (2 for a long's low word).
    Ea(u8),
    /// `t.vec` plus a byte offset, in data space: an exception's vector, which the SingleStepTests
    /// vectors read with FC 5.
    Vector(u8),
    /// `t.vec` plus a byte offset, in program space: reset's SSP and PC, which the MC68000 manual's
    /// vector table puts in supervisor program space (FC 6).
    ProgVector(u8),
}

/// A step of a program. Bus ops take BUS_CYCLE clocks plus waits; Idle takes its clocks;
/// Do and Jump take none (the sequencer runs them at once and goes on to the next op).
#[derive(Clone, Copy)]
#[rustfmt::skip] // rustfmt spreads the struct variants over several lines
pub enum Op {
    /// The prefetch: IRC <- word at PC, PC += 2.
    Np,
    /// IRD <- IRC and `ird_pc = pc - 2`: the next instruction's opcode is latched. Every
    /// instruction program has exactly one, right before its last Np (a branch: after the Np that
    /// fetched the target's first word).
    Ir,
    /// A read into `t.data`'s low word (or byte), or with `hi` its high word.
    Read { at: At, sz: Sz, hi: bool },
    /// A write of `t.data`'s low word (or byte), or with `hi` its high word.
    Write { at: At, sz: Sz, hi: bool },
    /// The read and the write of TAS's read-modify-write cycle: no bus grant comes between them.
    RmwRead { at: At },
    RmwWrite { at: At },
    /// Interrupt acknowledge for the level of the `Program::Interrupt` running: reads the vector
    /// number into `t.data` (0xFFFF: autovector).
    Iack,
    Idle(u8),
    /// A computation with the registers and temporaries.
    Do(fn(&mut M68k)),
    /// Goes to op `to` when the condition holds.
    Jump(fn(&M68k) -> bool, u8),
}

/// What a program is, so its ops can be rebuilt after a restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Reset,
    Instr(u16),
    /// An exception's processing, by vector number.
    Exception(u8),
    /// An interrupt's processing, by level: its vector comes from the IACK cycle.
    Interrupt(u8),
}

/// The temporaries a program works with.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Temps {
    pub ea: u32,
    pub data: u32,
    pub src: u32,
    pub count: u32,
    /// The vector's address in the table, for `At::Vector` and `At::ProgVector`.
    pub vec: u32,
    /// An exception's frame: the PC and SR it pushes; for an address error, the opcode in IRD,
    /// the access's 32-bit address and the status word.
    pub pc: u32,
    pub sr: u32,
    pub ir: u32,
    pub fault: u32,
    pub status: u32,
}

/// The wait causes the 68000 and the buses give, so `waiting` can be saved as an index. A cause
/// missing here can't be saved: add it.
const CAUSES: &[&str] = &[BUS_GRANTED, "test", STOPPED, VPA, VDP_FIFO_FULL, VDP_READ, REFRESH, Z80_BANK, Z80_VDP_PORT];

/// The cause shown while STOP waits for an interrupt or a trace.
pub const STOPPED: &str = "stopped";

/// The cause the Mega Drive's bus gives while an IACK cycle, answered with VPA, waits for the E
/// clock.
pub const VPA: &str = "IACK answered with VPA: waiting for the E clock";

/// The cause the Mega Drive's bus gives while a write to the VDP's data port waits for room in
/// the FIFO.
pub const VDP_FIFO_FULL: &str = "VDP FIFO full";

/// The cause the Mega Drive's bus gives while an access to ROM or work RAM waits for a DRAM
/// refresh.
pub const REFRESH: &str = "DRAM refresh (estimate)";

/// The cause the Mega Drive's bus gives while a read of the VDP's data port waits for the FIFO
/// to empty and the read-ahead to read its word.
pub const VDP_READ: &str = "VDP read";

/// The cause shown while another master holds the bus.
pub const BUS_GRANTED: &str = "bus granted to DMA";

/// The cause the Mega Drive's bus gives while the Z80's bank window holds the 68000's bus.
pub const Z80_BANK: &str = "Z80 bank access";

/// The cause the Mega Drive's bus gives while a Z80 access to the VDP's ports ($7F00-$7F1F)
/// holds the 68000's bus.
pub const Z80_VDP_PORT: &str = "Z80 VDP port access";

/// SR's bits the 68000 has: T, S, I2-I0, X, N, Z, V, C.
const SR_MASK: u16 = 0xA71F;
const SR_S: u16 = 0x2000;

/// The program's ops: instructions are decoded once, on first use, and kept.
fn program(p: Program) -> &'static [Op] {
    static INSTR: OnceLock<Vec<OnceLock<Box<[Op]>>>> = OnceLock::new();
    static EXCEPTION: OnceLock<Vec<OnceLock<Box<[Op]>>>> = OnceLock::new();
    static INTERRUPT: OnceLock<Box<[Op]>> = OnceLock::new();
    static RESET: OnceLock<Box<[Op]>> = OnceLock::new();
    match p {
        Program::Reset => RESET.get_or_init(reset_program),
        Program::Instr(op) => INSTR.get_or_init(|| (0..0x10000).map(|_| OnceLock::new()).collect())[op as usize]
            .get_or_init(|| exec::decode(op).into_boxed_slice()),
        Program::Exception(v) => EXCEPTION.get_or_init(|| (0..256).map(|_| OnceLock::new()).collect())[v as usize]
            .get_or_init(|| exceptions::program(v).into_boxed_slice()),
        Program::Interrupt(_) => INTERRUPT.get_or_init(|| exceptions::interrupt_program().into_boxed_slice()),
    }
}

/// Reset: supervisor mode with interrupts masked, SSP from $000000, PC from $000004, then the
/// prefetch queue is filled.
fn reset_program() -> Box<[Op]> {
    let mut ops = vec![];
    if RESET_IDLE != 0 {
        ops.push(Op::Idle(RESET_IDLE));
    }
    ops.extend([
        Op::Do(|c| {
            c.set_sr((c.sr | SR_S | 0x0700) & !SR_T);
            c.t.vec = 0;
        }),
        Op::Read { at: At::ProgVector(0), sz: Sz::Word, hi: true },
        Op::Read { at: At::ProgVector(2), sz: Sz::Word, hi: false },
        Op::Do(|c| c.a[7] = c.t.data),
        Op::Read { at: At::ProgVector(4), sz: Sz::Word, hi: true },
        Op::Read { at: At::ProgVector(6), sz: Sz::Word, hi: false },
        Op::Do(|c| c.pc = c.t.data),
        Op::Np,
        Op::Ir,
        Op::Np,
    ]);
    ops.into_boxed_slice()
}

/// The 68000: its registers, its prefetch queue, the program it is stepping through and the bus
/// cycle in progress. `tick` runs one clock against a `CpuBus`.
pub struct M68k {
    pub d: [u32; 8],
    /// a[7] is the active stack pointer; the inactive one is in `usp` or `ssp`.
    pub a: [u32; 8],
    pub usp: u32,
    pub ssp: u32,
    pub sr: u16,
    /// The address the next prefetch reads (two words past the start of IRD's instruction).
    pub pc: u32,
    pub ird: u16,
    pub irc: u16,
    /// The address of the instruction in IRD (for the trace, the panels and `retired`).
    pub ird_pc: u32,
    /// What finished on the last tick: an instruction's address. An instruction that raises an
    /// exception (TRAP, CHK, an address error, ...) retires when the exception's processing ends,
    /// with the handler's first opcode in IRD: a step over it stops in the handler, and it counts
    /// once. An interrupt or a trace retires nothing.
    pub retired: Option<u32>,
    /// The exception taken on the last tick (its handler's address read): its vector and the
    /// address it was taken at (the instruction that raised it, or for an interrupt or a trace the
    /// one that would have run next), 24 bits.
    pub last_exception: Option<(u8, u32)>,
    /// The bus cycle in progress, for the panels: (access, clocks into it).
    pub current: Option<(Access, u8)>,
    /// The last wait's cause, while waiting; `STOPPED` after a STOP, until an interrupt, a trace
    /// or a reset.
    pub waiting: Option<&'static str>,
    pub halted: Option<String>,
    pub t: Temps,
    /// IPL2-IPL0 as sampled on the last tick, and a level 7 that rose and is not taken yet (level 7
    /// is taken on its rising edge, whatever the mask).
    ipl: u8,
    nmi: bool,
    /// The running instruction began with T set: a trace exception follows it.
    tracing: bool,
    /// The exception's processing running was raised by an instruction, which retires at its end.
    from_instr: bool,
    /// The program running, the op it is on and the clocks spent in that op.
    prog: Program,
    op: usize,
    clock: u8,
    /// The bus answered Ready: the bus op ends on the next clock.
    ready: bool,
    /// The program has not had its first clock yet.
    fresh: bool,
    /// The address of the instruction the program runs (what `retired` reports).
    instr_pc: u32,
    /// The cycle of the program's first clock, and of the bus cycle's (trace keys).
    prog_start: u64,
    bus_start: u64,
}

impl Default for M68k {
    fn default() -> Self {
        Self::new()
    }
}

impl M68k {
    /// A 68000 at power-on, about to run its reset: supervisor mode, interrupts masked (SR 2700h),
    /// the registers clear; the reset program reads SSP and PC from the vectors at 0.
    pub fn new() -> M68k {
        M68k {
            d: [0; 8],
            a: [0; 8],
            usp: 0,
            ssp: 0,
            sr: 0x2700,
            pc: 0,
            ird: 0,
            irc: 0,
            ird_pc: 0,
            retired: None,
            current: None,
            waiting: None,
            halted: None,
            last_exception: None,
            t: Temps::default(),
            ipl: 0,
            nmi: false,
            tracing: false,
            from_instr: false,
            prog: Program::Reset,
            op: 0,
            clock: 0,
            ready: false,
            fresh: true,
            instr_pc: 0,
            prog_start: 0,
            bus_start: 0,
        }
    }

    /// Starts the reset program: SSP from $000000, PC from $000004, then two prefetches.
    pub fn reset(&mut self) {
        self.halted = None;
        self.tracing = false;
        self.from_instr = false;
        self.start(Program::Reset);
    }

    /// For the vector tests: start executing `ird` with `irc` queued; `pc` is the address IRD's
    /// instruction starts at.
    pub fn begin_at(&mut self, pc: u32, ird: u16, irc: u16) {
        self.ird = ird;
        self.irc = irc;
        self.ird_pc = pc;
        self.pc = pc.wrapping_add(4);
        self.start(Program::Instr(ird));
    }

    /// Another master may use the bus now (BG). As in the MC68000 manual's bus arbitration, the
    /// 68000 grants a bus request as soon as no bus cycle of its own is running, and goes on with
    /// its internal clocks (idle clocks, a division's steps) while the other master has the bus;
    /// it stops only when it reaches a bus cycle (`BUS_GRANTED`). The exception is TAS: from its
    /// read to its write the bus stays the 68000's. ESTIMATE: no latency between BR and BG
    /// (`timing.rs`).
    pub fn bus_granted(&self) -> bool {
        if self.current.is_some() {
            return false;
        }
        let ops = program(self.prog);
        let (done, ahead) = ops.split_at(self.op.min(ops.len()));
        let in_tas = done.iter().any(|o| matches!(o, Op::RmwRead { .. }))
            && ahead.iter().any(|o| matches!(o, Op::RmwWrite { .. }));
        !in_tas
    }

    /// STOP is waiting for an interrupt.
    pub fn stopped(&self) -> bool {
        self.waiting == Some(STOPPED)
    }

    /// The opcode of the instruction whose program is running, None during reset or an
    /// exception's processing. Not IRD: once the program's `Ir` has run, IRD holds the next
    /// instruction's opcode.
    pub fn opcode(&self) -> Option<u16> {
        match self.prog {
            Program::Instr(op) => Some(op),
            _ => None,
        }
    }

    /// The address of the instruction whose program is running (while `opcode()` is Some), 32 bits.
    pub fn instr_pc(&self) -> u32 {
        self.instr_pc
    }

    /// The processing running, for the panels: "reset", an exception's or an interrupt's name
    /// ("level 6 interrupt"); None while an instruction runs.
    pub fn processing(&self) -> Option<String> {
        match self.prog {
            Program::Instr(_) => None,
            Program::Reset => Some("reset".to_string()),
            _ => Some(self.program_name()),
        }
    }

    /// The running instruction's `Ir` has run: IRD holds the next instruction's opcode, at
    /// `ird_pc` (which is the running one's own address for a branch to itself).
    pub fn next_latched(&self) -> bool {
        let ops = program(self.prog);
        matches!(self.prog, Program::Instr(_)) && ops[..self.op.min(ops.len())].iter().any(|o| matches!(o, Op::Ir))
    }

    pub fn supervisor(&self) -> bool {
        self.sr & SR_S != 0
    }

    /// Writes SR, swapping A7 with USP/SSP when S changes.
    pub fn set_sr(&mut self, v: u16) {
        let v = v & SR_MASK;
        if (v ^ self.sr) & SR_S != 0 {
            if self.supervisor() {
                self.ssp = self.a[7];
                self.a[7] = self.usp;
            } else {
                self.usp = self.a[7];
                self.a[7] = self.ssp;
            }
        }
        self.sr = v;
    }

    fn start(&mut self, p: Program) {
        self.prog = p;
        self.op = 0;
        self.clock = 0;
        self.ready = false;
        self.fresh = true;
        self.current = None;
        self.waiting = None;
        if let Program::Instr(_) = p {
            self.instr_pc = self.ird_pc;
            self.tracing = self.sr & SR_T != 0;
        }
    }

    /// One clock.
    pub fn tick(&mut self, bus: &mut impl CpuBus, trace: &mut Trace, cycle: u64) {
        self.retired = None;
        self.last_exception = None;
        let ipl = bus.ipl() & 7;
        if ipl == 7 && self.ipl != 7 {
            self.nmi = true;
        }
        self.ipl = ipl;
        if self.halted.is_none() {
            self.clock_once(bus, trace, cycle);
        }
        if let Some((v, _)) = self.last_exception {
            trace.point(Lane::Exception, cycle, "exception", || self.exception_text(v));
        }
    }

    fn clock_once(&mut self, bus: &mut impl CpuBus, trace: &mut Trace, cycle: u64) {
        if self.stopped() {
            match self.interrupt_level() {
                // the processing starts on this clock
                Some(level) => self.interrupt(level),
                None => {
                    self.wait(STOPPED, trace, cycle);
                    return;
                }
            }
        }
        if self.fresh {
            self.fresh = false;
            self.prog_start = cycle;
        }
        if let Program::Instr(op) = self.prog {
            trace.span(Lane::M68k, cycle, "instr", self.prog_start, || self.instr_text(op, bus));
        }
        if !self.run_free(cycle) {
            return;
        }
        if let Program::Exception(_) | Program::Interrupt(_) = self.prog {
            trace.span(Lane::Exception, cycle, "exception", self.prog_start, || self.program_name());
        }
        let ops = program(self.prog);
        let Some(&op) = ops.get(self.op) else {
            self.finish();
            return;
        };
        let done = match op {
            Op::Idle(n) => {
                self.clock += 1;
                self.clock >= n
            }
            _ => self.bus_clock(op, bus, trace, cycle),
        };
        if done {
            self.op += 1;
            self.clock = 0;
            self.ready = false;
            if self.run_free(cycle + 1) && self.op >= program(self.prog).len() {
                self.finish();
            }
        }
    }

    /// Runs the ops that take no clock, up to the next one that does or the program's end.
    /// False when one of them halted the 68000. A `Do` may start another program (see `raise`):
    /// the op index moves on before it runs and the ops are looked up again each step, so the
    /// new program goes on from its op 0, and its first clock is `next` (this tick's cycle when
    /// run before the tick's clocked op, the next one when run after it).
    fn run_free(&mut self, next: u64) -> bool {
        while let Some(&op) = program(self.prog).get(self.op) {
            match op {
                Op::Do(f) => {
                    self.op += 1;
                    f(self);
                    if self.halted.is_some() {
                        return false;
                    }
                    if self.fresh {
                        self.fresh = false;
                        self.prog_start = next;
                    }
                }
                Op::Jump(cond, to) => self.op = if cond(self) { to as usize } else { self.op + 1 },
                Op::Ir => {
                    self.ird = self.irc;
                    self.ird_pc = self.pc.wrapping_sub(2);
                    self.op += 1;
                }
                Op::Idle(0) => self.op += 1,
                _ => break,
            }
        }
        true
    }

    /// Leaves the program running for the processing of exception `vector`, from a `Do` (CHK,
    /// a division by zero, TRAP, TRAPV, a privilege violation, an illegal instruction, line A or
    /// F). The PC the frame pushes is worked out here, from where each raises: TRAP before its
    /// prefetch, TRAPV and CHK after it, a division by zero before it (all of them the next
    /// instruction's address), the others at the instruction itself.
    pub fn raise(&mut self, vector: u8) {
        use self::exceptions::*;
        self.t.pc = match vector {
            32..=47 => self.pc.wrapping_sub(2),
            TRAPV | CHK => self.pc.wrapping_sub(4),
            // the next instruction's address, as the MC68000 manual has it and BlastEm 1.0 and
            // MAME 0.276 do (tests/vm/genesis/exceptions.s); the vectors' one zero divisor stacks
            // the DIVU's own address, an exception in crates/necro-vm/tests/m68k_vectors.rs
            ZERO_DIVIDE => self.pc.wrapping_sub(2),
            _ => self.instr_pc,
        };
        self.enter_exception(vector);
    }

    /// Starts exception `vector`'s processing for the instruction running (or for an exception's
    /// processing that faulted, which keeps the instruction it was for).
    fn enter_exception(&mut self, vector: u8) {
        if let Program::Instr(_) = self.prog {
            self.from_instr = true;
        }
        if !exceptions::completes_instruction(vector) {
            self.tracing = false;
        }
        self.start(Program::Exception(vector));
    }

    /// A word access at an odd address: an address error, or while one is being processed a
    /// double bus fault, which halts the 68000.
    fn address_error(&mut self, op: Op, acc: &Access) {
        if self.prog == Program::Exception(exceptions::ADDRESS_ERROR) {
            self.halted =
                Some(format!("double bus fault: address error at {:06X} in an address error's processing", acc.addr));
            return;
        }
        let fault = match op {
            Op::Np => self.pc,
            Op::Read { at, .. } | Op::Write { at, .. } => match at {
                At::Ea(o) => self.t.ea.wrapping_add(o as u32),
                At::Vector(o) | At::ProgVector(o) => self.t.vec.wrapping_add(o as u32),
            },
            _ => acc.addr,
        };
        let read = acc.kind != Kind::Write;
        // the vectors: I/N is set for a prefetch, clear for an operand's access
        let not_instr = acc.kind == Kind::Fetch;
        // IR is the instruction's opcode, even once its `Ir` has moved the next one into IRD
        let ir = self.opcode().unwrap_or(self.ird);
        self.t.fault = fault;
        self.t.ir = ir as u32;
        self.t.status = (ir & 0xFFE0) as u32 | (read as u32) << 4 | (not_instr as u32) << 3 | acc.fc as u32;
        self.t.pc = self.pc.wrapping_sub(4);
        self.enter_exception(exceptions::ADDRESS_ERROR);
    }

    /// The interrupt level to take at an instruction's end: a level 7 that rose, or one above the
    /// mask.
    fn interrupt_level(&self) -> Option<u8> {
        if self.nmi {
            return Some(7);
        }
        (self.ipl > (self.sr >> 8 & 7) as u8).then_some(self.ipl)
    }

    /// The PC an interrupt or a trace pushes: the instruction that would run next (after a STOP,
    /// the one past it: STOP leaves IRD and `ird_pc` on itself).
    fn next_pc(&self) -> u32 {
        if self.stopped() {
            self.pc
        } else {
            self.ird_pc
        }
    }

    /// Starts an interrupt's processing.
    fn interrupt(&mut self, level: u8) {
        if level == 7 {
            self.nmi = false;
        }
        self.t.pc = self.next_pc();
        self.from_instr = false;
        self.start(Program::Interrupt(level));
    }

    /// Records the exception whose handler has just been read, for the breakpoints and the trace.
    fn taken(&mut self, vector: u8) {
        let at = if self.from_instr { self.instr_pc } else { self.t.pc };
        self.last_exception = Some((vector, at & 0xFF_FFFF));
    }

    /// The running exception's or interrupt's name.
    fn program_name(&self) -> String {
        match self.prog {
            Program::Interrupt(level) => format!("level {level} interrupt"),
            Program::Exception(v) => exceptions::name(v),
            _ => String::new(),
        }
    }

    /// The `68k` lane's text for the instruction running, `op`: its disassembly when the bus can
    /// peek at its extension words, else the opcode in hex. The opcode comes from the program, not
    /// from memory, which may have changed since it was fetched.
    pub fn instr_text(&self, op: u16, bus: &impl CpuBus) -> String {
        let pc = self.instr_pc;
        // the opcode itself needs no read: the word after it tells whether the bus can peek at all
        if bus.peek(pc.wrapping_add(2) & 0xFF_FFFF).is_none() {
            return format!("{op:04X}");
        }
        let word = |a: u32| if a == pc { op } else { bus.peek(a & 0xFF_FFFF).unwrap_or(0) };
        disasm::disasm(pc, &word).0
    }

    /// `TRAP #0 → 000400`, `level 6 interrupt → 000200`, `address error reading 002001`.
    fn exception_text(&self, vector: u8) -> String {
        if vector == exceptions::ADDRESS_ERROR {
            let rw = if self.t.status & 0x10 != 0 { "reading" } else { "writing" };
            format!("address error {rw} {:06X}", self.t.fault & 0xFF_FFFF)
        } else {
            format!("{} → {:06X}", self.program_name(), self.pc & 0xFF_FFFF)
        }
    }

    /// The last op of the program ended: an instruction retires (or the one an exception was
    /// raised by); then, in this order, a trace if the instruction began with T set, an interrupt
    /// above the mask (or a level 7 that rose), STOP's wait, or the instruction in IRD.
    fn finish(&mut self) {
        match self.prog {
            Program::Instr(_) => self.retired = Some(self.instr_pc),
            Program::Exception(_) | Program::Interrupt(_) if self.from_instr => {
                self.retired = Some(self.instr_pc);
                self.from_instr = false;
            }
            _ => {}
        }
        if self.tracing {
            self.tracing = false;
            self.t.pc = self.next_pc();
            self.from_instr = false;
            self.start(Program::Exception(exceptions::TRACE));
            return;
        }
        if let Some(level) = self.interrupt_level() {
            self.interrupt(level);
            return;
        }
        if self.stopped() {
            return;
        }
        self.start(Program::Instr(self.ird));
    }

    /// The access a bus op drives.
    fn access(&self, op: Op) -> Access {
        let s = self.supervisor();
        let data_fc = if s { 5 } else { 1 };
        let prog_fc = if s { 6 } else { 2 };
        let at = |at: At| {
            let (base, off) = match at {
                At::Ea(o) => (self.t.ea, o),
                At::Vector(o) | At::ProgVector(o) => (self.t.vec, o),
            };
            base.wrapping_add(off as u32) & 0xFF_FFFF
        };
        let half = |hi: bool| if hi { (self.t.data >> 16) as u16 } else { self.t.data as u16 };
        let (kind, addr, byte, fc, value, rmw) = match op {
            Op::Np => (Kind::Fetch, self.pc & 0xFF_FFFF, false, prog_fc, 0, false),
            Op::Read { at: a @ At::ProgVector(_), sz, .. } => (Kind::Read, at(a), sz == Sz::Byte, prog_fc, 0, false),
            Op::Read { at: a, sz, .. } => (Kind::Read, at(a), sz == Sz::Byte, data_fc, 0, false),
            Op::Write { at: a, sz: Sz::Byte, .. } => {
                (Kind::Write, at(a), true, data_fc, self.t.data as u16 & 0xFF, false)
            }
            Op::Write { at: a, sz: Sz::Word, hi } => (Kind::Write, at(a), false, data_fc, half(hi), false),
            Op::RmwRead { at: a } => (Kind::Read, at(a), true, data_fc, 0, true),
            Op::RmwWrite { at: a } => (Kind::Write, at(a), true, data_fc, self.t.data as u16 & 0xFF, true),
            // The level being acknowledged goes out on A3-A1, every other address line high.
            Op::Iack => {
                let Program::Interrupt(level) = self.prog else { unreachable!("an IACK outside an interrupt") };
                (Kind::Iack, 0xFF_FFF1 | ((level & 7) as u32) << 1, true, 7, 0, false)
            }
            _ => unreachable!("not a bus op"),
        };
        Access { kind, addr, byte, fc, value, rmw }
    }

    /// One clock of a bus op; true on its last clock.
    fn bus_clock(&mut self, op: Op, bus: &mut impl CpuBus, trace: &mut Trace, cycle: u64) -> bool {
        if self.clock == 0 && self.current.is_none() {
            // A word at an odd address is an address error, found before the cycle starts. Unlike a
            // raise from a Do, which runs the new program's op 0 on the same clock, this one spends
            // the clock: the exception's program starts on the next tick (and its idle clocks
            // count this one).
            let acc = self.access(op);
            if !acc.byte && acc.addr & 1 != 0 && acc.kind != Kind::Iack {
                self.address_error(op, &acc);
                return false;
            }
            // the write of a read-modify-write keeps the bus, and its span starts at the read
            let rmw_write = matches!(op, Op::RmwWrite { .. });
            if !rmw_write && bus.bus_requested() {
                self.wait(bus.bus_request_cause(), trace, cycle);
                return false;
            }
            self.waiting = None;
            if !rmw_write {
                self.bus_start = cycle;
            }
            self.current = Some((acc, 0));
        }
        let (acc, _) = self.current.expect("a bus cycle in progress");
        let clock = self.clock;
        self.current = Some((acc, clock));
        self.clock = clock.saturating_add(1);
        if self.ready {
            self.current = None;
            let value = match acc.kind {
                Kind::Fetch => self.irc,
                Kind::Write => acc.value,
                _ => self.t.data as u16,
            };
            let start = self.bus_start;
            match op {
                // TAS's read shows with its write, as one span
                Op::RmwRead { .. } => return true,
                Op::RmwWrite { .. } => trace.span(Lane::Bus, cycle, "tas", start, || format!("tas {:06X}", acc.addr)),
                _ => trace.span(Lane::Bus, cycle, kind_name(acc.kind), start, || bus_text(&acc, value)),
            }
            // The run was opened on this clock (its key is new): it spans the whole cycle.
            if trace.enabled {
                if let Some(r) = trace.runs.last_mut() {
                    r.from = start;
                }
            }
            return true;
        }
        if clock >= DTACK_CLOCK {
            match bus.access(&acc, trace, cycle) {
                Reply::Wait(cause) => self.wait(cause, trace, cycle),
                Reply::Ready(v) => {
                    self.waiting = None;
                    self.ready = true;
                    self.deliver(op, v);
                }
            }
        }
        false
    }

    fn wait(&mut self, cause: &'static str, trace: &mut Trace, cycle: u64) {
        self.waiting = Some(cause);
        let key = CAUSES.iter().position(|&c| c == cause).unwrap_or(usize::MAX) as u64;
        trace.span(Lane::Wait, cycle, "wait", key, || cause.to_string());
    }

    /// What a read brings in.
    fn deliver(&mut self, op: Op, v: u16) {
        match op {
            Op::Np => {
                self.irc = v;
                // PC has 32 bits; only A23-A1 go out (the vectors keep the high byte)
                self.pc = self.pc.wrapping_add(2);
            }
            Op::Read { sz: Sz::Byte, .. } | Op::RmwRead { .. } => {
                self.t.data = (self.t.data & !0xFF) | (v & 0xFF) as u32
            }
            Op::Read { sz: Sz::Word, hi: true, .. } => self.t.data = (self.t.data & 0xFFFF) | (v as u32) << 16,
            Op::Read { sz: Sz::Word, hi: false, .. } => self.t.data = (self.t.data & 0xFFFF_0000) | v as u32,
            Op::Iack => self.t.data = v as u32,
            _ => {}
        }
    }
}

/// A bus cycle's kind in words: fetch, read, write, iack.
pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Fetch => "fetch",
        Kind::Read => "read",
        Kind::Write => "write",
        Kind::Iack => "iack",
    }
}

/// `read.w FF0010 = 1234`: the cycle, its size, its address and the value it moved.
fn bus_text(a: &Access, value: u16) -> String {
    if a.byte {
        format!("{}.b {:06X} = {:02X}", kind_name(a.kind), a.addr, value & 0xFF)
    } else {
        format!("{}.w {:06X} = {:04X}", kind_name(a.kind), a.addr, value)
    }
}

impl Component for M68k {
    fn save(&self, w: &mut Writer) {
        for v in self.d.iter().chain(&self.a) {
            w.u32(*v);
        }
        w.u32(self.usp);
        w.u32(self.ssp);
        w.u16(self.sr);
        w.u32(self.pc);
        w.u16(self.ird);
        w.u16(self.irc);
        w.u32(self.ird_pc);
        w.opt_u32(self.retired);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
        w.bool(self.last_exception.is_some());
        let (v, at) = self.last_exception.unwrap_or((0, 0));
        w.u8(v);
        w.u32(at);
        w.u8(self.ipl);
        w.bool(self.nmi);
        w.bool(self.tracing);
        w.bool(self.from_instr);
        match self.prog {
            Program::Reset => w.u8(0),
            Program::Instr(op) => {
                w.u8(1);
                w.u16(op);
            }
            Program::Exception(v) => {
                w.u8(2);
                w.u8(v);
            }
            Program::Interrupt(level) => {
                w.u8(3);
                w.u8(level);
            }
        }
        w.u32(self.op as u32);
        w.u8(self.clock);
        w.bool(self.ready);
        let t = &self.t;
        for v in [t.ea, t.data, t.src, t.count, t.vec, t.pc, t.sr, t.ir, t.fault, t.status] {
            w.u32(v);
        }
        let cause = self.waiting.map(|c| CAUSES.iter().position(|&k| k == c).expect("a cause missing from CAUSES"));
        w.u8(cause.map_or(0xFF, |i| i as u8));
        w.bool(self.current.is_some());
        let none = Access { kind: Kind::Fetch, addr: 0, byte: false, fc: 0, value: 0, rmw: false };
        let (a, clock) = self.current.unwrap_or((none, 0));
        w.u8(a.kind as u8);
        w.u32(a.addr);
        w.bool(a.byte);
        w.u8(a.fc);
        w.u16(a.value);
        w.bool(a.rmw);
        w.u8(clock);
        w.bool(self.fresh);
        w.u32(self.instr_pc);
        w.u64(self.prog_start);
        w.u64(self.bus_start);
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in self.d.iter_mut().chain(&mut self.a) {
            *v = r.u32();
        }
        self.usp = r.u32();
        self.ssp = r.u32();
        self.sr = r.u16();
        self.pc = r.u32();
        self.ird = r.u16();
        self.irc = r.u16();
        self.ird_pc = r.u32();
        self.retired = r.opt_u32();
        let halted = r.bool();
        let text = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(text);
        let some = r.bool();
        let (v, at) = (r.u8(), r.u32());
        self.last_exception = some.then_some((v, at));
        self.ipl = r.u8();
        self.nmi = r.bool();
        self.tracing = r.bool();
        self.from_instr = r.bool();
        self.prog = match r.u8() {
            0 => Program::Reset,
            1 => Program::Instr(r.u16()),
            2 => Program::Exception(r.u8()),
            _ => Program::Interrupt(r.u8()),
        };
        self.op = r.u32() as usize;
        self.clock = r.u8();
        self.ready = r.bool();
        self.t = Temps {
            ea: r.u32(),
            data: r.u32(),
            src: r.u32(),
            count: r.u32(),
            vec: r.u32(),
            pc: r.u32(),
            sr: r.u32(),
            ir: r.u32(),
            fault: r.u32(),
            status: r.u32(),
        };
        self.waiting = CAUSES.get(r.u8() as usize).copied();
        let some = r.bool();
        let kind = [Kind::Fetch, Kind::Read, Kind::Write, Kind::Iack][r.u8() as usize];
        let a = Access { kind, addr: r.u32(), byte: r.bool(), fc: r.u8(), value: r.u16(), rmw: r.bool() };
        let clock = r.u8();
        self.current = some.then_some((a, clock));
        self.fresh = r.bool();
        self.instr_pc = r.u32();
        self.prog_start = r.u64();
        self.bus_start = r.u64();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::testbus::TestBus;
    use super::*;

    pub fn run(cpu: &mut M68k, bus: &mut TestBus, clocks: u64) {
        let mut t = Trace::default();
        for c in 0..clocks {
            cpu.tick(bus, &mut t, c);
        }
    }

    /// Runs until an exception's handler is read: its vector and the address it was taken at.
    pub fn exception(cpu: &mut M68k, bus: &mut TestBus) -> (u8, u32) {
        let mut t = Trace::default();
        for c in 1..10_000 {
            cpu.tick(bus, &mut t, c);
            if let Some(e) = cpu.last_exception {
                return e;
            }
        }
        panic!("no exception");
    }

    /// The clocks until the next instruction retires.
    pub fn clocks_to_retire(cpu: &mut M68k, bus: &mut TestBus) -> u64 {
        let mut t = Trace::default();
        for c in 1..10_000 {
            cpu.tick(bus, &mut t, c);
            if cpu.retired.is_some() {
                return c;
            }
        }
        panic!("never retired");
    }

    #[test]
    fn reset_loads_the_stack_pointer_and_pc_then_fills_the_prefetch_queue() {
        let mut bus = TestBus::default();
        bus.set_long(0, 0x00FF_FE00);
        bus.set_long(4, 0x0000_0200);
        bus.set_word(0x200, 0x4E71); // nop
        bus.set_word(0x202, 0x4E71);
        let mut cpu = M68k::new();
        cpu.reset();
        run(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.a[7], 0x00FF_FE00);
        assert!(cpu.supervisor());
        assert_eq!(cpu.sr & 0x0700, 0x0700, "interrupts masked");
        let reads: Vec<u32> = bus.log.iter().take(6).map(|l| l.1).collect();
        assert_eq!(reads, [0, 2, 4, 6, 0x200, 0x202], "vectors, then the two prefetches");
        let fcs: Vec<u8> = bus.log.iter().take(6).map(|l| l.3).collect();
        assert_eq!(fcs, [6; 6], "reset's vectors are read in supervisor program space");
    }

    #[test]
    fn a_nop_takes_four_clocks_and_one_prefetch() {
        let mut bus = TestBus::default();
        bus.set_word(0x1004, 0x4E71);
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4);
        assert_eq!(cpu.retired, Some(0x1000));
        assert_eq!(bus.log, [(Kind::Fetch, 0x1004, false, 6, 0x4E71)]);
        assert_eq!((cpu.ird, cpu.ird_pc, cpu.pc), (0x4E71, 0x1002, 0x1006));
    }

    #[test]
    fn a_wait_stretches_the_bus_cycle() {
        let mut bus = TestBus { waits: 3, ..Default::default() };
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 7);
    }

    #[test]
    fn a_bus_request_holds_the_next_bus_cycle() {
        let mut bus = TestBus { br: true, ..Default::default() };
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        run(&mut cpu, &mut bus, 50);
        assert!(bus.log.is_empty(), "no bus cycle while the bus is granted away");
        assert_eq!(cpu.waiting, Some("bus granted to DMA"));
        bus.br = false;
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4);
    }

    #[test]
    fn internal_clocks_go_on_while_another_master_has_the_bus() {
        // divu d1,d0: its idle clocks come before its one bus cycle, the closing prefetch
        let start = |cpu: &mut M68k| {
            cpu.d[0] = 100_000;
            cpu.d[1] = 7;
            cpu.begin_at(0x1000, 0x80C1, 0x4E71);
        };
        let (mut bus, mut cpu) = (TestBus::default(), M68k::new());
        start(&mut cpu);
        let alone = clocks_to_retire(&mut cpu, &mut bus);
        // the bus granted away for most of the division
        let held = alone - 8;
        let (mut bus, mut cpu) = (TestBus { br: true, ..Default::default() }, M68k::new());
        start(&mut cpu);
        run(&mut cpu, &mut bus, held);
        assert!(bus.log.is_empty());
        assert_eq!(cpu.waiting, None, "still dividing, not waiting for the bus");
        assert!(cpu.bus_granted());
        bus.br = false;
        assert_eq!(held + clocks_to_retire(&mut cpu, &mut bus), alone, "the division's clocks ran meanwhile");
        assert_eq!(cpu.d[0], 100_000 % 7 << 16 | 100_000 / 7);
    }

    #[test]
    fn save_and_restore_mid_instruction() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        run(&mut cpu, &mut bus, 2);
        let mut w = Writer::new();
        cpu.save(&mut w);
        let mut copy = M68k::new();
        copy.restore(&mut Reader::new(&w.buf));
        let mut bus2 = TestBus::default();
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), clocks_to_retire(&mut copy, &mut bus2));
        assert_eq!(bus.log, bus2.log);
    }

    #[test]
    fn a_do_can_hand_over_to_another_program_which_starts_at_its_op_0() {
        // Line 1111 raises exception 11 from a Do; the exception's program must run from its op 0
        // (which moves SP down past the frame) on the same clock.
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.begin_at(0x1000, 0xF000, 0x4E71);
        let mut t = Trace::on();
        cpu.tick(&mut bus, &mut t, 7);
        assert_eq!(cpu.prog, Program::Exception(11));
        assert_eq!(cpu.a[7], 0x7FFA, "op 0 ran");
        assert!(bus.log.is_empty());
        assert_eq!(cpu.prog_start, 7, "the processing starts on the raising clock");
    }

    #[test]
    fn the_trace_shows_the_instruction_its_bus_cycle_and_the_waits() {
        let mut bus = TestBus { waits: 2, ..Default::default() };
        bus.set_word(0x1004, 0x4E71);
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        let mut t = Trace::on();
        for c in 10..16 {
            cpu.tick(&mut bus, &mut t, c);
        }
        assert_eq!(cpu.retired, Some(0x1000));
        let run = |lane| t.runs.iter().find(|r| r.lane == lane).expect("a run");
        let instr = run(Lane::M68k);
        assert_eq!((instr.from, instr.to, instr.kind, instr.text.as_str()), (10, 15, "instr", "4E71"));
        let fetch = run(Lane::Bus);
        assert_eq!((fetch.from, fetch.to, fetch.kind), (10, 15, "fetch"));
        assert_eq!(fetch.text, "fetch.w 001004 = 4E71");
        let wait = run(Lane::Wait);
        assert_eq!((wait.from, wait.to, wait.text.as_str()), (12, 13, "test"));
    }

    #[test]
    fn the_instruction_is_disassembled_when_the_bus_can_peek() {
        // move.w $1234(a0),d0 at FFFF1000 (the PC keeps 32 bits, the bus sees 24)
        let mut bus = TestBus { peekable: true, ..Default::default() };
        bus.set_word(0xFF1000, 0x4E71); // what memory holds now: the opcode comes from the program
        bus.set_word(0xFF1002, 0x1234);
        let mut cpu = M68k::new();
        cpu.begin_at(0xFFFF_1000, 0x3028, 0x1234);
        let mut t = Trace::on();
        cpu.tick(&mut bus, &mut t, 0);
        assert_eq!(t.runs[0].text, "move.w $1234(a0),d0");
    }
}
