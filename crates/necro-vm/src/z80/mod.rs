//! A Zilog Z80, T-state by T-state, standalone: it reaches its machine only through `Z80Bus`, so
//! the Mega Drive's sound CPU and a later Master System share it unchanged.
//!
//! Each instruction is a program of machine cycles, as in the Z80 user manual's timing tables: the
//! opcode fetch M1 (4 T: the read on T1-T2, the refresh on T3-T4, R's low 7 bits counting), a
//! memory read or write (3 T), an I/O read or write (4 T, its automatic wait state included) and
//! internal cycles (n T). The sequencer steps through a program one T-state a tick, so `tick` can
//! stop and resume anywhere and a snapshot can be taken between any two T-states.
//!
//! The bus is asked on the T-state where the Z80 samples WAIT (T2, or for I/O the automatic wait
//! state after it); a `Wait` answer repeats that T-state, so each adds one. While BUSREQ is
//! asserted the Z80 stops at the start of its next memory or I/O cycle (internal cycles go on)
//! and `tick` answers `BusStopped` until it is released. BUSREQ is sampled on T1 of the next
//! memory or I/O machine cycle and never during internal cycles: a deliberate simplification. The
//! Zilog manual samples it on the last T-state of each machine cycle, one T-state earlier, and the
//! chip also grants the bus between an internal cycle and the next (before JR's 5 T-states, or
//! (IX+d)'s); the grant here can come up to a few T-states later than on the chip.
//!
//! An instruction starts with the `Next` program: an M1 fetch, then `Decode` jumps to the
//! fetched opcode's program in the unprefixed table. A prefix's program is another M1 and a
//! `Decode` into its table (CB, ED, DD, FD; DDCB and FDCB read their displacement and opcode as
//! plain reads first), so a prefixed instruction is one chain of programs that retires once,
//! and no interrupt comes between a prefix and its opcode. When an instruction's program ends the
//! Z80 retires it and takes, in this order: an NMI (its rising edge seen since), an INT (INT
//! asserted with IFF1 set, not right after EI), HALT's next idle M1, or the next instruction.
//!
//! Accepting an INT clears IFF1 and IFF2 and runs the mode's program, which starts with the
//! acknowledge cycle: an M1 with IORQ instead of MREQ, 4 T-states and the 2 wait states the Z80
//! adds itself, its refresh counting R. It reads no memory; the byte the device puts on the data
//! bus comes from `Z80Bus::int_ack` (by default $FF, which is what the Mega Drive leaves there).
//! Mode 0 runs that byte as an instruction, and only a restart (`RST p`) is supported: the core
//! jumps to the byte's bits 5-3 as RST does ($FF: `RST 38h`), 13 T-states in all. Mode 1 is
//! `RST 38h` whatever the byte, 13 T-states. Mode 2 reads the handler's address at
//! I << 8 | the byte, 19 T-states. An NMI clears IFF1 (IFF2 keeps the state to restore), reads the
//! byte at PC in an M1 of 5 T-states and ignores it, and calls $0066: 11 T-states. Both push the
//! address of the instruction they interrupted (after a HALT, the one after it) and leave HALT.
//! An INT accepted right after `LD A,I` or `LD A,R` clears that instruction's P/V (the NMOS chip
//! latches IFF2 into it after the acknowledge has cleared IFF2); an NMI does not, as IFF2 stays.
//!
//! When an instruction ends, Q becomes the flags it set, or 0 if it set none (POP AF and EX AF,AF'
//! set none; fetching a DD or FD prefix clears Q too); SCF and CCF read it (Patrik Rak's finding,
//! which SingleStepTests' vectors carry).

pub mod bus;
mod decode;
pub mod dasm;
pub mod exec;
#[cfg(test)]
mod tests;

pub use self::bus::{Access, Z80Bus};

use crate::json::{obj, str};
use crate::{Component, Reader, Writer};
use std::sync::OnceLock;

/// T-states of an opcode fetch (M1), and the one the bus is asked on (T2).
const M1_T: u8 = 4;
/// T-states of a memory read or write, and the one the bus is asked on (T2).
const MEM_T: u8 = 3;
const MEM_BUS_T: u8 = 1;
/// T-states of an I/O read or write, and the one the bus is asked on: TW, the wait state the Z80
/// inserts after T2 on every I/O cycle.
const IO_T: u8 = 4;
const IO_BUS_T: u8 = 2;
/// T-states of an interrupt acknowledge (an M1 with its 2 automatic wait states), and the one the
/// data bus byte is taken on (the second wait state, where WAIT would be sampled).
const INTA_T: u8 = 6;
const INTA_BUS_T: u8 = 3;

