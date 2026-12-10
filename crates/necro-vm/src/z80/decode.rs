//! The opcode programs: each opcode's machine cycles after its M1, from the Z80 user manual's
//! timing tables, in the seven tables (unprefixed, CB, ED, DD, FD, DDCB, FDCB), and the interrupt
//! responses.
//!
//! A DD or FD before an opcode that does not use HL, H or L runs that opcode as it is, 4 T-states
//! and one R later (the prefix acts as a NOP). A prefix after a prefix is one more M1 and the last
//! one counts. ED's undefined opcodes do nothing in 8 T-states.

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
        Table::Cb => cb(op),
        Table::Ed => ed(op),
        Table::Dd => index(op, Table::DdCb),
        Table::Fd => index(op, Table::FdCb),
        Table::DdCb | Table::FdCb => index_cb(op),
    }
}

/// A maskable interrupt's processing in mode 0, 1 or 2 (after the acknowledge's 6 T-states, one
/// more before the push, as RST has).
pub fn interrupt(mode: u8) -> Vec<Op> {
    let mut ops = vec![Op::IntAck, Op::Internal(1), Op::Do(int_push), PUSH_HI, PUSH_LO];
    match mode {
        // mode 0: the byte on the bus is the instruction, a restart (RST p: its bits 5-3)
        0 => ops.push(Op::Do(rst_go)),
        1 => ops.push(Op::Do(im1_go)),
        _ => ops.extend([Op::Do(im2_addr), READ, Op::Read { at: At::Addr(1), hi: true }, Op::Do(im2_go)]),
    }
    ops
}

/// An NMI: an M1 at PC whose byte is ignored, 5 T-states, and a call to $0066.
pub fn nmi() -> Vec<Op> {
    vec![Op::HaltFetch, Op::Internal(1), Op::Do(int_push), PUSH_HI, PUSH_LO, Op::Do(nmi_go)]
}

/// CB: 8 T on a register; BIT n,(HL) 12 T, the others on (HL) 15 T.
fn cb(op: u8) -> Vec<Op> {
    match (op >> 6, op & 7) {
        (_, z) if z != 6 => vec![Op::Do(cb_reg)],
        (1, _) => vec![Op::Do(hl_addr), READ, Op::Internal(1), Op::Do(cb_bit_data)],
        _ => vec![Op::Do(hl_addr), READ, Op::Internal(1), Op::Do(cb_data), WRITE],
    }
}

/// DDCB and FDCB after the opcode byte (its read and 2 internal T-states are in DD CB's program):
/// BIT 20 T in all, the others 23 T.
fn index_cb(op: u8) -> Vec<Op> {
    if op >> 6 == 1 {
        vec![READ, Op::Internal(1), Op::Do(cb_bit_data)]
    } else {
        vec![READ, Op::Internal(1), Op::Do(index_cb_data), WRITE]
    }
}

/// DD and FD: the forms with (HL) take (IX+d), its displacement read and 5 internal T-states
/// (LD (IX+d),n overlaps 3 of them with the operand's read); everything else is the unprefixed
/// program, IX or IY standing for HL in the steps it shares.
fn index(op: u8, cb_table: Table) -> Vec<Op> {
    let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
    let mut ops = vec![IMM8, Op::Do(index_disp)];
    match (x, y, z) {
        (0, 6, 4 | 5) => {
            let mem: fn(&mut Z80) = if z == 4 { inc_data } else { dec_data };
            ops.extend([Op::Internal(5), READ, Op::Internal(1), Op::Do(mem), WRITE]);
        }
        (0, 6, 6) => ops.extend([IMM8, Op::Internal(2), WRITE]),
        (1, 6, 6) => return main(op),
        (1, 6, _) => ops.extend([Op::Internal(5), Op::Do(data_from_real), WRITE]),
        (1, _, 6) => ops.extend([Op::Internal(5), READ, Op::Do(load_real_from_data)]),
        (2, _, 6) => ops.extend([Op::Internal(5), READ, Op::Do(alu_data)]),
        (3, 1, 3) => ops.extend([IMM8, Op::Do(opcode_from_data), Op::Internal(2), Op::Decode(cb_table)]),
        _ => return main(op),
    }
    ops
}

/// ED.
fn ed(op: u8) -> Vec<Op> {
    let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
    match (x, z) {
        (1, 0) => vec![Op::Do(bc_port), Op::In, Op::Do(in_r_c)],
        (1, 1) => vec![Op::Do(out_r_c), Op::Out],
        (1, 2) => vec![Op::Internal(7), Op::Do(adc_sbc_hl)],
        (1, 3) if y & 1 == 0 => {
            IMM16.into_iter().chain([Op::Do(st_rr_abs), WRITE, Op::Write { at: At::Addr(1), hi: true }]).collect()
        }
        (1, 3) => IMM16
            .into_iter()
            .chain([Op::Do(abs_addr), READ, Op::Read { at: At::Addr(1), hi: true }, Op::Do(ld_rr_abs)])
            .collect(),
        (1, 4) => vec![Op::Do(neg)],
        (1, 5) => vec![POP_LO, POP_HI, Op::Do(retn)],
        (1, 6) => vec![Op::Do(im)],
        (1, 7) => match y {
            0 => vec![Op::Internal(1), Op::Do(ld_i_a)],
            1 => vec![Op::Internal(1), Op::Do(ld_r_a)],
            2 | 3 => vec![Op::Internal(1), Op::Do(ld_a_ir)],
            4 | 5 => vec![Op::Do(rxd_addr), READ, Op::Internal(4), Op::Do(rxd), WRITE],
            _ => vec![],
        },
        (2, 0..=3) if y >= 4 => block(op),
        _ => vec![],
    }
}

/// LDI CPI INI OUTI and their decrementing and repeating forms: 16 T, and a repeat 5 T more with
/// PC back on the instruction (which then retires, so an interrupt can come between repeats).
fn block(op: u8) -> Vec<Op> {
    let (ops, done, repeat): (Vec<Op>, fn(&Z80) -> bool, fn(&mut Z80)) = match op & 3 {
        0 => (
            vec![Op::Do(hl_addr), READ, Op::Do(ld_block_dest), WRITE, Op::Internal(2), Op::Do(ld_block)],
            ld_block_done,
            block_repeat_memptr,
        ),
        1 => (vec![Op::Do(hl_addr), READ, Op::Internal(5), Op::Do(cp_block)], cp_block_done, block_repeat_memptr),
        2 => (
            vec![Op::Internal(1), Op::Do(in_block_port), Op::In, Op::Do(in_block_dest), WRITE, Op::Do(in_block)],
            io_block_done,
            block_repeat,
        ),
        _ => (
            vec![Op::Internal(1), Op::Do(out_block_src), READ, Op::Do(out_block_port), Op::Out, Op::Do(out_block)],
            io_block_done,
            block_repeat,
        ),
    };
    if op & 0x10 != 0 {
        guarded(ops, done, &[Op::Internal(5), Op::Do(repeat)])
    } else {
        ops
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
                ops.extend(IMM16.into_iter().chain([Op::Do(st_rr_abs), WRITE, Op::Write { at: At::Addr(1), hi: true }]))
            }
            5 => ops.extend(IMM16.into_iter().chain([
                Op::Do(abs_addr),
                READ,
                Op::Read { at: At::Addr(1), hi: true },
                Op::Do(ld_rr_abs),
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
