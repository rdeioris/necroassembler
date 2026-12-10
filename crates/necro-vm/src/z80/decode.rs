//! The opcode programs: each opcode's machine cycles after its M1, from the Z80 user manual's
//! timing tables. The prefixed tables are still empty.

use super::exec::*;
use super::{At, Op, Table, Z80};

/// The two reads of a 16-bit immediate into `t.data`, low byte first.
const IMM16: [Op; 2] = [Op::Read { at: At::Pc, hi: false }, Op::Read { at: At::Pc, hi: true }];
const IMM8: Op = Op::Read { at: At::Pc, hi: false };
/// A read of the memory byte at `t.addr` into `t.data`, and a write of it back.
const READ: Op = Op::Read { at: At::Addr(0), hi: false };
const WRITE: Op = Op::Write { at: At::Addr(0), hi: false };
const PUSH_HI: Op = Op::Write { at: At::Push, hi: true };
const PUSH_LO: Op = Op::Write { at: At::Push, hi: false };
const POP_LO: Op = Op::Read { at: At::Pop, hi: false };
const POP_HI: Op = Op::Read { at: At::Pop, hi: true };

/// An opcode's program after its M1.
pub fn decode(table: Table, op: u8) -> Vec<Op> {
    match table {
        Table::Main => main(op),
        _ => vec![Op::Unimplemented],
    }
}

/// A conditional program: after `head`, the ops of `taken` run only when the condition (given as
/// "not taken", which skips to the end) holds.
fn guarded(mut ops: Vec<Op>, skip: fn(&Z80) -> bool, taken: &[Op]) -> Vec<Op> {
    let end = (ops.len() + 1 + taken.len()) as u8;
    ops.push(Op::Jump(skip, end));
    ops.extend_from_slice(taken);
    ops
}