/// What the last T-state did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Busy,
    /// An instruction ended; its address (a prefixed one's first prefix).
    Retired {
        pc: u16,
    },
    /// An interrupt's (or an NMI's) processing ended; the address the handler starts at.
    Interrupt {
        vector: u16,
    },
    /// BUSREQ holds the Z80 before a memory or I/O cycle.
    BusStopped,
}

/// The opcode tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    Main,
    Cb,
    Ed,
    Dd,
    Fd,
    DdCb,
    FdCb,
}

impl Table {
    const ALL: [Table; 7] = [Table::Main, Table::Cb, Table::Ed, Table::Dd, Table::Fd, Table::DdCb, Table::FdCb];

    fn index(self) -> usize {
        self as usize
    }

    /// The bytes before the opcode, as the panels and messages show them.
    fn prefix(self) -> &'static str {
        match self {
            Table::Main => "",
            Table::Cb => "CB ",
            Table::Ed => "ED ",
            Table::Dd => "DD ",
            Table::Fd => "FD ",
            Table::DdCb => "DD CB d ",
            Table::FdCb => "FD CB d ",
        }
    }
}

/// Where a memory cycle's address comes from. The register it moves changes when the cycle ends,
/// so the address stays the same over its wait states and across a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// PC, which then counts up.
    Pc,
    /// The temporary address `t.addr` plus an offset.
    Addr(u8),
    /// SP, which then counts up (a pop).
    Pop,
    /// SP - 1, which SP then becomes (a push).
    Push,
}

/// A step of a program. Bus cycles and `Internal` take T-states; the others take none (the
/// sequencer runs them at once and goes on to the next op).
#[derive(Clone, Copy)]
pub enum Op {
    /// M1: `t.opcode` <- (PC), PC + 1, R + 1.
    Fetch,
    /// An M1 whose byte is ignored (HALT's, an NMI's): reads at PC; PC stays, R + 1.
    HaltFetch,
    /// An interrupt acknowledge: an M1 of 6 T-states (2 of them the automatic wait states) that
    /// takes the data bus byte from `Z80Bus::int_ack` into `t.opcode`; R + 1.
    IntAck,
    /// Goes on with `t.opcode`'s program in a table (the instruction goes on: nothing retires).
    Decode(Table),
    /// A memory read into `t.data`'s low byte, or with `hi` its high byte.
    Read { at: At, hi: bool },
    /// A memory write of `t.data`'s low byte, or with `hi` its high byte.
    Write { at: At, hi: bool },
    /// An I/O read from port `t.addr` into `t.data`'s low byte.
    In,
    /// An I/O write of `t.data`'s low byte to port `t.addr`.
    Out,
    /// Internal T-states.
    Internal(u8),
    /// A computation with the registers and temporaries.
    Do(fn(&mut Z80)),
    /// Goes to op `to` when the condition holds.
    Jump(fn(&Z80) -> bool, u8),
}

/// What a program is, so its ops can be found again after a restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// The next instruction's opcode fetch.
    Next,
    /// The rest of an opcode's instruction, after its M1.
    Instr(Table, u8),
    /// HALT's idle M1, repeated until an interrupt or a reset.
    Halted,
    /// A maskable interrupt's processing, in mode 0, 1 or 2.
    Int(u8),
    Nmi,
}

impl Program {
    fn index(self) -> usize {
        const SPECIAL: usize = 7 * 256;
        match self {
            Program::Instr(t, op) => t.index() * 256 + op as usize,
            Program::Next => SPECIAL,
            Program::Halted => SPECIAL + 1,
            Program::Nmi => SPECIAL + 2,
            Program::Int(m) => SPECIAL + 3 + (m as usize).min(2),
        }
    }
}

/// The program's ops, built once on first use and kept.
fn program(p: Program) -> &'static [Op] {
    static ALL: OnceLock<Vec<OnceLock<Box<[Op]>>>> = OnceLock::new();
    ALL.get_or_init(|| (0..7 * 256 + 6).map(|_| OnceLock::new()).collect())[p.index()]
        .get_or_init(|| build(p).into_boxed_slice())
}

