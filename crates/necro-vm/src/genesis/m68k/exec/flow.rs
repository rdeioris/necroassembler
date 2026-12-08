//! Program flow: Bcc, BRA, BSR, DBcc, JMP, JSR, RTS, RTR, RTE, TRAP, TRAPV, CHK, STOP and RESET.
//!
//! A jump empties the prefetch queue: PC goes to the target, an `Np` fetches the target's first
//! word, `Ir` latches it as the next opcode and a last `Np` fetches the word after it. The 68000
//! takes the target's first word before it pushes anything (JSR) and fetches it even when it then
//! discards it (DBcc with an expired counter). A target at an odd address is an address error,
//! raised by that first fetch (`M68k::bus_clock`). A displacement is relative to the word after
//! the opcode: PC - 2 while the queue still holds the instruction's words.
//!
//! The returns pop their words from the stack in the order the vectors give: RTS the PC, high word
//! first; RTR and RTE the PC's high word, then the status word below it, then the PC's low word.
//! RTE, STOP and RESET are privileged. TRAP, TRAPV and CHK raise their exceptions (vectors 32-47,
//! 7 and 6; `exceptions.rs`); they raise before the `Ir`, so IRD still holds the instruction.
//! STOP loads SR and stops the 68000 until an interrupt or a trace wakes it.

use super::{condition, opcode, privileged, reg_x, C, N, V, Z};
use crate::genesis::m68k::ea::{self, Mode, Size};
use crate::genesis::m68k::{At, M68k, Op, Sz, STOPPED};
use crate::genesis::timing::RESET_LINE;

/// The program of a flow instruction, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    let mut ops = vec![];
    match op {
        0x4E40..=0x4E4F => ops.push(Op::Do(|c| c.raise(32 + (opcode(c) & 0xF) as u8))),
        0x4E70 => reset(&mut ops),
        0x4E72 => stop(&mut ops),
        0x4E73 => returns(&mut ops, Return::Rte),
        0x4E75 => returns(&mut ops, Return::Rts),
        0x4E76 => trapv(&mut ops),
        0x4E77 => returns(&mut ops, Return::Rtr),
        _ if op & 0xFF80 == 0x4E80 => {
            let ea = Mode::from_ea(op)?;
            if !ea.is_control() {
                return None;
            }
            jump(&mut ops, ea, op & 0x40 == 0);
        }
        _ if op & 0xF1C0 == 0x4180 => {
            let ea = Mode::from_ea(op)?;
            if !ea.is_data() {
                return None;
            }
            chk(&mut ops, ea);
        }
        _ if op & 0xF0F8 == 0x50C8 => dbcc(&mut ops),
        _ if op & 0xFF00 == 0x6100 => bsr(&mut ops),
        _ if op >> 12 == 6 => bcc(&mut ops, op & 0xFF == 0),
        _ => return None,
    }
    Some(ops)
}

/// The op index `n` ops past the current end of `ops`, for a `Jump`.
fn ahead(ops: &[Op], n: usize) -> u8 {
    u8::try_from(ops.len() + n).expect("a program under 256 ops")
}

/// The queue refilled from PC, which a Do has just set to the target.
fn fetch_target(ops: &mut Vec<Op>) {
    ops.extend([Op::Np, Op::Ir, Op::Np]);
}

/// A Bcc, BRA or BSR displacement: the opcode's low byte, or with a low byte of 0 the word in IRC.
fn displacement(c: &M68k) -> u32 {
    match opcode(c) as u8 {
        0 => c.irc as i16 as i32 as u32,
        d => d as i8 as i32 as u32,
    }
}

/// PC <- the branch target: the word after the opcode plus the displacement.
fn branch(c: &mut M68k) {
    c.pc = c.pc.wrapping_sub(2).wrapping_add(displacement(c));
}

/// PC <- DBcc's target: the word after the opcode plus the displacement word in IRC.
fn branch_w(c: &mut M68k) {
    c.pc = c.pc.wrapping_sub(2).wrapping_add(c.irc as i16 as i32 as u32);
}

