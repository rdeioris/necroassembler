//! A MOS 6502, cycle by cycle, standalone: it reaches its machine only through `Mos6502Bus`, so
//! the NES (a Ricoh 2A03), the Atari 2600 (a 6507: the same core on a 13-bit bus), the Apple II and
//! the C64 (a 6510: the same core, its I/O port in the machine) share it unchanged.
//!
//! **One tick is one cycle, and every cycle is exactly one bus access**, a read or a write, as on
//! the chip: the 6502 has no idle cycle, and the cycles an instruction doesn't need are dummy
//! reads (or, in a read-modify-write, the dummy write of the unmodified byte). `last` records each
//! cycle's access, the way the bus lane and the test vectors see it.
//!
//! **The sequencer.** An instruction is the `Next` program (the opcode fetch, then `Decode`) and
//! the opcode's program, a list of steps from `ops.rs`. Bus steps take a tick each; the steps
//! between them (computations, skips) run at once, at the end of the tick before; the interrupt
//! poll runs at the start of the tick it comes before (see below). The core's state is therefore
//! the program, the step index and a few latches (`opcode`, `addr`, `base`, `data`), and a
//! snapshot can be taken between any two cycles.
//!
//! **RDY.** When the bus holds RDY low, a read cycle doesn't happen: `tick` answers `Stalled` with
//! the address it holds and tries the same cycle on the next tick, with the same address. Write
//! cycles ignore RDY (the NMOS 6502 finishes them), so a run of writes goes on until the next read.
//!
//! **RESET** is a program of 7 cycles: two reads at PC, three dummy stack reads that take S down
//! by 3, and the vector's two bytes at $FFFC and $FFFD, I set. `new` and `reset` start it.
//!
//! **Interrupts**, after the NESdev wiki's "CPU interrupts" and Visual6502's notes on interrupt
//! timing:
//! - NMI is edge-triggered: its asserting edge is latched every cycle into `nmi_pending`, which
//!   stays set until an NMI is taken (or RESET). IRQ is a level, masked by I.
//! - **The timing model.** A machine ticks its chips after the CPU's access, so the lines the bus
//!   shows at the top of tick N are the ones it drove during cycle N - 1. `tick` samples both there,
//!   before anything else: NMI into the edge latch, IRQ into `irq_line`. The CPU's own access in
//!   tick N can't change what that tick sees.
//! - **The poll.** The chip looks at the lines during an instruction's second-to-last cycle. Here
//!   the `Poll` step sits before the last bus step and runs at the top of that last tick, after
//!   the sampling, so it sees the lines of the second-to-last cycle (and on a tick RDY stalls, it
//!   runs again on the retry). `irq_pending` takes `irq_line` masked by I as it is then,
//!   `nmi_polled` takes the NMI latch. When an instruction ends, an interrupt is taken only from
//!   those polled flags, NMI first, never from the live latch: an NMI edge during the last cycle
//!   waits for the next instruction.
//! - The poll sees I before the instruction's last cycle, so CLI, SEI and PLP change what it
//!   masks one instruction late; RTI pulls P before its poll and acts at once. A taken branch that
//!   stays in its page doesn't poll on its last cycle (see `ops.rs`).
//! - The interrupt sequence takes 7 cycles: two dummy reads at PC (the opcode fetch it replaces
//!   and the byte after it, PC kept), PCH, PCL and P pushed with B clear, then the vector, I set;
//!   `tick` answers `Interrupt { vector }` on its last cycle. BRK runs the same cycles with PC + 2
//!   and B set pushed.
//! - The vector is chosen on the cycle P is pushed: an NMI edge latched by then (during the first
//!   four cycles of BRK or of an IRQ's sequence) takes the sequence to $FFFA, the NMI is consumed,
//!   and BRK's pushed B stays set. An NMI edge after that is taken after the handler's first
//!   instruction.
//! - BRK and the interrupt sequences don't poll: the handler's first instruction always runs, and
//!   by its poll I is set, so a held IRQ isn't taken again.
//!
//! **Variants.** `Nmos` is the 6502/6507/6510; `Ricoh2A03` is the NES's CPU, which has no decimal
//! mode (D is kept but ADC and SBC ignore it).
//!
//! **JAM.** The twelve JAM opcodes ($02, $12, ... $F2) stop the chip: after their few cycles (see
//! `ops.rs`) `jammed` names the opcode and every tick reads $FFFF and answers `Jammed`, until a
//! reset. Only RESET gets the chip out; interrupts don't.

