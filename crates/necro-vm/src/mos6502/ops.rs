//! The programs: each opcode's cycles after its fetch, and RESET's, as steps the sequencer in
//! `mod.rs` runs one bus cycle a tick. They follow the per-cycle tables of 64doc ("6502.txt") and
//! "No More Secrets" (the undocumented opcodes).
//!
//! **The steps.** A bus step is one cycle: `FetchOp`, `Read(at, to)`, `Write(at)` or
//! `DummyWrite(at)`. `At` says where the address comes from (PC, the `addr` or `base` latch, the
//! stack) and what moves after the access (PC + 1, S - 1 for a push, S + 1 for a pull). `To` says
//! where a read's byte goes (`data`, `addr`'s low or high byte), or that it is dropped: a dummy
//! read. Every write writes `data`. The other steps take no cycle and run between bus steps:
//! `Exec(f)` computes, `SkipIf(cond, n)` skips the next `n` steps (the page-crossing cycle of an
//! indexed read, a branch not taken), `Decode` goes on with the fetched opcode's program, and
//! `Poll` samples the interrupt lines.
//!
//! **An addressing mode** is a run of bus steps that leaves the effective address in `addr`
//! (see `address`). Later modes follow the same pattern: abs,X fetches the address, an `Exec`
//! puts the right address in `base` and the one with the unfixed high byte in `addr`, then a
//! `SkipIf(same page, 2)` over `[Read(Addr, Drop), Exec(fix)]` makes the extra cycle of a read
//! (a write or an RMW does it always). (zp),Y and JMP (ind) read their pointer with
//! `Read(Base, Lo)` and `Read(BaseNext, Hi)`, `BaseNext` staying in the pointer's page.
//!
//! **Interrupt polling.** The 6502 samples IRQ and NMI on the cycle before an instruction's last.
//! `seal` puts a `Poll` before an opcode's last bus step unless the program places its own (a
//! branch, whose last cycle depends on the outcome). The `Exec` after the last bus step runs after
//! the poll, which is why CLI, SEI and PLP act one instruction late.

use super::{Mos6502, Program};

/// Where a bus step's address comes from, and what moves after the access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// PC, which then counts up.
    Pc,
    /// PC, which stays (the dummy read after a one-byte opcode, a branch's extra cycles).
    PcStay,
    /// The `addr` latch.
    Addr,
    /// The `base` latch.
    Base,
    /// The byte after `base` in the same page: a pointer's high byte ((zp,X), (zp),Y, JMP (ind)'s
    /// page-wrap bug, the vectors).
    BaseNext,
    /// $0100 + S.
    Stack,
    /// $0100 + S, then S - 1 (a push; RESET's dummy stack reads).
    Push,
    /// $0100 + S, then S + 1 (the cycle before a pull reads the stack this way).
    Pull,
}

/// Where a read's byte goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// The `data` latch.
    Data,
    /// `addr` becomes the byte (its high byte 0: a zero-page address, or the low byte first).
    Lo,
    /// `addr`'s high byte.
    Hi,
    /// Nowhere: a dummy read.
    Drop,
}

/// A step of a program. Bus steps take one cycle each; the others take none.
#[derive(Clone, Copy)]
pub enum Step {
    /// The opcode fetch: `opcode` <- (PC), PC + 1.
    FetchOp,
    /// A read cycle.
    Read(At, To),
    /// A write cycle of `data`.
    Write(At),
    /// The write of the unmodified byte in a read-modify-write instruction.
    DummyWrite(At),
    /// A computation with the registers and the latches.
    Exec(fn(&mut Mos6502)),
    /// Skips the next `n` steps when the condition holds.
    SkipIf(fn(&Mos6502) -> bool, u8),
    /// Goes on with the program of the opcode just fetched.
    Decode,
    /// Samples IRQ and NMI (the cycle before the instruction's last).
    Poll,
}

impl Step {
    /// The step takes a cycle on the bus.
    pub fn is_bus(self) -> bool {
        matches!(self, Step::FetchOp | Step::Read(..) | Step::Write(_) | Step::DummyWrite(_))
    }

    /// The step is a read cycle, which RDY low holds.
    pub fn is_read(self) -> bool {
        matches!(self, Step::FetchOp | Step::Read(..))
    }
}

/// An operand byte at PC.
pub const FETCH_DATA: Step = Step::Read(At::Pc, To::Data);
/// An address's low byte at PC (a zero-page address as it is).
pub const FETCH_LO: Step = Step::Read(At::Pc, To::Lo);
/// An address's high byte at PC.
pub const FETCH_HI: Step = Step::Read(At::Pc, To::Hi);
/// The read at PC a one-byte opcode makes and drops.
pub const DUMMY_PC: Step = Step::Read(At::PcStay, To::Drop);