/// Bcc and BRA: taken, two idle clocks and the target's refill (10 clocks). Not taken, four idle
/// clocks, and with a word displacement a prefetch past it (8 clocks, 12 with a word).
fn bcc(ops: &mut Vec<Op>, word: bool) {
    let not_taken = ahead(ops, 7);
    ops.push(Op::Jump(|c| !condition(c, opcode(c) >> 8), not_taken));
    ops.extend([Op::Idle(2), Op::Do(branch)]);
    fetch_target(ops);
    let end = ahead(ops, if word { 5 } else { 4 });
    ops.push(Op::Jump(|_| true, end));
    debug_assert_eq!(ops.len(), not_taken as usize);
    ops.push(Op::Idle(4));
    if word {
        ops.push(Op::Np);
    }
    ops.extend([Op::Ir, Op::Np]);
    debug_assert_eq!(ops.len(), end as usize);
}

/// `t.data` pushed as a long, high word first at the lower address.
fn push_long(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Do(|c| {
            c.a[7] = c.a[7].wrapping_sub(4);
            c.t.ea = c.a[7];
        }),
        Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
        Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
    ]);
}

/// BSR: two idle clocks, the return address pushed (past the displacement word, if any), then the
/// target's refill: 18 clocks.
fn bsr(ops: &mut Vec<Op>) {
    ops.extend([Op::Idle(2), Op::Do(|c| c.t.data = if opcode(c) as u8 == 0 { c.pc } else { c.pc.wrapping_sub(2) })]);
    push_long(ops);
    ops.push(Op::Do(branch));
    fetch_target(ops);
}

/// DBcc Dn,<label>: with the condition true, four idle clocks and a prefetch past the displacement
/// (12 clocks). Otherwise Dn's low word counts down: unless it went past 0 to -1 the branch is
/// taken (10 clocks). Past -1, the 68000 still fetches the target's first word, then goes on past
/// the displacement (14 clocks, the manual's figure: no vector reaches this case, so the order of
/// the fetches is the manual's three reads in the order the queue needs them).
fn dbcc(ops: &mut Vec<Op>) {
    let cc_true = ahead(ops, 17);
    ops.push(Op::Jump(|c| condition(c, opcode(c) >> 8), cc_true));
    ops.push(Op::Do(|c| {
        let n = (opcode(c) & 7) as usize;
        let w = (c.d[n] as u16).wrapping_sub(1);
        c.d[n] = (c.d[n] & 0xFFFF_0000) | w as u32;
        c.t.count = (w == 0xFFFF) as u32;
        c.t.src = c.pc;
    }));
    let expired = ahead(ops, 7);
    ops.push(Op::Jump(|c| c.t.count != 0, expired));
    ops.extend([Op::Idle(2), Op::Do(branch_w)]);
    fetch_target(ops);
    let end = ahead(ops, 1 + 8 + 4);
    ops.push(Op::Jump(|_| true, end));
    debug_assert_eq!(ops.len(), expired as usize);
    // the target's word, discarded; then the queue from past the displacement. UNVERIFIED: at an
    // odd target this fetch raises an address error; no vector shows whether the 68000 does.
    ops.extend([Op::Idle(2), Op::Do(branch_w), Op::Np, Op::Do(|c| c.pc = c.t.src), Op::Np, Op::Ir, Op::Np]);
    ops.push(Op::Jump(|_| true, end));
    debug_assert_eq!(ops.len(), cc_true as usize);
    ops.extend([Op::Idle(4), Op::Np, Op::Ir, Op::Np]);
    debug_assert_eq!(ops.len(), end as usize);
}