pub mod alu;
pub mod bus;
pub mod dasm;
pub mod debug;
pub mod ops;
#[cfg(test)]
mod tests;

pub use self::bus::Mos6502Bus;
pub use self::ops::{At, Step, To};

use crate::{Component, Reader, Writer};
use std::sync::OnceLock;

/// The chip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    /// The NMOS 6502 (and the 6507, 6510), with its decimal mode.
    #[default]
    Nmos,
    /// The NES's Ricoh 2A03: no decimal mode.
    Ricoh2A03,
}

/// What the last tick did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// A cycle of an instruction or a sequence that goes on.
    Busy,
    /// An instruction ended; its address.
    Retired { pc: u16 },
    /// An interrupt's (or RESET's) sequence ended; the address the handler starts at.
    Interrupt { vector: u16 },
    /// RDY held a read cycle at `addr`: nothing happened on the bus, the same cycle comes again.
    Stalled { addr: u16 },
    /// The core is jammed (see `Mos6502::jammed`).
    Jammed,
}

/// The kind of a bus access.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusKind {
    /// An opcode fetch.
    Fetch,
    /// A read whose byte the instruction uses.
    #[default]
    Read,
    /// A read whose byte is dropped.
    Dummy,
    /// A write the instruction means.
    Write,
    /// The write of the unmodified byte in a read-modify-write instruction.
    DummyWrite,
}

impl BusKind {
    /// The access is a write (a dummy write included).
    pub fn is_write(self) -> bool {
        matches!(self, BusKind::Write | BusKind::DummyWrite)
    }

    fn index(self) -> u8 {
        self as u8
    }

    fn from_index(i: u8) -> BusKind {
        match i {
            0 => BusKind::Fetch,
            1 => BusKind::Read,
            2 => BusKind::Dummy,
            3 => BusKind::Write,
            4 => BusKind::DummyWrite,
            _ => unreachable!("bus kind {i} in a snapshot"),
        }
    }
}

/// A cycle's bus access: its kind, its address and the byte read or written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusOp {
    /// What the access was.
    pub kind: BusKind,
    /// The address on the bus.
    pub addr: u16,
    /// The byte read or written.
    pub value: u8,
}

/// The instruction or sequence the last tick worked on, for the debugger's lanes: what it is,
/// where it started and how many cycles it has run, that tick (and RDY's stalls) included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    /// The opcode's program (`Op`), or a sequence (`Reset`, `Irq`, `Nmi`); `Next` only on the
    /// opcode fetch's tick before `Decode`, which never ends a tick.
    pub prog: Program,
    /// The address of the instruction (or where the sequence found PC).
    pub pc: u16,
    /// Its cycles so far.
    pub cycles: u32,
}

/// What a program is, so its steps can be found again after a restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// The next instruction's opcode fetch.
    Next,
    /// An opcode's cycles after its fetch.
    Op(u8),
    /// RESET's sequence.
    Reset,
    /// The IRQ sequence (hijacked to $FFFA by an NMI edge before its vector).
    Irq,
    /// The NMI sequence.
    Nmi,
}

impl Program {
    const COUNT: usize = 260;

    fn index(self) -> usize {
        match self {
            Program::Op(op) => op as usize,
            Program::Next => 256,
            Program::Reset => 257,
            Program::Irq => 258,
            Program::Nmi => 259,
        }
    }

    fn from_index(i: u16) -> Program {
        match i {
            0..=255 => Program::Op(i as u8),
            256 => Program::Next,
            257 => Program::Reset,
            258 => Program::Irq,
            259 => Program::Nmi,
            _ => unreachable!("program {i} in a snapshot"),
        }
    }
}

/// A program's steps, or None for an opcode not emulated. All are built once, on first use.
fn program(p: Program) -> &'static [Step] {
    static ALL: OnceLock<Vec<Box<[Step]>>> = OnceLock::new();
    &ALL.get_or_init(|| (0..Program::COUNT as u16).map(|i| ops::build(Program::from_index(i)).into()).collect())
        [p.index()]
}

