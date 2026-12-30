//! The programs: each opcode's cycles after its fetch, and RESET's, as steps the sequencer in
//! `mod.rs` runs one bus cycle a tick. They follow the per-cycle tables of 64doc ("6502.txt"), and
//! "No More Secrets" ("NMOS 6510 Unintended Opcodes") for the undocumented opcodes; SingleStepTests'
//! vectors check all 256.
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
//! **An addressing mode** is a run of bus steps that leaves the effective address in `addr` (see
//! `address`). Every cycle of it is a bus access, so the chip's internal work shows as dummy reads:
//! - zp,X and zp,Y read the zero-page address before adding the index (the sum stays in page 0);
//!   (zp,X) reads its pointer the same way before adding X.
//! - abs,X, abs,Y and (zp),Y add the index to the low byte first: an `Exec` puts the right address
//!   in `base` and the one with the unfixed high byte in `addr`. The next cycle reads at `addr`; a
//!   read instruction uses that byte when no page was crossed (a `SkipIf` over the dummy read and
//!   the fix), every other instruction drops it and goes on at the fixed address.
//! - (zp,X), (zp),Y and JMP (ind) read their pointer with `Read(Base, Lo)` and
//!   `Read(BaseNext, Hi)`, `BaseNext` staying in the pointer's page: (zp) pointers wrap in page 0,
//!   and JMP ($10FF) takes its high byte from $1000.
//!
//! **The instruction kinds.** A read instruction reads the operand and computes; a write computes
//! `data` and writes it; a read-modify-write reads, writes the byte back unchanged (the dummy
//! write) while it computes, then writes the result. Stack and control-flow opcodes (PHA, PLA, JSR,
//! RTS, RTI, BRK, JMP, the branches) have programs of their own, written from 64doc's tables.
//!
//! **Interrupt polling.** The 6502 samples IRQ and NMI on the cycle before an instruction's last.
//! `seal` puts a `Poll` before an opcode's last bus step unless the program places its own (a
//! branch, whose last cycle depends on the outcome). The `Exec` after the last bus step runs after
//! the poll, which is why CLI, SEI and PLP act one instruction late (RTI's pull of P comes before
//! the poll, so it acts at once). BRK, like the IRQ and NMI sequences it shares its cycles with, has
//! no poll: the instruction after it always runs.
//!
//! **The unstable opcodes.** ANE ($8B) and LXA ($AB) OR A with a constant that varies between chips
//! (`ane_magic`, `lxa_magic`). SHA, SHX, SHY and TAS store a register ANDed with the base address's
//! high byte + 1, and when the index crosses a page that same value becomes the high byte of the
//! address written: the chip's address and data buses collide on that cycle.
//!
//! **JAM.** The twelve JAM opcodes ($02, $12, ... $F2) read the byte after the opcode, then $FFFF,
//! $FFFE and $FFFE, and stop: from then on the core reads $FFFF every cycle and only RESET frees it.

use super::alu::{B, C, D, I, N, U, V, Z};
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
    /// #nn: the byte after the opcode.
    Imm,
    /// nn: page 0.
    Zp,
    /// nn,X: page 0, wrapping.
    ZpX,
    /// nn,Y: page 0, wrapping.
    ZpY,
    /// nnnn.
    Abs,
    /// nnnn,X.
    AbsX,
    /// nnnn,Y.
    AbsY,
    /// (nn,X): the pointer at nn + X in page 0.
    IndX,
    /// (nn),Y: the pointer at nn in page 0, plus Y.
    IndY,
}

use Mode::*;

/// The modes of the ALU column (opcodes %aaabbb01) and its undocumented twin (%aaabbb11), by bits
/// 2-4 of the opcode.
const ALU_MODES: [Mode; 8] = [IndX, Zp, Imm, Abs, IndY, ZpX, AbsY, AbsX];