fn build(p: Program) -> Vec<Op> {
    match p {
        Program::Next => vec![Op::Fetch, Op::Decode(Table::Main)],
        Program::Halted => vec![Op::HaltFetch],
        Program::Instr(table, op) => decode::decode(table, op),
        Program::Int(mode) => decode::interrupt(mode),
        Program::Nmi => decode::nmi(),
    }
}

/// The temporaries a program works with.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Temps {
    /// The opcode the last M1 fetched.
    pub opcode: u8,
    /// An address (or I/O port) for `At::Addr`, `In` and `Out`.
    pub addr: u16,
    /// The data reads fill and writes take, a byte at a time.
    pub data: u16,
}

/// Why the Z80 did not go on in the last T-state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// The bus answered `Wait`.
    Bus,
    /// BUSREQ is asserted.
    BusReq,
}

/// The Z80: its registers, the program it is stepping through and where in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Z80 {
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub af2: u16,
    pub bc2: u16,
    pub de2: u16,
    pub hl2: u16,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    /// The internal register also called WZ, which leaks into BIT n,(HL)'s flags.
    pub memptr: u16,
    /// HALT ran: the Z80 repeats idle M1 cycles until an interrupt or a reset.
    pub halted: bool,
    /// The last instruction to end was EI (`DD FB` and `FD FB` included): no INT is taken at its end.
    pub ei: bool,
    /// Q: the flags the last instruction set, or 0 if it set none (and after a DD or FD prefix).
    /// SCF and CCF take their Y and X from it.
    pub q: u8,
    /// What held the Z80 on the last T-state, if anything.
    pub wait: Option<Wait>,
    pub t: Temps,
    /// The NMI line as last seen, and a rising edge not taken yet.
    nmi_line: bool,
    nmi_pending: bool,
    /// The program running, the op it is on and the T-states spent in that op.
    prog: Program,
    op: u8,
    clock: u8,
    /// The address of the instruction running (or about to, while its first M1 is held).
    instr_pc: u16,
    /// The instruction running has set the flags (it becomes Q when it ends).
    flags_set: bool,
}

impl Default for Z80 {
    fn default() -> Self {
        Self::new()
    }
}

impl Z80 {
    /// A Z80 at power-on, which a reset then starts. The registers reset leaves alone are not
    /// documented at power-on; they start at $FFFF, as AF and SP do.
    pub fn new() -> Z80 {
        let mut z = Z80 {
            af: 0xFFFF,
            bc: 0xFFFF,
            de: 0xFFFF,
            hl: 0xFFFF,
            af2: 0xFFFF,
            bc2: 0xFFFF,
            de2: 0xFFFF,
            hl2: 0xFFFF,
            ix: 0xFFFF,
            iy: 0xFFFF,
            sp: 0xFFFF,
            pc: 0,
            i: 0,
            r: 0,
            iff1: false,
            iff2: false,
            im: 0,
            memptr: 0,
            halted: false,
            ei: false,
            q: 0,
            wait: None,
            t: Temps::default(),
            nmi_line: false,
            nmi_pending: false,
            prog: Program::Next,
            op: 0,
            clock: 0,
            instr_pc: 0,
            flags_set: false,
        };
        z.reset();
        z
    }

    /// RESET: PC, I and R 0, IFF1 and IFF2 clear, interrupt mode 0, AF and SP $FFFF; the other
    /// registers keep their values. Whatever ran is dropped; the next tick fetches at 0.
    pub fn reset(&mut self) {
        self.pc = 0;
        self.i = 0;
        self.r = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.im = 0;
        self.af = 0xFFFF;
        self.sp = 0xFFFF;
        self.halted = false;
        self.ei = false;
        self.wait = None;
        self.nmi_pending = false;
        self.t = Temps::default();
        self.start(Program::Next);
    }

    pub fn a(&self) -> u8 {
        (self.af >> 8) as u8
    }
    pub fn set_a(&mut self, v: u8) {
        self.af = (v as u16) << 8 | (self.af & 0xFF);
    }
    pub fn f(&self) -> u8 {
        self.af as u8
    }
    /// Sets F as an instruction does: the flags are set, which Q records when it ends.
    pub fn set_f(&mut self, v: u8) {
        self.af = (self.af & 0xFF00) | v as u16;
        self.flags_set = true;
    }
    /// A and F from an ALU result (F as `set_f`).
    pub fn set_af(&mut self, a: u8, f: u8) {
        self.set_a(a);
        self.set_f(f);
    }