/// The 6502: its registers, the program it is stepping through and where in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mos6502 {
    /// The accumulator.
    pub a: u8,
    /// The X index register.
    pub x: u8,
    /// The Y index register.
    pub y: u8,
    /// The stack pointer: the stack is $0100 + S.
    pub s: u8,
    /// N V - B D I Z C (see `alu`).
    pub p: u8,
    /// The program counter.
    pub pc: u16,
    /// The chip: NMOS or the 2A03 (no decimal mode).
    pub variant: Variant,
    /// The constant ANE ($8B) ORs into A. It varies by chip and temperature; the default, $EE, is
    /// the one SingleStepTests' vectors were recorded with (no other value passes them).
    pub ane_magic: u8,
    /// The constant LXA ($AB) ORs into A: $EE by default, as for ANE and for the same reason.
    pub lxa_magic: u8,
    /// The opcode the last fetch read.
    pub opcode: u8,
    /// The address latch the addressing modes build.
    pub addr: u16,
    /// A second address: the correct one while `addr` has an unfixed high byte, or a pointer.
    pub base: u16,
    /// The byte reads fill and writes take.
    pub data: u8,
    /// The JAM opcode the core jammed on, until a reset.
    pub jammed: Option<u8>,
    /// The last cycle's bus access (unchanged by a stalled cycle).
    pub last: BusOp,
    /// The last tick was a read cycle RDY held.
    pub stalled: bool,
    /// The instruction or sequence the last tick belonged to.
    pub running: Running,
    /// The next tick starts a new instruction or sequence (`running` starts again).
    fresh: bool,
    /// The program running and the step it is on.
    prog: Program,
    step: u8,
    /// The address of the instruction running.
    instr_pc: u16,
    /// The NMI line as last seen, and an asserting edge latched since (live, not gated by a poll).
    nmi_prev: bool,
    nmi_pending: bool,
    /// The last poll saw the NMI latch set: the instruction's end takes an NMI.
    nmi_polled: bool,
    /// The last poll saw IRQ asserted with I clear.
    irq_pending: bool,
    /// The IRQ line as this tick sampled it (the previous cycle's).
    irq_line: bool,
}

impl Mos6502 {
    /// A 6502 at power-on, its RESET sequence about to run. A, X, Y and S are 0 and P is $34
    /// (I set); RESET takes S to $FD.
    pub fn new(variant: Variant) -> Mos6502 {
        let mut c = Mos6502 {
            a: 0,
            x: 0,
            y: 0,
            s: 0,
            p: alu::U | alu::B | alu::I,
            pc: 0,
            variant,
            ane_magic: 0xEE,
            lxa_magic: 0xEE,
            opcode: 0,
            addr: 0,
            base: 0,
            data: 0,
            jammed: None,
            last: BusOp::default(),
            stalled: false,
            running: Running { prog: Program::Reset, pc: 0, cycles: 0 },
            fresh: true,
            prog: Program::Reset,
            step: 0,
            instr_pc: 0,
            nmi_prev: false,
            nmi_pending: false,
            nmi_polled: false,
            irq_pending: false,
            irq_line: false,
        };
        c.reset();
        c
    }

    /// RESET: whatever ran is dropped (a jam included) and the 7-cycle RESET sequence starts on
    /// the next tick. The registers stay; the sequence takes S down by 3, sets I and loads PC from
    /// $FFFC. A latched NMI edge and the polled interrupts are forgotten.
    pub fn reset(&mut self) {
        self.jammed = None;
        self.nmi_pending = false;
        self.nmi_polled = false;
        self.irq_pending = false;
        self.start(Program::Reset);
    }

    /// Starts the next instruction at `pc`, dropping whatever was running: what a debugger's
    /// "set PC" and a test runner need.
    /// A latched NMI edge stays latched; what the last poll saw is dropped.
    pub fn set_pc(&mut self, pc: u16) {
        self.pc = pc;
        self.jammed = None;
        self.irq_pending = false;
        self.nmi_polled = false;
        self.start(Program::Next);
    }

    /// The address of the instruction running (or about to be fetched).
    pub fn instr_pc(&self) -> u16 {
        self.instr_pc
    }

    /// The program running, for the panels.
    pub fn program(&self) -> Program {
        self.prog
    }