fn main(op: u8) -> Vec<Op> {
    let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
    let mut ops = vec![];
    match (x, z) {
        (0, 0) => match y {
            0 => {}
            1 => ops.push(Op::Do(ex_af)),
            // DJNZ: B counts in the extra cycle; taken adds 5 T and sets MEMPTR to the target
            2 => {
                ops.extend([Op::Internal(1), Op::Do(djnz_count), IMM8]);
                ops = guarded(ops, djnz_done, &[Op::Internal(5), Op::Do(jr_go)]);
            }
            3 => ops.extend([IMM8, Op::Internal(5), Op::Do(jr_go)]),
            _ => ops = guarded(vec![IMM8], jr_not_taken, &[Op::Internal(5), Op::Do(jr_go)]),
        },
        (0, 1) if y & 1 == 0 => ops.extend(IMM16.into_iter().chain([Op::Do(load_rr_from_data)])),
        (0, 1) => ops.extend([Op::Internal(7), Op::Do(add_hl_rr)]),
        (0, 2) => match y {
            0 | 2 => ops.extend([Op::Do(st_a_indirect), WRITE]),
            1 | 3 => ops.extend([Op::Do(ld_a_indirect), READ, Op::Do(set_a_from_data)]),
            4 => {
                ops.extend(IMM16.into_iter().chain([Op::Do(st_hl_abs), WRITE, Op::Write { at: At::Addr(1), hi: true }]))
            }
            5 => ops.extend(IMM16.into_iter().chain([
                Op::Do(abs_addr),
                READ,
                Op::Read { at: At::Addr(1), hi: true },
                Op::Do(ld_hl_abs),
            ])),
            // LD (nn),A: MEMPTR = A << 8 | (nn + 1) & $FF
            6 => ops.extend(IMM16.into_iter().chain([
                Op::Do(|c| {
                    let nn = c.t.data;
                    c.t.addr = nn;
                    c.t.data = c.a() as u16;
                    c.memptr = (c.a() as u16) << 8 | (nn.wrapping_add(1) & 0xFF);
                }),
                WRITE,
            ])),
            // LD A,(nn): MEMPTR = nn + 1
            _ => ops.extend(IMM16.into_iter().chain([Op::Do(abs_addr), READ, Op::Do(set_a_from_data)])),
        },
        (0, 3) => ops.extend([Op::Internal(2), Op::Do(if y & 1 == 0 { inc_rr } else { dec_rr })]),
        (0, 4 | 5) => {
            let (reg, mem): (fn(&mut Z80), fn(&mut Z80)) =
                if z == 4 { (inc_reg, inc_data) } else { (dec_reg, dec_data) };
            if y == 6 {
                ops.extend([Op::Do(hl_addr), READ, Op::Internal(1), Op::Do(mem), WRITE]);
            } else {
                ops.push(Op::Do(reg));
            }
        }
        (0, 6) => {
            if y == 6 {
                ops.extend([IMM8, Op::Do(hl_addr), WRITE]);
            } else {
                ops.extend([IMM8, Op::Do(load_reg_from_data)]);
            }
        }
        (0, _) => ops.push(Op::Do(match y {
            0..=3 => rot_a,
            4 => daa_a,
            5 => cpl,
            6 => scf,
            _ => ccf,
        })),
        // HALT
        (1, 6) if y == 6 => ops.push(Op::Do(|c| c.halted = true)),
        (1, _) => match (y, z) {
            (6, _) => ops.extend([
                Op::Do(|c| {
                    hl_addr(c);
                    data_from_reg(c)
                }),
                WRITE,
            ]),
            (_, 6) => ops.extend([Op::Do(hl_addr), READ, Op::Do(load_reg_from_data)]),
            _ => ops.push(Op::Do(load_reg_from_reg)),
        },
        (2, 6) => ops.extend([Op::Do(hl_addr), READ, Op::Do(alu_data)]),
        (2, _) => ops.push(Op::Do(alu_reg)),
        (3, 0) => {
            ops = guarded(vec![Op::Internal(1)], not_taken, &[POP_LO, POP_HI, Op::Do(ret_go)]);
        }
        (3, 1) => match y {
            0 | 2 | 4 | 6 => ops.extend([POP_LO, POP_HI, Op::Do(pop_rr)]),
            1 => ops.extend([POP_LO, POP_HI, Op::Do(ret_go)]),
            3 => ops.push(Op::Do(exx)),
            5 => ops.push(Op::Do(jp_hl)),
            _ => ops.extend([Op::Internal(2), Op::Do(load_sp_hl)]),
        },
        // JP cc,nn takes 10 T either way; JP nn is the same program
        (3, 2) => ops.extend(IMM16.into_iter().chain([Op::Do(jp)])),
        (3, 3) => match y {
            0 => ops.extend(IMM16.into_iter().chain([Op::Do(jp)])),
            1 => ops.extend([Op::Fetch, Op::Decode(Table::Cb)]),
            // OUT (n),A: port A << 8 | n, MEMPTR = A << 8 | (n + 1) & $FF
            2 => ops.extend([
                IMM8,
                Op::Do(|c| {
                    let (a, n) = (c.a() as u16, c.t.data & 0xFF);
                    c.t.addr = a << 8 | n;
                    c.memptr = a << 8 | ((n + 1) & 0xFF);
                    c.t.data = a;
                }),
                Op::Out,
            ]),
            // IN A,(n): port A << 8 | n, MEMPTR = port + 1
            3 => ops.extend([
                IMM8,
                Op::Do(|c| {
                    c.t.addr = (c.a() as u16) << 8 | (c.t.data & 0xFF);
                    c.memptr = c.t.addr.wrapping_add(1);
                }),
                Op::In,
                Op::Do(set_a_from_data),
            ]),
            // EX (SP),HL: 19 T; MEMPTR = the new HL
            4 => ops.extend([
                Op::Do(sp_addr),
                READ,
                Op::Read { at: At::Addr(1), hi: true },
                Op::Internal(1),
                Op::Do(ex_sp_hl),
                Op::Write { at: At::Addr(1), hi: true },
                WRITE,
                Op::Internal(2),
            ]),
            5 => ops.push(Op::Do(ex_de_hl)),
            6 => ops.push(Op::Do(di)),
            _ => ops.push(Op::Do(ei)),
        },
        (3, 4) => {
            ops = guarded(
                IMM16.into_iter().chain([Op::Do(call_prepare)]).collect(),
                not_taken,
                &[Op::Internal(1), Op::Do(call_push), PUSH_HI, PUSH_LO, Op::Do(call_go)],
            );
        }
        (3, 5) => match y {
            0 | 2 | 4 | 6 => ops.extend([Op::Internal(1), Op::Do(push_rr), PUSH_HI, PUSH_LO]),
            1 => ops.extend(IMM16.into_iter().chain([
                Op::Do(call_prepare),
                Op::Internal(1),
                Op::Do(call_push),
                PUSH_HI,
                PUSH_LO,
                Op::Do(call_go),
            ])),
            3 => ops.extend([Op::Fetch, Op::Decode(Table::Dd)]),
            5 => ops.extend([Op::Fetch, Op::Decode(Table::Ed)]),
            _ => ops.extend([Op::Fetch, Op::Decode(Table::Fd)]),
        },
        (3, 6) => ops.extend([IMM8, Op::Do(alu_data)]),
        _ => ops.extend([Op::Internal(1), Op::Do(rst_push), PUSH_HI, PUSH_LO, Op::Do(rst_go)]),
    }
    ops
}