    /// Starts the next instruction at `pc`, dropping whatever was running and leaving HALT: what
    /// a debugger's "set PC" and a test harness need (assigning `pc` alone would leave the
    /// instruction in progress, and `instr_pc`, as they were).
    pub fn set_pc(&mut self, pc: u16) {
        self.pc = pc;
        self.halted = false;
        self.wait = None;
        self.flags_set = false;
        self.start(Program::Next);
    }

    /// The address of the instruction running: during its first M1 the address it is fetched
    /// from, while halted the HALT's.
    pub fn instr_pc(&self) -> u16 {
        self.instr_pc
    }

    /// The program running, for the panels.
    pub fn program(&self) -> Program {
        self.prog
    }

    /// One T-state.
    pub fn tick(&mut self, bus: &mut impl Z80Bus) -> Tick {
        let nmi = bus.nmi();
        if nmi && !self.nmi_line {
            self.nmi_pending = true;
        }
        self.nmi_line = nmi;
        self.wait = None;
        self.run_free();
        let op = *program(self.prog).get(self.op as usize).expect("a program goes on with a T-state");
        let done = match op {
            Op::Internal(n) => {
                self.clock += 1;
                self.clock >= n
            }
            _ => match self.bus_clock(op, bus) {
                Some(done) => done,
                None => return Tick::BusStopped,
            },
        };
        if !done {
            return Tick::Busy;
        }
        self.op += 1;
        self.clock = 0;
        self.run_free();
        if (self.op as usize) < program(self.prog).len() {
            return Tick::Busy;
        }
        self.finish(bus)
    }

    /// Starts program `p` as a new instruction (or processing).
    fn start(&mut self, p: Program) {
        if p != Program::Halted {
            self.instr_pc = self.pc;
        }
        self.enter(p);
    }

    /// Goes on with program `p` from its first op.
    fn enter(&mut self, p: Program) {
        self.prog = p;
        self.op = 0;
        self.clock = 0;
    }

    /// Runs the ops that take no T-state, up to the next one that does or the program's end.
    fn run_free(&mut self) {
        while let Some(&op) = program(self.prog).get(self.op as usize) {
            match op {
                Op::Do(f) => {
                    self.op += 1;
                    f(self);
                }
                Op::Jump(cond, to) => self.op = if cond(self) { to } else { self.op + 1 },
                Op::Decode(table) => {
                    // fetching a DD or FD prefix clears Q
                    if matches!(table, Table::Dd | Table::Fd) {
                        self.q = 0;
                    }
                    self.enter(Program::Instr(table, self.t.opcode))
                }
                Op::Internal(0) => self.op += 1,
                _ => return,
            }
        }
    }

    /// The program's name for the panels: `opcode CB 00`, `NMI`.
    pub fn program_name(&self) -> String {
        match self.prog {
            Program::Instr(t, op) => format!("opcode {}{op:02X}", t.prefix()),
            Program::Next => "opcode fetch".to_string(),
            Program::Halted => "HALT".to_string(),
            Program::Int(m) => format!("mode {m} interrupt"),
            Program::Nmi => "NMI".to_string(),
        }
    }

    /// One T-state of a bus op: Some(true) on its last T-state, None while BUSREQ holds it.
    fn bus_clock(&mut self, op: Op, bus: &mut impl Z80Bus) -> Option<bool> {
        let (len, bus_t) = match op {
            Op::Fetch | Op::HaltFetch => (M1_T, MEM_BUS_T),
            Op::IntAck => (INTA_T, INTA_BUS_T),
            Op::Read { .. } | Op::Write { .. } => (MEM_T, MEM_BUS_T),
            Op::In | Op::Out => (IO_T, IO_BUS_T),
            _ => unreachable!("not a bus op"),
        };
        if self.clock == 0 && bus.busreq() {
            self.wait = Some(Wait::BusReq);
            return None;
        }
        if self.clock == bus_t {
            match self.access(op, bus) {
                Access::Wait => {
                    self.wait = Some(Wait::Bus);
                    return Some(false);
                }
                Access::Ready(v) => self.complete(op, v),
            }
        }
        self.clock += 1;
        Some(self.clock >= len)
    }

    fn address(&self, at: At) -> u16 {
        match at {
            At::Pc => self.pc,
            At::Addr(o) => self.t.addr.wrapping_add(o as u16),
            At::Pop => self.sp,
            At::Push => self.sp.wrapping_sub(1),
        }
    }