    /// One cycle.
    pub fn tick(&mut self, bus: &mut impl Mos6502Bus) -> Tick {
        let nmi = bus.nmi();
        if nmi && !self.nmi_prev {
            self.nmi_pending = true;
        }
        self.nmi_prev = nmi;
        self.irq_line = bus.irq();
        self.stalled = false;
        if self.fresh {
            self.fresh = false;
            self.running = Running { prog: self.prog, pc: self.instr_pc, cycles: 0 };
        }
        self.running.cycles = self.running.cycles.saturating_add(1);
        if self.jammed.is_some() {
            // a jammed NMOS 6502 keeps reading $FFFF, as SingleStepTests' vectors show
            self.read(bus, 0xFFFF, BusKind::Dummy);
            return Tick::Jammed;
        }
        self.run_free();
        // the poll at the top of an instruction's last tick, again on every stalled retry of it
        let mut at = self.step as usize;
        if matches!(self.steps()[at], Step::Poll) {
            self.poll();
            at += 1;
        }
        let step = self.steps()[at];
        debug_assert!(step.is_bus(), "a Poll comes right before a bus step");
        if step.is_read() && !bus.rdy() {
            let addr = match step {
                Step::Read(at, _) => self.address(at),
                _ => self.pc,
            };
            self.stalled = true;
            return Tick::Stalled { addr };
        }
        self.bus_cycle(step, bus);
        self.step = at as u8 + 1;
        self.run_free();
        if self.jammed.is_some() {
            return Tick::Jammed;
        }
        if (self.step as usize) < self.steps().len() {
            return Tick::Busy;
        }
        self.finish()
    }

    fn steps(&self) -> &'static [Step] {
        program(self.prog)
    }

    /// Starts program `p` as a new instruction (or sequence).
    fn start(&mut self, p: Program) {
        self.instr_pc = self.pc;
        self.fresh = true;
        self.enter(p);
    }

    fn enter(&mut self, p: Program) {
        self.prog = p;
        self.step = 0;
        if !self.fresh {
            // `Decode`: the instruction is now its opcode's
            self.running.prog = p;
        }
    }

    /// Runs the steps that take no cycle, up to the next bus step, the next `Poll` (which `tick`
    /// runs at the top of the next tick) or the program's end.
    fn run_free(&mut self) {
        while let Some(&step) = self.steps().get(self.step as usize) {
            match step {
                Step::Exec(f) => {
                    self.step += 1;
                    f(self);
                }
                Step::SkipIf(cond, n) => self.step += if cond(self) { 1 + n } else { 1 },
                Step::Decode => self.enter(Program::Op(self.opcode)),
                _ => return,
            }
        }
    }

    /// The interrupt poll, at the top of an instruction's last tick: IRQ counts if the line was
    /// asserted in the cycle before and I is clear now, NMI if its edge was latched by then.
    fn poll(&mut self) {
        self.irq_pending = self.irq_line && self.p & alu::I == 0;
        self.nmi_polled = self.nmi_pending;
    }

    /// The address of a bus step, before the step moves PC or S.
    fn address(&self, at: At) -> u16 {
        match at {
            At::Pc | At::PcStay => self.pc,
            At::Addr => self.addr,
            At::Base => self.base,
            At::BaseNext => (self.base & 0xFF00) | (self.base.wrapping_add(1) & 0x00FF),
            At::Stack | At::Push | At::Pull => 0x0100 | self.s as u16,
        }
    }

    /// What moves after a bus step's access.
    fn advance(&mut self, at: At) {
        match at {
            At::Pc => self.pc = self.pc.wrapping_add(1),
            At::Push => self.s = self.s.wrapping_sub(1),
            At::Pull => self.s = self.s.wrapping_add(1),
            _ => {}
        }
    }

    fn read(&mut self, bus: &mut impl Mos6502Bus, addr: u16, kind: BusKind) -> u8 {
        let value = bus.read(addr);
        self.last = BusOp { kind, addr, value };
        value
    }

    fn bus_cycle(&mut self, step: Step, bus: &mut impl Mos6502Bus) {
        match step {
            Step::FetchOp => {
                self.opcode = self.read(bus, self.pc, BusKind::Fetch);
                self.pc = self.pc.wrapping_add(1);
            }
            Step::Read(at, to) => {
                let kind = if to == To::Drop { BusKind::Dummy } else { BusKind::Read };
                let v = self.read(bus, self.address(at), kind);
                self.advance(at);
                match to {
                    To::Data => self.data = v,
                    To::Lo => self.addr = v as u16,
                    To::Hi => self.addr = (self.addr & 0x00FF) | (v as u16) << 8,
                    To::Drop => {}
                }
            }
            Step::Write(at) | Step::DummyWrite(at) => {
                let kind = if matches!(step, Step::Write(_)) { BusKind::Write } else { BusKind::DummyWrite };
                let addr = self.address(at);
                bus.write(addr, self.data);
                self.last = BusOp { kind, addr, value: self.data };
                self.advance(at);
            }
            _ => unreachable!("not a bus step"),
        }
    }

    /// The program ended: an instruction retires, a sequence (RESET, IRQ, NMI) reports its
    /// vector. What comes next is an interrupt sequence if the instruction's poll saw one (NMI
    /// first), the next instruction otherwise. BRK and the sequences don't poll, and the flags are
    /// cleared when a sequence starts, so after them the next instruction always runs.
    fn finish(&mut self) -> Tick {
        let tick = match self.prog {
            Program::Op(_) => Tick::Retired { pc: self.instr_pc },
            Program::Reset | Program::Irq | Program::Nmi => Tick::Interrupt { vector: self.pc },
            Program::Next => Tick::Busy,
        };
        let next = if self.nmi_polled {
            self.nmi_pending = false;
            Program::Nmi
        } else if self.irq_pending {
            Program::Irq
        } else {
            Program::Next
        };
        self.nmi_polled = false;
        self.irq_pending = false;
        self.start(next);
        tick
    }

    /// The vector BRK's and IRQ's sequences take, chosen on the cycle P is pushed: $FFFA if an
    /// NMI edge is latched by then (the NMI is consumed), $FFFE otherwise. I is set.
    // ESTIMATE: the NESdev wiki says an NMI asserted during BRK's first four cycles hijacks it;
    // with the lines a tick reads being the previous cycle's, that is an edge latched by the
    // fifth tick (the P push), the tick this runs at the end of. Not confirmed on hardware here.
    pub(crate) fn irq_vector(&mut self) {
        self.base = if self.nmi_pending { 0xFFFA } else { 0xFFFE };
        self.nmi_pending = false;
        self.p |= alu::I;
    }
}