/// Addressing modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Imm,
    Zp,
    Abs,
}

/// The program `p` before sealing, or None for an opcode not emulated (the core jams on it).
pub(super) fn build(p: Program) -> Option<Vec<Step>> {
    match p {
        Program::Next => Some(vec![Step::FetchOp, Step::Decode]),
        Program::Reset => Some(reset()),
        Program::Op(op) => opcode(op).map(seal),
    }
}

/// RESET: two reads at PC (the first where the opcode fetch would be), three dummy stack reads
/// that move S down as pushes would (S - 3; nothing is written), then the vector at $FFFC with I
/// set. 7 cycles.
fn reset() -> Vec<Step> {
    let stack = Step::Read(At::Push, To::Drop);
    vec![
        DUMMY_PC,
        DUMMY_PC,
        stack,
        stack,
        stack,
        Step::Exec(reset_vector),
        Step::Read(At::Base, To::Lo),
        Step::Read(At::BaseNext, To::Hi),
        Step::Exec(jump),
    ]
}

/// An opcode's cycles after its fetch.
fn opcode(op: u8) -> Option<Vec<Step>> {
    Some(match op {
        0xEA => vec![DUMMY_PC],
        0xA9 => read(Mode::Imm, lda),
        0xA5 => read(Mode::Zp, lda),
        0xAD => read(Mode::Abs, lda),
        0x85 => write(Mode::Zp, sta),
        0x8D => write(Mode::Abs, sta),
        0x4C => vec![FETCH_LO, FETCH_HI, Step::Exec(jump)],
        _ => return None,
    })
}

/// The bus steps that leave a mode's effective address in `addr`.
fn address(mode: Mode) -> Vec<Step> {
    match mode {
        Mode::Imm => unreachable!("an immediate operand has no address"),
        Mode::Zp => vec![FETCH_LO],
        Mode::Abs => vec![FETCH_LO, FETCH_HI],
    }
}

/// A read instruction: the operand into `data`, then `f`.
fn read(mode: Mode, f: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = match mode {
        Mode::Imm => vec![FETCH_DATA],
        _ => {
            let mut s = address(mode);
            s.push(Step::Read(At::Addr, To::Data));
            s
        }
    };
    steps.push(Step::Exec(f));
    steps
}

/// A write instruction: `f` puts the byte in `data`, which is written at the address.
fn write(mode: Mode, f: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = address(mode);
    steps.extend([Step::Exec(f), Step::Write(At::Addr)]);
    steps
}

/// Puts a `Poll` before the last bus step, unless the program has its own. `SkipIf` counts are
/// relative, so a program whose skip covers that step must place its own `Poll` (as branches do).
fn seal(mut steps: Vec<Step>) -> Vec<Step> {
    if !steps.iter().any(|s| matches!(s, Step::Poll)) {
        let last = steps.iter().rposition(|s| s.is_bus()).expect("an opcode has a bus cycle after its fetch");
        let covers = |(i, s): (usize, &Step)| matches!(*s, Step::SkipIf(_, n) if i < last && last <= i + n as usize);
        debug_assert!(
            !steps.iter().enumerate().any(covers),
            "a SkipIf covers the step the Poll would go before: place the Poll in the program"
        );
        steps.insert(last, Step::Poll);
    }
    steps
}

fn reset_vector(c: &mut Mos6502) {
    c.base = 0xFFFC;
    c.p |= super::alu::I;
}

/// PC <- `addr`.
fn jump(c: &mut Mos6502) {
    c.pc = c.addr;
}

fn lda(c: &mut Mos6502) {
    c.a = c.data;
    c.set_nz(c.a);
}

fn sta(c: &mut Mos6502) {
    c.data = c.a;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poll_comes_before_the_last_bus_step() {
        for op in [0xEA, 0xA9, 0xA5, 0xAD, 0x85, 0x8D, 0x4C] {
            let steps = build(Program::Op(op)).unwrap();
            let poll = steps.iter().position(|s| matches!(s, Step::Poll)).unwrap();
            let last = steps.iter().rposition(|s| s.is_bus()).unwrap();
            assert_eq!(poll + 1, last, "opcode {op:02X}");
        }
    }

    #[test]
    fn opcodes_not_emulated_have_no_program() {
        assert!(build(Program::Op(0x02)).is_none());
    }
}