    fn byte(&self, hi: bool) -> u8 {
        if hi {
            (self.t.data >> 8) as u8
        } else {
            self.t.data as u8
        }
    }

    /// The bus's side of a bus op's sampled T-state.
    fn access(&mut self, op: Op, bus: &mut impl Z80Bus) -> Access {
        match op {
            Op::Fetch | Op::HaltFetch => bus.read(self.pc),
            Op::Read { at, .. } => bus.read(self.address(at)),
            Op::Write { at, hi } => bus.write(self.address(at), self.byte(hi)),
            Op::In => bus.io_read(self.t.addr),
            Op::Out => bus.io_write(self.t.addr, self.t.data as u8),
            Op::IntAck => Access::Ready(bus.int_ack()),
            _ => unreachable!("not a bus op"),
        }
    }

    /// The bus answered Ready: the op's effects on the registers.
    fn complete(&mut self, op: Op, v: u8) {
        let step = |c: &mut Z80, at: At| match at {
            At::Pc => c.pc = c.pc.wrapping_add(1),
            At::Pop => c.sp = c.sp.wrapping_add(1),
            At::Push => c.sp = c.sp.wrapping_sub(1),
            At::Addr(_) => {}
        };
        match op {
            Op::Fetch => {
                self.t.opcode = v;
                self.pc = self.pc.wrapping_add(1);
                self.refresh();
            }
            Op::HaltFetch => self.refresh(),
            Op::IntAck => {
                self.t.opcode = v;
                self.refresh();
            }
            Op::Read { at, hi } => {
                self.t.data =
                    if hi { (self.t.data & 0xFF) | (v as u16) << 8 } else { (self.t.data & 0xFF00) | v as u16 };
                step(self, at);
            }
            Op::Write { at, .. } => step(self, at),
            Op::In => self.t.data = (self.t.data & 0xFF00) | v as u16,
            _ => {}
        }
    }

    /// An M1's refresh: R's low 7 bits count, bit 7 stays.
    fn refresh(&mut self) {
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
    }

    /// The program ended: an instruction retires, an interrupt's processing reports its handler;
    /// then an NMI, an INT, HALT's next M1 or the next instruction starts.
    fn finish(&mut self, bus: &impl Z80Bus) -> Tick {
        let tick = match self.prog {
            Program::Instr(..) => Tick::Retired { pc: self.instr_pc },
            Program::Int(_) | Program::Nmi => Tick::Interrupt { vector: self.pc },
            Program::Next | Program::Halted => Tick::Busy,
        };
        // EI, DD FB and FD FB (a prefix before EI runs it as it is)
        self.ei = matches!(self.prog, Program::Instr(Table::Main | Table::Dd | Table::Fd, 0xFB));
        let after_ei = self.ei;
        self.q = if std::mem::take(&mut self.flags_set) { self.f() } else { 0 };
        let next = if self.nmi_pending {
            self.nmi_pending = false;
            self.halted = false;
            self.iff1 = false;
            Program::Nmi
        } else if self.iff1 && !after_ei && bus.int() {
            // LD A,I and LD A,R: the NMOS chip's P/V reads the IFF2 the acknowledge clears
            if matches!(self.prog, Program::Instr(Table::Ed, 0x57 | 0x5F)) {
                self.af &= !(exec::P as u16);
            }
            self.halted = false;
            self.iff1 = false;
            self.iff2 = false;
            Program::Int(self.im)
        } else if self.halted {
            Program::Halted
        } else {
            Program::Next
        };
        self.start(next);
        tick
    }

    /// The registers as a JSON object.
    pub fn state_json(&self) -> String {
        let h4 = |v: u16| format!("\"{v:04X}\"");
        let h2 = |v: u8| format!("\"{v:02X}\"");
        let wait = match self.wait {
            None => "null".to_string(),
            Some(Wait::Bus) => str("wait"),
            Some(Wait::BusReq) => str("busreq"),
        };
        obj(&[
            ("af", h4(self.af)),
            ("bc", h4(self.bc)),
            ("de", h4(self.de)),
            ("hl", h4(self.hl)),
            ("af2", h4(self.af2)),
            ("bc2", h4(self.bc2)),
            ("de2", h4(self.de2)),
            ("hl2", h4(self.hl2)),
            ("ix", h4(self.ix)),
            ("iy", h4(self.iy)),
            ("sp", h4(self.sp)),
            ("pc", h4(self.pc)),
            ("i", h2(self.i)),
            ("r", h2(self.r)),
            ("im", self.im.to_string()),
            ("iff1", self.iff1.to_string()),
            ("iff2", self.iff2.to_string()),
            ("memptr", h4(self.memptr)),
            ("flags", str(&flags(self.f()))),
            ("halted", self.halted.to_string()),
            ("wait", wait),
        ])
    }
}