impl Component for Mos6502 {
    fn save(&self, w: &mut Writer) {
        for v in [self.a, self.x, self.y, self.s, self.p] {
            w.u8(v);
        }
        w.u16(self.pc);
        w.u8(self.variant as u8);
        w.u8(self.ane_magic);
        w.u8(self.lxa_magic);
        w.u8(self.opcode);
        w.u16(self.addr);
        w.u16(self.base);
        w.u8(self.data);
        w.bool(self.jammed.is_some());
        w.u8(self.jammed.unwrap_or(0));
        w.u8(self.last.kind.index());
        w.u16(self.last.addr);
        w.u8(self.last.value);
        w.u16(self.prog.index() as u16);
        w.u8(self.step);
        w.u16(self.instr_pc);
        w.bool(self.stalled);
        w.u16(self.running.prog.index() as u16);
        w.u16(self.running.pc);
        w.u32(self.running.cycles);
        w.bool(self.fresh);
        for b in [self.nmi_prev, self.nmi_pending, self.nmi_polled, self.irq_pending, self.irq_line] {
            w.bool(b);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [&mut self.a, &mut self.x, &mut self.y, &mut self.s, &mut self.p] {
            *v = r.u8();
        }
        self.pc = r.u16();
        self.variant = if r.u8() == Variant::Ricoh2A03 as u8 { Variant::Ricoh2A03 } else { Variant::Nmos };
        self.ane_magic = r.u8();
        self.lxa_magic = r.u8();
        self.opcode = r.u8();
        self.addr = r.u16();
        self.base = r.u16();
        self.data = r.u8();
        let jammed = r.bool();
        let op = r.u8();
        self.jammed = jammed.then_some(op);
        self.last = BusOp { kind: BusKind::from_index(r.u8()), addr: r.u16(), value: r.u8() };
        self.prog = Program::from_index(r.u16());
        self.step = r.u8();
        self.instr_pc = r.u16();
        self.stalled = r.bool();
        self.running = Running { prog: Program::from_index(r.u16()), pc: r.u16(), cycles: r.u32() };
        self.fresh = r.bool();
        for b in [
            &mut self.nmi_prev,
            &mut self.nmi_pending,
            &mut self.nmi_polled,
            &mut self.irq_pending,
            &mut self.irq_line,
        ] {
            *b = r.bool();
        }
    }
}