/// The program `p`, sealed (see `seal`). Every opcode has one.
pub(super) fn build(p: Program) -> Vec<Step> {
    match p {
        Program::Next => vec![Step::FetchOp, Step::Decode],
        Program::Reset => reset(),
        Program::Irq => interrupt(|c| c.irq_vector()),
        Program::Nmi => interrupt(nmi_vector),
        // BRK is the interrupt sequence and doesn't poll (see `interrupt`)
        Program::Op(0x00) => opcode(0x00),
        Program::Op(op) => seal(opcode(op)),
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

/// An opcode's cycles after its fetch. The opcode's bits are %aaabbbcc: `cc` picks the column
/// group, `aaa` (the row) the operation and `bbb` the addressing mode, with the exceptions the
/// arms before the general ones take.
fn opcode(op: u8) -> Vec<Step> {
    let row = (op >> 5) as usize;
    let bbb = op >> 2 & 7;
    match op & 3 {
        // ORA AND EOR ADC STA LDA CMP SBC
        1 => match (row, ALU_MODES[bbb as usize]) {
            (4, Imm) => read(Imm, nop),
            (4, mode) => write(mode, sta),
            (_, mode) => read(mode, [ora, and, eor, adc, nop, lda, cmp, sbc][row]),
        },
        // the undocumented twin: the RMW of column 2 combined with the ALU operation of column 1.
        // In rows 4 and 5 (the SAX/LAX family, like STX/LDX in column 2) the slots that index with X
        // elsewhere index with Y: ZpX is zp,Y and AbsX is abs,Y, as the X register is an operand.
        3 => match (row, ALU_MODES[bbb as usize]) {
            (_, Imm) => read(Imm, [anc, anc, alr, arr, ane, lxa, sbx, sbc][row]),
            (4, IndY) => unstable_store(IndY, sha),
            (4, AbsY) => unstable_store(AbsY, tas),
            (4, AbsX) => unstable_store(AbsY, sha),
            (4, ZpX) => write(ZpY, sax),
            (4, mode) => write(mode, sax),
            (5, AbsY) => read(AbsY, las),
            (5, AbsX) => read(AbsY, lax),
            (5, ZpX) => read(ZpY, lax),
            (5, mode) => read(mode, lax),
            (_, mode) => rmw(mode, [slo, rla, sre, rra, nop, nop, dcp, isc][row]),
        },
        // ASL ROL LSR ROR STX LDX DEC INC, the register transfers, and JAM
        2 => match (row, bbb) {
            (5, 0) => read(Imm, ldx),
            (4 | 6 | 7, 0) => read(Imm, nop),
            (_, 0 | 4) => jam(),
            (_, 2) => implied([asl_a, rol_a, lsr_a, ror_a, txa, tax, dex, nop][row]),
            (_, 6) => implied([nop, nop, nop, nop, txs, tsx, nop, nop][row]),
            (4, 7) => unstable_store(AbsY, shx),
            (4 | 5, _) => {
                // STX and LDX can't index with X: the zp,X and abs,X slots are zp,Y and abs,Y
                let mode = [Zp, Zp, Zp, Abs, Zp, ZpY, Zp, AbsY][bbb as usize];
                if row == 4 { write(mode, stx) } else { read(mode, ldx) }
            }
            (_, _) => {
                let mode = [Zp, Zp, Zp, Abs, Zp, ZpX, Zp, AbsX][bbb as usize];
                rmw(mode, [asl, rol, lsr, ror, nop, nop, dec, inc][row])
            }
        },
        // the control column: BRK JSR RTI RTS, stack, branches, flags, BIT, JMP, STY LDY CPY CPX
        _ => match (row, bbb) {
            (0, 0) => brk(),
            (1, 0) => jsr(),
            (2, 0) => rti(),
            (3, 0) => rts(),
            (_, 4) => branch(),
            (_, 2) => match row {
                0 => vec![DUMMY_PC, Step::Exec(php), Step::Write(At::Push)],
                1 => pull(plp),
                2 => vec![DUMMY_PC, Step::Exec(pha), Step::Write(At::Push)],
                3 => pull(pla),
                _ => implied([dey, tay, iny, inx][row - 4]),
            },
            (_, 6) => implied([clc, sec, cli, sei, tya, clv, cld, sed][row]),
            (2, 3) => vec![FETCH_LO, FETCH_HI, Step::Exec(jump)],
            (3, 3) => vec![
                FETCH_LO,
                FETCH_HI,
                Step::Exec(pointer),
                Step::Read(At::Base, To::Lo),
                Step::Read(At::BaseNext, To::Hi),
                Step::Exec(jump),
            ],
            (4, 7) => unstable_store(AbsX, shy),
            (_, _) => {
                let mode = [Imm, Zp, Imm, Abs, Imm, ZpX, Imm, AbsX][bbb as usize];
                match row {
                    1 if matches!(mode, Zp | Abs) => read(mode, bit),
                    4 if mode == Imm => read(Imm, nop),
                    4 => write(mode, sty),
                    5 => read(mode, ldy),
                    6 if matches!(mode, Imm | Zp | Abs) => read(mode, cpy),
                    7 if matches!(mode, Imm | Zp | Abs) => read(mode, cpx),
                    _ => read(mode, nop),
                }
            }
        },
    }
}

/// The bus steps that leave a mode's effective address in `addr`. With `always`, the indexed
/// modes always spend the cycle at the unfixed address (writes and read-modify-writes); without
/// it, only when the index crosses a page (reads).
fn address(mode: Mode, always: bool) -> Vec<Step> {
    let indexed = |mut steps: Vec<Step>, index: fn(&mut Mos6502)| {
        steps.push(Step::Exec(index));
        if !always {
            steps.push(Step::SkipIf(same_page, 2));
        }
        steps.extend([Step::Read(At::Addr, To::Drop), Step::Exec(fix)]);
        steps
    };
    match mode {
        Imm => unreachable!("an immediate operand has no address"),
        Zp => vec![FETCH_LO],
        ZpX => vec![FETCH_LO, Step::Read(At::Addr, To::Drop), Step::Exec(zp_x)],
        ZpY => vec![FETCH_LO, Step::Read(At::Addr, To::Drop), Step::Exec(zp_y)],
        Abs => vec![FETCH_LO, FETCH_HI],
        AbsX => indexed(vec![FETCH_LO, FETCH_HI], index_x),
        AbsY => indexed(vec![FETCH_LO, FETCH_HI], index_y),
        IndX => vec![
            FETCH_LO,
            Step::Read(At::Addr, To::Drop),
            Step::Exec(pointer_x),
            Step::Read(At::Base, To::Lo),
            Step::Read(At::BaseNext, To::Hi),
        ],
        IndY => indexed(
            vec![FETCH_LO, Step::Exec(pointer), Step::Read(At::Base, To::Lo), Step::Read(At::BaseNext, To::Hi)],
            index_y,
        ),
    }
}

/// A read instruction: the operand into `data`, then `f`.
fn read(mode: Mode, f: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = match mode {
        Imm => vec![FETCH_DATA],
        _ => {
            let mut s = address(mode, false);
            s.push(Step::Read(At::Addr, To::Data));
            s
        }
    };
    steps.push(Step::Exec(f));
    steps
}

/// A write instruction: `f` puts the byte in `data`, which is written at the address.
fn write(mode: Mode, f: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = address(mode, true);
    steps.extend([Step::Exec(f), Step::Write(At::Addr)]);
    steps
}

/// A read-modify-write instruction: the byte is read, written back unchanged while `f` computes,
/// then written as `f` left it.
fn rmw(mode: Mode, f: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = address(mode, true);
    steps.extend([Step::Read(At::Addr, To::Data), Step::DummyWrite(At::Addr), Step::Exec(f), Step::Write(At::Addr)]);
    steps
}

/// SHA, SHX, SHY, TAS: a write whose address is fixed by `f` rather than by the mode (see
/// `high_and`), so the mode's final fix is left out.
fn unstable_store(mode: Mode, f: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = address(mode, true);
    let fix = steps.pop();
    debug_assert!(matches!(fix, Some(Step::Exec(_))));
    steps.extend([Step::Exec(f), Step::Write(At::Addr)]);
    steps
}

/// A one-byte instruction: the dummy read of the next byte, then `f`.
fn implied(f: fn(&mut Mos6502)) -> Vec<Step> {
    vec![DUMMY_PC, Step::Exec(f)]
}

/// PLA, PLP: the dummy read of the next byte, a dummy read of the stack as S moves up, the pull.
fn pull(f: fn(&mut Mos6502)) -> Vec<Step> {
    vec![DUMMY_PC, Step::Read(At::Pull, To::Drop), Step::Read(At::Stack, To::Data), Step::Exec(f)]
}

/// JSR: the target's low byte, a dummy stack read, the return address (the JSR's last byte)
/// pushed high byte first, then the target's high byte, read only now: a push may have changed it.
fn jsr() -> Vec<Step> {
    vec![
        FETCH_LO,
        Step::Read(At::Stack, To::Drop),
        Step::Exec(pc_hi),
        Step::Write(At::Push),
        Step::Exec(pc_lo),
        Step::Write(At::Push),
        FETCH_HI,
        Step::Exec(jump),
    ]
}

/// RTS: the dummy read of the next byte, a dummy stack read, the address pulled, then a dummy read
/// at it as PC moves past the JSR's last byte.
fn rts() -> Vec<Step> {
    vec![
        DUMMY_PC,
        Step::Read(At::Pull, To::Drop),
        Step::Read(At::Pull, To::Lo),
        Step::Read(At::Stack, To::Hi),
        Step::Exec(jump),
        Step::Read(At::Pc, To::Drop),
    ]
}

/// RTI: as RTS but P is pulled first, and PC is the address pulled.
fn rti() -> Vec<Step> {
    vec![
        DUMMY_PC,
        Step::Read(At::Pull, To::Drop),
        Step::Read(At::Pull, To::Data),
        Step::Exec(plp),
        Step::Read(At::Pull, To::Lo),
        Step::Read(At::Stack, To::Hi),
        Step::Exec(jump),
    ]
}

/// BRK: the byte after the opcode is read and skipped, then the interrupt sequence's pushes
/// (P with B and bit 5 set) and vector, an NMI's hijack included. 7 cycles with the fetch.
fn brk() -> Vec<Step> {
    let mut steps = vec![Step::Read(At::Pc, To::Drop)];
    steps.extend(pushes_and_vector(php, |c| c.irq_vector()));
    steps
}

/// An IRQ's or NMI's sequence, in place of the next instruction: a dummy read at PC where the
/// opcode fetch would be and another of the byte after it (PC kept, so the pushed address is the
/// instruction's that was not run), then PCH, PCL, P with B clear, and the vector. 7 cycles.
///
/// BRK and these sequences have no `Poll`: when they end the next instruction runs, whatever the
/// lines do. An NMI edge latched after the vector's choice is taken after that instruction (its
/// poll sees the latch), and an IRQ still held is masked by the I the sequence set.
fn interrupt(vector: fn(&mut Mos6502)) -> Vec<Step> {
    let mut steps = vec![DUMMY_PC, DUMMY_PC];
    steps.extend(pushes_and_vector(|c| c.data = (c.p & !B) | U, vector));
    steps
}

/// PCH, PCL and P (as `p` makes it) pushed; `vector` chooses the vector in `base` on the cycle P
/// is pushed (where an NMI hijacks BRK and IRQ), then its two bytes are read and jumped to.
fn pushes_and_vector(p: fn(&mut Mos6502), vector: fn(&mut Mos6502)) -> Vec<Step> {
    vec![
        Step::Exec(pc_hi),
        Step::Write(At::Push),
        Step::Exec(pc_lo),
        Step::Write(At::Push),
        Step::Exec(p),
        Step::Write(At::Push),
        Step::Exec(vector),
        Step::Read(At::Base, To::Lo),
        Step::Read(At::BaseNext, To::Hi),
        Step::Exec(jump),
    ]
}

/// A branch: 2 cycles not taken; taken, a third (a dummy read of the next opcode while the offset
/// is added to PC's low byte) and, when that crosses a page, a fourth (a dummy read at the unfixed
/// PC). Interrupts are polled before the offset's fetch, and again before the fourth cycle: a taken
/// branch that stays in its page doesn't poll on its last cycle.
fn branch() -> Vec<Step> {
    vec![
        Step::Poll,
        FETCH_DATA,
        Step::SkipIf(not_taken, 6),
        DUMMY_PC,
        Step::Exec(branch_lo),
        Step::SkipIf(pc_same_page, 3),
        Step::Poll,
        DUMMY_PC,
        Step::Exec(branch_fix),
    ]
}

/// The cycles a JAM opcode takes, its fetch included, before the core is jammed.
pub const JAM_CYCLES: u32 = 5;

/// JAM: the byte after the opcode, $FFFF, $FFFE twice, and the core stops (see `Mos6502::tick`).
fn jam() -> Vec<Step> {
    vec![
        DUMMY_PC,
        Step::Exec(|c| c.base = 0xFFFF),
        Step::Read(At::Base, To::Drop),
        Step::Exec(|c| c.base = 0xFFFE),
        Step::Read(At::Base, To::Drop),
        Step::Read(At::Base, To::Drop),
        Step::Exec(|c| c.jammed = Some(c.opcode)),
    ]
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

// The addressing modes' and the control flow's computations.

fn reset_vector(c: &mut Mos6502) {
    c.base = 0xFFFC;
    c.p |= I;
}

/// The NMI sequence's vector, $FFFA, and I set.
fn nmi_vector(c: &mut Mos6502) {
    c.base = 0xFFFA;
    c.p |= I;
}

/// PC <- `addr`.
fn jump(c: &mut Mos6502) {
    c.pc = c.addr;
}

/// The pointer in `addr` (zero page or absolute) moves to `base` to be read from.
fn pointer(c: &mut Mos6502) {
    c.base = c.addr;
}

/// (zp,X)'s pointer: zp + X in page 0.
fn pointer_x(c: &mut Mos6502) {
    c.base = (c.addr + c.x as u16) & 0xFF;
}

fn zp_x(c: &mut Mos6502) {
    c.addr = (c.addr + c.x as u16) & 0xFF;
}

fn zp_y(c: &mut Mos6502) {
    c.addr = (c.addr + c.y as u16) & 0xFF;
}

/// `base` <- `addr` + `i`; `addr` keeps its high byte (the cycle before the carry reaches it).
fn index(c: &mut Mos6502, i: u8) {
    c.base = c.addr.wrapping_add(i as u16);
    c.addr = (c.addr & 0xFF00) | (c.base & 0x00FF);
}

fn index_x(c: &mut Mos6502) {
    index(c, c.x);
}

fn index_y(c: &mut Mos6502) {
    index(c, c.y);
}

/// The index crossed no page: the unfixed address is the right one.
fn same_page(c: &Mos6502) -> bool {
    c.addr == c.base
}

fn fix(c: &mut Mos6502) {
    c.addr = c.base;
}

fn pc_hi(c: &mut Mos6502) {
    c.data = (c.pc >> 8) as u8;
}

fn pc_lo(c: &mut Mos6502) {
    c.data = c.pc as u8;
}

/// The branch's condition is false. Bits 6-7 of the opcode pick the flag (N, V, C, Z), bit 5 the
/// value that branches.
fn not_taken(c: &Mos6502) -> bool {
    let flag = [N, V, C, Z][(c.opcode >> 6) as usize];
    (c.p & flag != 0) != (c.opcode & 0x20 != 0)
}

/// The target into `base`; PC takes its low byte only.
fn branch_lo(c: &mut Mos6502) {
    c.base = c.pc.wrapping_add(c.data as i8 as u16);
    c.pc = (c.pc & 0xFF00) | (c.base & 0x00FF);
}

fn pc_same_page(c: &Mos6502) -> bool {
    c.pc == c.base
}

fn branch_fix(c: &mut Mos6502) {
    c.pc = c.base;
}

// The operations: `data` is the operand (read instructions, RMW) or the byte to write.

fn nop(_: &mut Mos6502) {}

fn lda(c: &mut Mos6502) {
    c.a = c.data;
    c.set_nz(c.a);
}

fn ldx(c: &mut Mos6502) {
    c.x = c.data;
    c.set_nz(c.x);
}

fn ldy(c: &mut Mos6502) {
    c.y = c.data;
    c.set_nz(c.y);
}

fn sta(c: &mut Mos6502) {
    c.data = c.a;
}

fn stx(c: &mut Mos6502) {
    c.data = c.x;
}

fn sty(c: &mut Mos6502) {
    c.data = c.y;
}

fn ora(c: &mut Mos6502) {
    c.a |= c.data;
    c.set_nz(c.a);
}

fn and(c: &mut Mos6502) {
    c.a &= c.data;
    c.set_nz(c.a);
}

fn eor(c: &mut Mos6502) {
    c.a ^= c.data;
    c.set_nz(c.a);
}

fn adc(c: &mut Mos6502) {
    c.adc(c.data);
}

fn sbc(c: &mut Mos6502) {
    c.sbc(c.data);
}

fn cmp(c: &mut Mos6502) {
    c.compare(c.a, c.data);
}

fn cpx(c: &mut Mos6502) {
    c.compare(c.x, c.data);
}

fn cpy(c: &mut Mos6502) {
    c.compare(c.y, c.data);
}

fn bit(c: &mut Mos6502) {
    c.bit(c.data);
}

fn asl(c: &mut Mos6502) {
    c.data = c.asl(c.data);
}

fn lsr(c: &mut Mos6502) {
    c.data = c.lsr(c.data);
}

fn rol(c: &mut Mos6502) {
    c.data = c.rol(c.data);
}

fn ror(c: &mut Mos6502) {
    c.data = c.ror(c.data);
}

fn inc(c: &mut Mos6502) {
    c.data = c.data.wrapping_add(1);
    c.set_nz(c.data);
}

fn dec(c: &mut Mos6502) {
    c.data = c.data.wrapping_sub(1);
    c.set_nz(c.data);
}

fn asl_a(c: &mut Mos6502) {
    c.a = c.asl(c.a);
}

fn lsr_a(c: &mut Mos6502) {
    c.a = c.lsr(c.a);
}

fn rol_a(c: &mut Mos6502) {
    c.a = c.rol(c.a);
}

fn ror_a(c: &mut Mos6502) {
    c.a = c.ror(c.a);
}

fn inx(c: &mut Mos6502) {
    c.x = c.x.wrapping_add(1);
    c.set_nz(c.x);
}

fn iny(c: &mut Mos6502) {
    c.y = c.y.wrapping_add(1);
    c.set_nz(c.y);
}

fn dex(c: &mut Mos6502) {
    c.x = c.x.wrapping_sub(1);
    c.set_nz(c.x);
}

fn dey(c: &mut Mos6502) {
    c.y = c.y.wrapping_sub(1);
    c.set_nz(c.y);
}

fn tax(c: &mut Mos6502) {
    c.x = c.a;
    c.set_nz(c.x);
}

fn tay(c: &mut Mos6502) {
    c.y = c.a;
    c.set_nz(c.y);
}

fn txa(c: &mut Mos6502) {
    c.a = c.x;
    c.set_nz(c.a);
}

fn tya(c: &mut Mos6502) {
    c.a = c.y;
    c.set_nz(c.a);
}

fn tsx(c: &mut Mos6502) {
    c.x = c.s;
    c.set_nz(c.x);
}

fn txs(c: &mut Mos6502) {
    c.s = c.x;
}

fn clc(c: &mut Mos6502) {
    c.p &= !C;
}

fn sec(c: &mut Mos6502) {
    c.p |= C;
}

fn cli(c: &mut Mos6502) {
    c.p &= !I;
}

fn sei(c: &mut Mos6502) {
    c.p |= I;
}

fn clv(c: &mut Mos6502) {
    c.p &= !V;
}

fn cld(c: &mut Mos6502) {
    c.p &= !D;
}

fn sed(c: &mut Mos6502) {
    c.p |= D;
}

/// P as PHP and BRK push it: B and bit 5 set.
fn php(c: &mut Mos6502) {
    c.data = c.p | B | U;
}

fn pha(c: &mut Mos6502) {
    c.data = c.a;
}

fn pla(c: &mut Mos6502) {
    c.a = c.data;
    c.set_nz(c.a);
}

/// P from the stack (PLP, RTI): B isn't a latch and bit 5 is always 1.
fn plp(c: &mut Mos6502) {
    c.p = (c.data & !B) | U;
}

// The undocumented operations ("NMOS 6510 Unintended Opcodes").

/// SLO: ASL the byte, ORA it.
fn slo(c: &mut Mos6502) {
    asl(c);
    ora(c);
}

/// RLA: ROL the byte, AND it.
fn rla(c: &mut Mos6502) {
    rol(c);
    and(c);
}

/// SRE: LSR the byte, EOR it.
fn sre(c: &mut Mos6502) {
    lsr(c);
    eor(c);
}

/// RRA: ROR the byte, ADC it (with ROR's carry).
fn rra(c: &mut Mos6502) {
    ror(c);
    adc(c);
}

/// DCP: DEC the byte, CMP it.
fn dcp(c: &mut Mos6502) {
    c.data = c.data.wrapping_sub(1);
    cmp(c);
}

/// ISC: INC the byte, SBC it.
fn isc(c: &mut Mos6502) {
    c.data = c.data.wrapping_add(1);
    sbc(c);
}

/// SAX: A AND X stored; no flags.
fn sax(c: &mut Mos6502) {
    c.data = c.a & c.x;
}

/// LAX: A and X loaded.
fn lax(c: &mut Mos6502) {
    lda(c);
    c.x = c.a;
}

/// LAS: A, X and S all become the byte AND S.
fn las(c: &mut Mos6502) {
    c.s &= c.data;
    c.data = c.s;
    lax(c);
}

/// ANC: AND, and C copies N.
fn anc(c: &mut Mos6502) {
    and(c);
    c.set_flag(C, c.a & 0x80 != 0);
}

/// ALR: AND, then LSR A.
fn alr(c: &mut Mos6502) {
    c.a &= c.data;
    c.a = c.lsr(c.a);
}

fn arr(c: &mut Mos6502) {
    c.arr(c.data);
}

/// SBX: X = (A AND X) - the byte, without borrow; C and N Z as CMP sets them.
fn sbx(c: &mut Mos6502) {
    let ax = c.a & c.x;
    c.compare(ax, c.data);
    c.x = ax.wrapping_sub(c.data);
}

/// ANE: A = (A OR magic) AND X AND the byte.
fn ane(c: &mut Mos6502) {
    c.a = (c.a | c.ane_magic) & c.x & c.data;
    c.set_nz(c.a);
}

/// LXA: A = X = (A OR magic) AND the byte.
fn lxa(c: &mut Mos6502) {
    c.a = (c.a | c.lxa_magic) & c.data;
    c.x = c.a;
    c.set_nz(c.a);
}

/// The store of SHA, SHX, SHY and TAS: `v` ANDed with the base address's high byte + 1 (in `addr`,
/// still unfixed) is the byte written; when the index crossed a page, it is also the high byte of
/// the address written.
fn high_and(c: &mut Mos6502, v: u8) {
    let v = v & ((c.addr >> 8) as u8).wrapping_add(1);
    c.addr = if c.addr == c.base { c.base } else { (v as u16) << 8 | (c.base & 0x00FF) };
    c.data = v;
}

fn sha(c: &mut Mos6502) {
    high_and(c, c.a & c.x);
}

fn shx(c: &mut Mos6502) {
    high_and(c, c.x);
}

fn shy(c: &mut Mos6502) {
    high_and(c, c.y);
}

/// TAS: S = A AND X, then stored as SHA stores.
fn tas(c: &mut Mos6502) {
    c.s = c.a & c.x;
    high_and(c, c.s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poll_comes_before_the_last_bus_step() {
        for op in (1..=255u8).filter(|op| op & 0x1F != 0x10) {
            let steps = build(Program::Op(op));
            let poll = steps.iter().position(|s| matches!(s, Step::Poll)).unwrap();
            let last = steps.iter().rposition(|s| s.is_bus()).unwrap();
            assert_eq!(poll + 1, last, "opcode {op:02X}");
        }
    }

    #[test]
    fn jam_cycles_counts_the_jam_program() {
        assert_eq!(1 + build(Program::Op(0x02)).iter().filter(|s| s.is_bus()).count() as u32, JAM_CYCLES);
    }

    #[test]
    fn brk_and_the_interrupt_sequences_do_not_poll() {
        for p in [Program::Op(0x00), Program::Irq, Program::Nmi, Program::Reset] {
            assert!(!build(p).iter().any(|s| matches!(s, Step::Poll)), "{p:?}");
        }
        for p in [Program::Op(0x00), Program::Irq, Program::Nmi, Program::Reset] {
            assert_eq!(build(p).iter().filter(|s| s.is_bus()).count(), 6 + (p != Program::Op(0)) as usize);
        }
    }

    /// The cycles each opcode takes without a page cross or a taken branch (64doc's table; JAM
    /// counts the cycles until it stops).
    #[test]
    fn cycle_counts_match_the_table() {
        #[rustfmt::skip]
        const CYCLES: [u8; 256] = [
            7,6,5,8,3,3,5,5,3,2,2,2,4,4,6,6, 2,5,5,8,4,4,6,6,2,4,2,7,4,4,7,7,
            6,6,5,8,3,3,5,5,4,2,2,2,4,4,6,6, 2,5,5,8,4,4,6,6,2,4,2,7,4,4,7,7,
            6,6,5,8,3,3,5,5,3,2,2,2,3,4,6,6, 2,5,5,8,4,4,6,6,2,4,2,7,4,4,7,7,
            6,6,5,8,3,3,5,5,4,2,2,2,5,4,6,6, 2,5,5,8,4,4,6,6,2,4,2,7,4,4,7,7,
            2,6,2,6,3,3,3,3,2,2,2,2,4,4,4,4, 2,6,5,6,4,4,4,4,2,5,2,5,5,5,5,5,
            2,6,2,6,3,3,3,3,2,2,2,2,4,4,4,4, 2,5,5,5,4,4,4,4,2,4,2,4,4,4,4,4,
            2,6,2,8,3,3,5,5,2,2,2,2,4,4,6,6, 2,5,5,8,4,4,6,6,2,4,2,7,4,4,7,7,
            2,6,2,8,3,3,5,5,2,2,2,2,4,4,6,6, 2,5,5,8,4,4,6,6,2,4,2,7,4,4,7,7,
        ];
        for op in 0..=255u8 {
            let bus = build(Program::Op(op)).iter().filter(|s| s.is_bus()).count();
            let skipped = if op & 0x1F == 0x10 { 2 } else { 0 };
            let cross = build(Program::Op(op)).iter().any(|s| matches!(s, Step::SkipIf(_, 2)));
            assert_eq!(1 + bus - skipped - cross as usize, CYCLES[op as usize] as usize, "opcode {op:02X}");
        }
    }
}