/// A read in this program is an M1 opcode fetch: the next instruction's, HALT's or an NMI's idle
/// M1, or the second M1 after a CB, DD, ED or FD prefix (DD CB and FD CB read their displacement
/// and opcode as plain reads).
pub fn fetches(p: Program) -> bool {
    match p {
        Program::Next | Program::Halted | Program::Nmi => true,
        Program::Instr(Table::Main, op) => matches!(op, 0xCB | 0xDD | 0xED | 0xFD),
        Program::Instr(Table::Dd | Table::Fd, op) => matches!(op, 0xDD | 0xED | 0xFD),
        _ => false,
    }
}

/// F's set flags by name, S first: `S Z Y H X P N C`.
pub fn flags(f: u8) -> String {
    let names = ["S", "Z", "Y", "H", "X", "P", "N", "C"];
    names.iter().enumerate().filter(|&(i, _)| f & (0x80 >> i) != 0).map(|(_, n)| *n).collect::<Vec<_>>().join(" ")
}

impl Component for Z80 {
    fn save(&self, w: &mut Writer) {
        for v in [
            self.af,
            self.bc,
            self.de,
            self.hl,
            self.af2,
            self.bc2,
            self.de2,
            self.hl2,
            self.ix,
            self.iy,
            self.sp,
            self.pc,
            self.memptr,
        ] {
            w.u16(v);
        }
        w.u8(self.i);
        w.u8(self.r);
        w.u8(self.im);
        w.u8(self.q);
        for b in [self.iff1, self.iff2, self.halted, self.ei, self.nmi_line, self.nmi_pending, self.flags_set] {
            w.bool(b);
        }
        w.u8(match self.wait {
            None => 0,
            Some(Wait::Bus) => 1,
            Some(Wait::BusReq) => 2,
        });
        w.u8(self.t.opcode);
        w.u16(self.t.addr);
        w.u16(self.t.data);
        let (kind, a, b) = match self.prog {
            Program::Next => (0, 0, 0),
            Program::Instr(t, op) => (1, t.index() as u8, op),
            Program::Halted => (2, 0, 0),
            Program::Int(m) => (3, m, 0),
            Program::Nmi => (4, 0, 0),
        };
        w.u8(kind);
        w.u8(a);
        w.u8(b);
        w.u8(self.op);
        w.u8(self.clock);
        w.u16(self.instr_pc);
    }

    fn restore(&mut self, r: &mut Reader) {
        for v in [
            &mut self.af,
            &mut self.bc,
            &mut self.de,
            &mut self.hl,
            &mut self.af2,
            &mut self.bc2,
            &mut self.de2,
            &mut self.hl2,
            &mut self.ix,
            &mut self.iy,
            &mut self.sp,
            &mut self.pc,
            &mut self.memptr,
        ] {
            *v = r.u16();
        }
        self.i = r.u8();
        self.r = r.u8();
        self.im = r.u8();
        self.q = r.u8();
        for b in [
            &mut self.iff1,
            &mut self.iff2,
            &mut self.halted,
            &mut self.ei,
            &mut self.nmi_line,
            &mut self.nmi_pending,
            &mut self.flags_set,
        ] {
            *b = r.bool();
        }
        self.wait = match r.u8() {
            0 => None,
            1 => Some(Wait::Bus),
            _ => Some(Wait::BusReq),
        };
        self.t.opcode = r.u8();
        self.t.addr = r.u16();
        self.t.data = r.u16();
        let (kind, a, b) = (r.u8(), r.u8(), r.u8());
        self.prog = match kind {
            0 => Program::Next,
            1 => Program::Instr(Table::ALL[a as usize], b),
            2 => Program::Halted,
            3 => Program::Int(a),
            _ => Program::Nmi,
        };
        self.op = r.u8();
        self.clock = r.u8();
        self.instr_pc = r.u16();
    }
}