/// JMP <ea> and JSR <ea>: the target's address (`ea::jump_address`), its first word fetched, then
/// for JSR the return address pushed (the word after the instruction), then the second fetch.
fn jump(ops: &mut Vec<Op>, ea: Mode, jsr: bool) {
    ea::jump_address(ops, ea);
    if !jsr {
        ops.push(Op::Do(|c| c.pc = c.t.ea));
        fetch_target(ops);
        return;
    }
    // with an extension word the last one is in IRC, at PC - 2: the next instruction is at PC
    ops.push(Op::Do(if matches!(ea, Mode::Ind(_)) {
        |c| {
            c.t.data = c.pc.wrapping_sub(2);
            c.pc = c.t.ea;
        }
    } else {
        |c| {
            c.t.data = c.pc;
            c.pc = c.t.ea;
        }
    }));
    ops.push(Op::Np);
    push_long(ops);
    ops.extend([Op::Ir, Op::Np]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Return {
    Rts,
    Rtr,
    Rte,
}

/// RTS, RTR and (privileged) RTE: the words popped, then the queue refilled from the PC popped,
/// under RTE's new SR. RTS takes 16 clocks, RTR and RTE 20.
fn returns(ops: &mut Vec<Op>, kind: Return) {
    if kind == Return::Rte {
        privileged(ops);
    }
    ops.push(Op::Do(|c| c.t.ea = c.a[7]));
    if kind == Return::Rts {
        ops.extend([
            Op::Read { at: At::Ea(0), sz: Sz::Word, hi: true },
            Op::Read { at: At::Ea(2), sz: Sz::Word, hi: false },
            Op::Do(|c| {
                c.a[7] = c.a[7].wrapping_add(4);
                c.pc = c.t.data;
            }),
        ]);
    } else {
        // the vectors: the PC's high word, the status word, then the PC's low word
        ops.extend([
            Op::Read { at: At::Ea(2), sz: Sz::Word, hi: true },
            Op::Read { at: At::Ea(0), sz: Sz::Word, hi: false },
            Op::Do(|c| c.t.src = c.t.data & 0xFFFF),
            Op::Read { at: At::Ea(4), sz: Sz::Word, hi: false },
        ]);
        ops.push(Op::Do(if kind == Return::Rte {
            |c| {
                // SP moves past the frame before a change of S swaps the stack pointers
                c.a[7] = c.a[7].wrapping_add(6);
                c.pc = c.t.data;
                c.set_sr(c.t.src as u16);
            }
        } else {
            |c| {
                c.a[7] = c.a[7].wrapping_add(6);
                c.pc = c.t.data;
                c.set_sr((c.sr & 0xFF00) | (c.t.src as u16 & 0xFF));
            }
        }));
    }
    fetch_target(ops);
}

/// TRAPV: with V clear, a NOP. With V set the prefetch still runs, then exception 7, whose
/// processing the vectors start at once with the stack frame.
fn trapv(ops: &mut Vec<Op>) {
    let trap = ahead(ops, 4);
    ops.extend([Op::Jump(|c| c.sr & V != 0, trap), Op::Ir, Op::Np, Op::Jump(|_| true, trap + 2)]);
    ops.extend([Op::Np, Op::Do(|c| c.raise(7))]);
}

/// The outcomes of CHK's comparisons, in `t.count`.
const CHK_OK: u32 = 0;
const CHK_ABOVE: u32 = 1;
const CHK_NEGATIVE: u32 = 2;

/// CHK <ea>,Dn: Dn's low word against the word operand. Above it, N <- Dn's sign; else below 0,
/// N set; else N kept. Z, V and C are cleared and X kept (the vectors). Within the bounds, the
/// prefetch then six idle clocks (10 clocks with a register). Out of them the prefetch, then
/// exception 6 after four idle clocks (above) or six (negative); the processing (`exceptions.rs`) is taken
/// to start with the first four.
fn chk(ops: &mut Vec<Op>, ea: Mode) {
    ea::address(ops, ea, Size::W);
    ea::read(ops, ea, Size::W, false);
    ops.push(Op::Do(|c| {
        let (dn, bound) = (c.d[reg_x(c)] as i16, c.t.data as i16);
        let mut sr = c.sr & !(Z | V | C);
        c.t.count = if dn > bound {
            sr = if dn < 0 { sr | N } else { sr & !N };
            CHK_ABOVE
        } else if dn < 0 {
            sr |= N;
            CHK_NEGATIVE
        } else {
            CHK_OK
        };
        c.sr = sr;
    }));
    let trap = ahead(ops, 5);
    ops.extend([Op::Jump(|c| c.t.count != CHK_OK, trap), Op::Ir, Op::Np, Op::Idle(6)]);
    let end = ahead(ops, 1 + 4);
    ops.push(Op::Jump(|_| true, end));
    debug_assert_eq!(ops.len(), trap as usize);
    let raise = ahead(ops, 3);
    ops.extend([Op::Np, Op::Jump(|c| c.t.count == CHK_ABOVE, raise), Op::Idle(2), Op::Do(|c| c.raise(6))]);
    debug_assert_eq!(ops.len(), end as usize);
}

/// STOP #<data> (privileged): SR <- the immediate, in IRC, then the 68000 stops with PC on the
/// next instruction, until an interrupt above the new mask, a trace or a reset. No prefetch, four
/// clocks (the manual's figure: no vector file covers STOP).
fn stop(ops: &mut Vec<Op>) {
    privileged(ops);
    ops.extend([Op::Do(|c| c.set_sr(c.irc)), Op::Idle(4), Op::Do(|c| c.waiting = Some(STOPPED))]);
}

/// RESET (privileged): the RESET line asserted for `RESET_LINE` clocks, after four idle clocks
/// (the vectors), then the prefetch: 132 clocks. Nothing on the Mega Drive answers the line.
fn reset(ops: &mut Vec<Op>) {
    privileged(ops);
    ops.extend([Op::Idle(4), Op::Idle(RESET_LINE), Op::Ir, Op::Np]);
}

#[cfg(test)]
mod tests {
    use crate::genesis::m68k::testbus::TestBus;
    use crate::genesis::m68k::tests::{clocks_to_retire, exception, run};
    use crate::genesis::m68k::M68k;
    use crate::{Component, Reader, Writer};

    #[test]
    fn branches_refill_the_prefetch_queue_from_the_target() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x6004, 0x4E71); // bra.s to 1006h
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 10);
        let fetches: Vec<u32> = bus.log.iter().map(|l| l.1).collect();
        assert_eq!(fetches, [0x1006, 0x1008]);
        assert_eq!(cpu.ird_pc, 0x1006);

        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.sr = 0x2704; // Z set
        cpu.begin_at(0x1000, 0x6604, 0x4E71); // bne.s, not taken
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 8);
    }

    fn exec(ird: u16, irc: u16, setup: impl Fn(&mut M68k, &mut TestBus)) -> (M68k, TestBus, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        setup(&mut cpu, &mut bus);
        cpu.begin_at(0x1000, ird, irc);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (cpu, bus, n)
    }

    #[test]
    fn bsr_pushes_the_return_address_and_rts_pops_it() {
        // bsr.w to 1100h, then rts
        let (cpu, bus, n) = exec(0x6100, 0x00FE, |_, b| b.set_word(0x1100, 0x4E75));
        assert_eq!(
            (cpu.ird_pc, cpu.ird, cpu.a[7], bus.word(0x7FFC), bus.word(0x7FFE), n),
            (0x1100, 0x4E75, 0x7FFC, 0, 0x1004, 18)
        );
        let (cpu, _, n) = exec(0x4E75, 0x4E71, |c, b| {
            c.a[7] = 0x7FFC;
            b.set_long(0x7FFC, 0x1004);
        });
        assert_eq!((cpu.ird_pc, cpu.a[7], n), (0x1004, 0x8000, 16));
    }

    #[test]
    fn jsr_fetches_the_target_before_it_pushes() {
        // jsr (a0)
        let (cpu, bus, n) = exec(0x4E90, 0x4E71, |c, _| c.a[0] = 0x2000);
        let order: Vec<u32> = bus.log.iter().map(|l| l.1).collect();
        assert_eq!(order, [0x2000, 0x7FFC, 0x7FFE, 0x2002]);
        assert_eq!((bus.word(0x7FFE), cpu.ird_pc, n), (0x1002, 0x2000, 16));
        // jmp $12345678.l: no prefetch past the low word, which is fetched
        let (cpu, bus, n) = exec(0x4EF9, 0x0012, |_, b| b.set_word(0x1004, 0x3456));
        assert_eq!((bus.log[0].1, cpu.ird_pc, n), (0x1004, 0x12_3456, 12));
    }

    #[test]
    fn dbcc_counts_down_and_falls_through_at_minus_one() {
        // dbf d0,* (back to itself): taken while d0 doesn't pass 0
        let (cpu, _, n) = exec(0x51C8, 0xFFFE, |c, _| c.d[0] = 0x1234_0001);
        assert_eq!((cpu.d[0], cpu.ird_pc, n), (0x1234_0000, 0x1000, 10));
        let (cpu, bus, n) = exec(0x51C8, 0xFFFE, |c, _| c.d[0] = 0x1234_0000);
        assert_eq!((cpu.d[0], cpu.ird_pc, n), (0x1234_FFFF, 0x1004, 14));
        assert_eq!(bus.log.iter().map(|l| l.1).collect::<Vec<_>>(), [0x1000, 0x1004, 0x1006]);
        // dbeq with Z set: no count
        let (cpu, _, n) = exec(0x57C8, 0xFFFE, |c, _| {
            c.d[0] = 5;
            c.sr = 0x2704;
        });
        assert_eq!((cpu.d[0], cpu.ird_pc, n), (5, 0x1004, 12));
    }

    #[test]
    fn rte_pops_sr_and_pc_and_changes_stacks() {
        // rte to user mode: SSP moves past the frame, A7 becomes USP
        let (cpu, bus, n) = exec(0x4E73, 0x4E71, |c, b| {
            c.usp = 0x4000;
            b.set_word(0x8000, 0x0015);
            b.set_long(0x8002, 0x2000);
        });
        assert_eq!((cpu.sr, cpu.a[7], cpu.ssp, cpu.ird_pc, n), (0x0015, 0x4000, 0x8006, 0x2000, 20));
        assert_eq!(bus.log.last().unwrap().3, 2, "the refill runs in user program space");
    }

    #[test]
    fn chk_within_bounds_takes_ten_clocks_and_out_of_them_raises_6() {
        // chk d1,d0
        let (cpu, _, n) = exec(0x4181, 0x4E71, |c, _| {
            c.d[0] = 5;
            c.d[1] = 10;
            c.sr = 0x271F;
        });
        assert_eq!((cpu.sr, n), (0x2718, 10));
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.d[0] = 11;
        cpu.d[1] = 10;
        cpu.a[7] = 0x8000;
        cpu.begin_at(0x1000, 0x4181, 0x4E71);
        assert_eq!(exception(&mut cpu, &mut bus), (6, 0x1000));
        assert_eq!(bus.word(0x7FFE), 0x1002, "the next instruction pushed");
    }

    #[test]
    fn trap_and_trapv_raise_their_vectors() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        bus.set_long(0xBC, 0x4000);
        cpu.begin_at(0x1000, 0x4E4F, 0x4E71); // trap #15
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 34, "the trap retires when its processing ends");
        assert_eq!((cpu.retired, cpu.ird_pc, cpu.a[7], bus.word(0x7FFE)), (Some(0x1000), 0x4000, 0x7FFA, 0x1002));
        let (_, _, n) = exec(0x4E76, 0x4E71, |_, _| {}); // trapv, V clear
        assert_eq!(n, 4);
    }

    #[test]
    fn reset_idles_132_clocks_and_is_privileged() {
        assert_eq!(exec(0x4E70, 0x4E71, |_, _| {}).2, 132);
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.sr = 0;
        cpu.begin_at(0x1000, 0x4E70, 0x4E71);
        assert_eq!(exception(&mut cpu, &mut bus), (8, 0x1000));
    }

    #[test]
    fn stop_loads_sr_and_stops_across_a_snapshot() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.begin_at(0x1000, 0x4E72, 0x2300); // stop #$2300
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4);
        assert!(cpu.stopped());
        assert_eq!((cpu.sr, cpu.pc), (0x2300, 0x1004));
        run(&mut cpu, &mut bus, 100);
        assert!(bus.log.is_empty() && cpu.retired.is_none(), "nothing runs while stopped");
        let mut w = Writer::new();
        cpu.save(&mut w);
        let mut copy = M68k::new();
        copy.restore(&mut Reader::new(&w.buf));
        assert!(copy.stopped());
        let mut w2 = Writer::new();
        copy.save(&mut w2);
        assert_eq!(w.buf, w2.buf);
    }
}
