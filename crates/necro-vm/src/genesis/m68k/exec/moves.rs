//! The moves: MOVE, MOVEA, MOVEQ, LEA, PEA, CLR, TST, EXT, SWAP, EXG, the moves to and from SR,
//! CCR and USP, MOVEM, MOVEP, LINK and UNLK. Each is the bus cycles of its operands and its
//! prefetches in the order the 68000 runs them, which SingleStepTests' vectors give cycle by
//! cycle; where the order departs from "operands, then the closing prefetch" a comment says so.

use super::{opcode, privileged, refill, reg_x, reg_y, set_logic, FLAGS_LOGIC};
use crate::genesis::m68k::ea::{self, Mode, Size, DISP, STORE_A, STORE_D};
use crate::genesis::m68k::{At, M68k, Op, Sz};

/// The program of a move-family instruction, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    let mut ops = vec![];
    let ea = Mode::from_ea(op);
    match op >> 12 {
        1..=3 => {
            let size = [Size::B, Size::B, Size::L, Size::W][(op >> 12) as usize];
            let src = ea?;
            let dst = Mode::decode(op >> 6, op >> 9)?;
            let byte_an = size == Size::B && (matches!(src, Mode::A(_)) || matches!(dst, Mode::A(_)));
            if byte_an || !(matches!(dst, Mode::A(_)) || dst.is_data_alterable()) {
                return None;
            }
            move_(&mut ops, size, src, dst);
        }
        7 if op & 0x0100 == 0 => moveq(&mut ops),
        0 if op & 0x0138 == 0x0108 => movep(&mut ops, op),
        0xC if op & 0x0130 == 0x0100 && matches!(op >> 3 & 0x1F, 0b01000 | 0b01001 | 0b10001) => exg(&mut ops),
        4 => line_4(&mut ops, op, ea)?,
        _ => return None,
    }
    Some(ops)
}

fn line_4(ops: &mut Vec<Op>, op: u16, ea: Option<Mode>) -> Option<()> {
    let size = Size::from_bits(op >> 6);
    match op {
        0x4E50..=0x4E57 => link(ops),
        0x4E58..=0x4E5F => unlk(ops),
        0x4E60..=0x4E6F => move_usp(ops, op & 8 != 0),
        _ if op & 0xFFF8 == 0x4840 => swap(ops),
        _ if op & 0xFFB8 == 0x4880 => ext(ops, op & 0x40 != 0),
        _ => {
            let ea = ea?;
            match op & 0xFFC0 {
                0x40C0 if ea.is_data_alterable() => move_from_sr(ops, ea),
                0x44C0 if ea.is_data() => move_to_ccr(ops, ea, false),
                0x46C0 if ea.is_data() => move_to_ccr(ops, ea, true),
                0x4840 if ea.is_control() => pea(ops, ea),
                _ if op & 0xFF00 == 0x4200 && ea.is_data_alterable() => clr(ops, size?, ea),
                _ if op & 0xFF00 == 0x4A00 && ea.is_data_alterable() => tst(ops, size?, ea),
                _ if op & 0xF1C0 == 0x41C0 && ea.is_control() => lea(ops, ea),
                _ if op & 0xFB80 == 0x4880 => movem(ops, op, ea)?,
                _ => return None,
            }
        }
    }
    Some(())
}

/// MOVE.<size> <src>,<dst>: the source operand, then the destination's address and the write,
/// then the closing prefetch. With a register destination the prefetch comes before the register
/// is written.
pub fn move_(ops: &mut Vec<Op>, size: Size, src: Mode, dst: Mode) {
    ea::address(ops, src, size);
    ea::read(ops, src, size, false);
    if !matches!(dst, Mode::A(_)) {
        // MOVEA sets no flags
        ops.push(Op::Do(FLAGS_LOGIC[size as usize]));
    }
    match dst {
        Mode::D(n) => {
            ops.push(Op::Ir);
            ops.push(Op::Np);
            ops.push(Op::Do(STORE_D[n as usize][size as usize]));
        }
        Mode::A(n) => {
            ops.push(Op::Ir);
            ops.push(Op::Np);
            ops.push(Op::Do(STORE_A[n as usize][size as usize])); // MOVEA: sign-extends a word
        }
        Mode::PreDec(_) if size == Size::L => {
            // A long goes out low word first, and An moves down a word before each: after an
            // address error on the first, An is 2 down (the vectors)
            ops.extend([
                Op::Do(|c| {
                    let n = reg_x(c);
                    c.a[n] = c.a[n].wrapping_sub(2);
                    c.t.ea = c.a[n].wrapping_sub(2);
                }),
                Op::Ir,
                Op::Np,
                Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
                Op::Do(|c| {
                    let n = reg_x(c);
                    c.a[n] = c.a[n].wrapping_sub(2);
                }),
                Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
            ]);
        }
        Mode::PreDec(_) => {
            // the vectors: to -(An) the closing prefetch comes before the write, and the write
            // takes no idle clocks
            ea::write_address(ops, dst, size);
            ops.extend([Op::Ir, Op::Np]);
            ea::write(ops, dst, size);
        }
        Mode::PostInc(n) => {
            // An moves past the operand after the write: an address error leaves it (the vectors)
            ops.push(Op::Do(ea::IND[n as usize]));
            ea::write(ops, dst, size);
            ops.push(Op::Do(ea::POST_INC_AFTER[n as usize][size as usize]));
            ops.extend([Op::Ir, Op::Np]);
        }
        Mode::AbsL if src.is_memory() => {
            // the vectors: after a memory source, the write goes out as soon as the address's low
            // word is in IRC, before the prefetch past it
            ea::abs_l_high(ops);
            ops.push(Op::Do(|c| c.t.ea |= c.irc as u32));
            ea::write(ops, dst, size);
            ops.extend([Op::Np, Op::Ir, Op::Np]);
        }
        _ => {
            ea::write_address(ops, dst, size);
            ea::write(ops, dst, size);
            ops.extend([Op::Ir, Op::Np]);
        }
    }
}

/// MOVEQ #<data>,Dn: the data is the opcode's low byte, sign-extended.
fn moveq(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Do(|c| {
            let v = opcode(c) as u8 as i8 as i32 as u32;
            c.d[reg_x(c)] = v;
            set_logic(c, v, Size::L);
        }),
        Op::Ir,
        Op::Np,
    ]);
}

/// LEA <ea>,An: the address only, no operand cycle. An indexed address takes two more idle clocks
/// before the prefetch.
fn lea(ops: &mut Vec<Op>, ea: Mode) {
    ea::address(ops, ea, Size::L);
    if matches!(ea, Mode::Index(_) | Mode::PcIndex) {
        ops.push(Op::Idle(2));
    }
    ops.extend([Op::Do(|c| c.a[reg_x(c)] = c.t.ea), Op::Ir, Op::Np]);
}

/// PEA <ea>: the address pushed as a long. The vectors: with an absolute address the push comes
/// before the closing prefetch, with the others after it; an indexed address takes two more idle
/// clocks, as for LEA.
fn pea(ops: &mut Vec<Op>, ea: Mode) {
    ea::address(ops, ea, Size::L);
    let push = Op::Do(|c| {
        c.t.data = c.t.ea;
        c.a[7] = c.a[7].wrapping_sub(4);
        c.t.ea = c.a[7];
    });
    let writes =
        [Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true }, Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false }];
    match ea {
        Mode::AbsW | Mode::AbsL => {
            ops.push(push);
            ops.extend(writes);
            ops.extend([Op::Ir, Op::Np]);
        }
        _ => {
            if matches!(ea, Mode::Index(_) | Mode::PcIndex) {
                ops.push(Op::Idle(2));
            }
            ops.extend([push, Op::Ir, Op::Np]);
            ops.extend(writes);
        }
    }
}

/// CLR.<size> <ea>: in memory the 68000 reads the operand before it writes the zero; the write
/// comes after the closing prefetch, a long low word first (the vectors). Dn.L takes two idle clocks after it.
fn clr(ops: &mut Vec<Op>, size: Size, ea: Mode) {
    let zero = Op::Do(|c| {
        c.t.data = 0;
        set_logic(c, 0, Size::L);
    });
    if let Mode::D(_) = ea {
        ops.extend([zero, Op::Ir, Op::Np]);
        if size == Size::L {
            ops.push(Op::Idle(2));
        }
        ea::write(ops, ea, size);
        return;
    }
    ea::address(ops, ea, size);
    ea::read(ops, ea, size, false);
    ops.extend([zero, Op::Ir, Op::Np]);
    ea::write_back(ops, ea, size);
}

/// TST.<size> <ea>: the operand, its flags, the prefetch.
fn tst(ops: &mut Vec<Op>, size: Size, ea: Mode) {
    ea::address(ops, ea, size);
    ea::read(ops, ea, size, false);
    ops.extend([Op::Do(FLAGS_LOGIC[size as usize]), Op::Ir, Op::Np]);
}

/// EXT.W Dn (byte to word) or EXT.L Dn (word to long).
fn ext(ops: &mut Vec<Op>, long: bool) {
    let f: fn(&mut M68k) = if long {
        |c| {
            let n = reg_y(c);
            c.d[n] = c.d[n] as u16 as i16 as i32 as u32;
            set_logic(c, c.d[n], Size::L);
        }
    } else {
        |c| {
            let n = reg_y(c);
            let w = c.d[n] as u8 as i8 as i16 as u16;
            c.d[n] = (c.d[n] & 0xFFFF_0000) | w as u32;
            set_logic(c, w as u32, Size::W);
        }
    };
    ops.extend([Op::Do(f), Op::Ir, Op::Np]);
}

/// SWAP Dn: the halves exchanged, flags on the long.
fn swap(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Do(|c| {
            let n = reg_y(c);
            c.d[n] = c.d[n].rotate_left(16);
            set_logic(c, c.d[n], Size::L);
        }),
        Op::Ir,
        Op::Np,
    ]);
}

/// EXG Rx,Ry: the prefetch, then two idle clocks.
fn exg(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Do(|c| {
            let (x, y) = (reg_x(c), reg_y(c));
            match opcode(c) >> 3 & 0x1F {
                0b01000 => c.d.swap(x, y),
                0b01001 => c.a.swap(x, y),
                _ => std::mem::swap(&mut c.d[x], &mut c.a[y]),
            }
        }),
        Op::Ir,
        Op::Np,
        Op::Idle(2),
    ]);
}

/// MOVE SR,<ea>: not privileged on the 68000. In memory the operand is read first, like CLR's;
/// to Dn, two idle clocks after the prefetch.
fn move_from_sr(ops: &mut Vec<Op>, ea: Mode) {
    let sr = Op::Do(|c| c.t.data = c.sr as u32);
    if let Mode::D(_) = ea {
        ops.extend([sr, Op::Ir, Op::Np, Op::Idle(2)]);
        ea::write(ops, ea, Size::W);
        return;
    }
    ea::address(ops, ea, Size::W);
    ea::read(ops, ea, Size::W, false);
    ops.extend([sr, Op::Ir, Op::Np]);
    ea::write(ops, ea, Size::W);
}

/// MOVE <ea>,CCR and (privileged) MOVE <ea>,SR: the word, four idle clocks, then the prefetch
/// queue is refilled from the next instruction's address, under the new SR's function codes.
fn move_to_ccr(ops: &mut Vec<Op>, ea: Mode, sr: bool) {
    if sr {
        privileged(ops);
    }
    ea::address(ops, ea, Size::W);
    ea::read(ops, ea, Size::W, false);
    ops.push(Op::Idle(4));
    ops.push(Op::Do(if sr {
        |c| c.set_sr(c.t.data as u16)
    } else {
        |c| c.set_sr((c.sr & 0xFF00) | (c.t.data as u16 & 0xFF))
    }));
    refill(ops);
}

/// MOVE An,USP and MOVE USP,An, privileged.
fn move_usp(ops: &mut Vec<Op>, to_an: bool) {
    privileged(ops);
    ops.push(Op::Do(if to_an { |c| c.a[reg_y(c)] = c.usp } else { |c| c.usp = c.a[reg_y(c)] }));
    ops.extend([Op::Ir, Op::Np]);
}

/// LINK An,#<d16>: An pushed, An <- SP, SP += d16; the displacement is in IRC and the prefetch
/// past it comes before the push.
fn link(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Do(|c| c.t.src = c.irc as i16 as i32 as u32),
        Op::Np,
        // the vectors: LINK A7 pushes A7 already decremented
        Op::Do(|c| {
            c.a[7] = c.a[7].wrapping_sub(4);
            c.t.data = c.a[reg_y(c)];
            c.t.ea = c.a[7];
        }),
        Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
        Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
        Op::Do(|c| {
            c.a[reg_y(c)] = c.a[7];
            c.a[7] = c.a[7].wrapping_add(c.t.src);
        }),
        Op::Ir,
        Op::Np,
    ]);
}

/// UNLK An: SP <- An, then An popped.
fn unlk(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Do(|c| {
            c.a[7] = c.a[reg_y(c)];
            c.t.ea = c.a[7];
        }),
        Op::Read { at: At::Ea(0), sz: Sz::Word, hi: true },
        Op::Read { at: At::Ea(2), sz: Sz::Word, hi: false },
        Op::Do(|c| {
            c.a[7] = c.a[7].wrapping_add(4);
            c.a[reg_y(c)] = c.t.data;
        }),
        Op::Ir,
        Op::Np,
    ]);
}

/// MOVEP.<W|L> Dx,d16(Ay) and back: the register's bytes, high first, at every other address,
/// as byte cycles.
fn movep(ops: &mut Vec<Op>, op: u16) {
    let long = op & 0x40 != 0;
    let to_mem = op & 0x80 != 0;
    let n = if long { 4 } else { 2 };
    ops.extend([Op::Do(DISP[(op & 7) as usize]), Op::Np]);
    if to_mem {
        ops.push(Op::Do(if long { |c| c.t.src = c.d[reg_x(c)] } else { |c| c.t.src = c.d[reg_x(c)] << 16 }));
        let bytes: [fn(&mut M68k); 4] = [
            |c| c.t.data = c.t.src >> 24,
            |c| c.t.data = c.t.src >> 16,
            |c| c.t.data = c.t.src >> 8,
            |c| c.t.data = c.t.src,
        ];
        for (i, f) in bytes.into_iter().take(n).enumerate() {
            ops.push(Op::Do(f));
            ops.push(Op::Write { at: At::Ea(2 * i as u8), sz: Sz::Byte, hi: false });
        }
    } else {
        ops.push(Op::Do(|c| c.t.src = 0));
        for i in 0..n {
            ops.push(Op::Read { at: At::Ea(2 * i as u8), sz: Sz::Byte, hi: false });
            ops.push(Op::Do(|c| c.t.src = c.t.src << 8 | (c.t.data & 0xFF)));
        }
        ops.push(Op::Do(if long {
            |c| c.d[reg_x(c)] = c.t.src
        } else {
            |c| {
                let x = reg_x(c);
                c.d[x] = (c.d[x] & 0xFFFF_0000) | (c.t.src & 0xFFFF);
            }
        }));
    }
    ops.extend([Op::Ir, Op::Np]);
}

/// Register `r` of MOVEM's numbering: D0-D7, then A0-A7.
fn reg(c: &mut M68k, r: u32) -> &mut u32 {
    if r < 8 {
        &mut c.d[r as usize]
    } else {
        &mut c.a[r as usize - 8]
    }
}

/// `t.data` <- the register numbered in `t.src`.
fn load_reg(c: &mut M68k) {
    let r = c.t.src;
    c.t.data = *reg(c, r);
}

/// Takes the lowest bit out of the mask in `t.count`: its register goes in `t.src`. Through
/// -(An) the mask is reversed (bit 0 is A7).
fn next_reg<const PREDEC: bool>(c: &mut M68k) {
    let bit = c.t.count.trailing_zeros();
    c.t.count &= c.t.count - 1;
    c.t.src = if PREDEC { 15 - bit } else { bit };
}

/// MOVEM.<W|L> <list>,<ea> and MOVEM.<W|L> <ea>,<list>: the mask in IRC and its prefetch, the
/// address, then one operand per register in the mask (a loop over `t.count`), then the closing
/// prefetch. Memory to registers reads one word more than the registers need, and loads each
/// word sign-extended to the whole register. -(An) and (An)+ move An once, at the end.
fn movem(ops: &mut Vec<Op>, op: u16, ea: Mode) -> Option<()> {
    let to_regs = op & 0x0400 != 0;
    let long = op & 0x40 != 0;
    let ok = if to_regs {
        ea.is_control() || matches!(ea, Mode::PostInc(_))
    } else {
        (ea.is_control() && ea.is_data_alterable()) || matches!(ea, Mode::PreDec(_))
    };
    if !ok {
        return None;
    }
    let size = if long { Size::L } else { Size::W };
    ops.extend([Op::Do(|c| c.t.count = c.irc as u32), Op::Np]);
    match ea {
        // the loop moves the address; An is written at the end
        Mode::PreDec(_) => ops.push(Op::Do(|c| c.t.ea = c.a[reg_y(c)])),
        // the vectors: after an address error on the first read, An is a word past where it was
        Mode::PostInc(_) => ops.push(Op::Do(|c| {
            let n = reg_y(c);
            c.t.ea = c.a[n];
            c.a[n] = c.t.ea.wrapping_add(2);
        })),
        _ => ea::address(ops, ea, size),
    }
    let predec = matches!(ea, Mode::PreDec(_));
    let top = u8::try_from(ops.len()).expect("a program under 256 ops");
    ops.push(Op::Jump(|c| c.t.count == 0, 0)); // the target is patched below
    ops.push(Op::Do(if predec { next_reg::<true> } else { next_reg::<false> }));
    match (to_regs, long) {
        (false, false) if predec => ops.extend([
            Op::Do(|c| {
                c.t.ea = c.t.ea.wrapping_sub(2);
                let r = c.t.src;
                c.t.data = *reg(c, r);
            }),
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: false },
        ]),
        (false, true) if predec => ops.extend([
            Op::Do(|c| {
                c.t.ea = c.t.ea.wrapping_sub(4);
                let r = c.t.src;
                c.t.data = *reg(c, r);
            }),
            Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
        ]),
        (false, false) => ops.extend([
            Op::Do(load_reg),
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: false },
            Op::Do(|c| c.t.ea = c.t.ea.wrapping_add(2)),
        ]),
        (false, true) => ops.extend([
            Op::Do(load_reg),
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: true },
            Op::Write { at: At::Ea(2), sz: Sz::Word, hi: false },
            Op::Do(|c| c.t.ea = c.t.ea.wrapping_add(4)),
        ]),
        (true, false) => ops.extend([
            Op::Read { at: At::Ea(0), sz: Sz::Word, hi: false },
            Op::Do(|c| {
                let (r, v) = (c.t.src, c.t.data as u16 as i16 as i32 as u32);
                *reg(c, r) = v;
                c.t.ea = c.t.ea.wrapping_add(2);
            }),
        ]),
        (true, true) => ops.extend([
            Op::Read { at: At::Ea(0), sz: Sz::Word, hi: true },
            Op::Read { at: At::Ea(2), sz: Sz::Word, hi: false },
            Op::Do(|c| {
                let (r, v) = (c.t.src, c.t.data);
                *reg(c, r) = v;
                c.t.ea = c.t.ea.wrapping_add(4);
            }),
        ]),
    }
    ops.push(Op::Jump(|_| true, top));
    let end = u8::try_from(ops.len()).expect("a program under 256 ops");
    ops[top as usize] = Op::Jump(|c| c.t.count == 0, end);
    if to_regs {
        // the extra word past the last register
        ops.push(Op::Read { at: At::Ea(0), sz: Sz::Word, hi: false });
    }
    if matches!(ea, Mode::PreDec(_) | Mode::PostInc(_)) {
        ops.push(Op::Do(|c| c.a[reg_y(c)] = c.t.ea));
    }
    ops.extend([Op::Ir, Op::Np]);
    Some(())
}

#[cfg(test)]
mod tests {
    use crate::genesis::m68k::testbus::TestBus;
    use crate::genesis::m68k::tests::clocks_to_retire;
    use crate::genesis::m68k::M68k;

    fn run(ird: u16, irc: u16, setup: impl Fn(&mut M68k, &mut TestBus)) -> (M68k, TestBus, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        setup(&mut cpu, &mut bus);
        cpu.begin_at(0x1000, ird, irc);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (cpu, bus, n)
    }

    #[test]
    fn move_sets_n_and_z_and_clears_v_and_c() {
        let (cpu, bus, n) = run(0x3080, 0x4E71, |c, _| {
            c.d[0] = 0x8000;
            c.a[0] = 0x2000;
            c.sr = 0x2713;
        }); // move.w d0,(a0)
        assert_eq!((bus.word(0x2000), cpu.sr, n), (0x8000, 0x2718, 8));
    }

    #[test]
    fn movea_sign_extends_a_word_and_leaves_the_flags() {
        let (cpu, _, _) = run(0x3040, 0x4E71, |c, _| {
            c.d[0] = 0xFFFF_8001;
            c.sr = 0x2700;
        }); // movea.w d0,a0
        assert_eq!((cpu.a[0], cpu.sr), (0xFFFF_8001, 0x2700));
    }

    #[test]
    fn moveq_sign_extends_its_byte() {
        let (cpu, _, n) = run(0x72FE, 0x4E71, |_, _| {}); // moveq #-2,d1
        assert_eq!((cpu.d[1], cpu.sr & 0xF, n), (0xFFFF_FFFE, 0x8, 4));
    }

    #[test]
    fn movem_stores_through_predecrement_in_reverse_and_moves_an_once() {
        // movem.l d0/a6,-(a7): A6 at the top, then D0
        let (cpu, bus, n) = run(0x48E7, 0x8002, |c, _| {
            c.d[0] = 0x1111_2222;
            c.a[6] = 0x3333_4444;
        });
        assert_eq!(cpu.a[7], 0x8000 - 8);
        assert_eq!(
            (bus.word(0x7FF8), bus.word(0x7FFA), bus.word(0x7FFC), bus.word(0x7FFE)),
            (0x1111, 0x2222, 0x3333, 0x4444)
        );
        assert_eq!(n, 8 + 8 * 2);
    }

    #[test]
    fn movem_loads_words_sign_extended_and_reads_one_more() {
        // movem.w (a0)+,d1/a1
        let (cpu, bus, n) = run(0x4C98, 0x0202, |c, b| {
            c.a[0] = 0x2000;
            b.set_word(0x2000, 0x8001);
            b.set_word(0x2002, 0x0002);
        });
        assert_eq!((cpu.d[1], cpu.a[1], cpu.a[0]), (0xFFFF_8001, 2, 0x2004));
        assert_eq!(
            bus.log.iter().filter(|l| l.1 >= 0x2000 && l.1 < 0x3000).count(),
            3,
            "two registers and one more word"
        );
        assert_eq!(n, 12 + 4 * 2);
    }

    #[test]
    fn a_snapshot_in_the_middle_of_a_movem_loop_finishes_the_same() {
        use crate::{Component, Reader, Writer};
        // movem.l d0-d7/a0-a6,-(a7), then movem.w (a7)+,d0-d7/a0-a6 from a fresh state
        for (ird, irc) in [(0x48E7, 0xFFFE), (0x4C9F, 0x7FFF)] {
            let setup = |c: &mut M68k| {
                for i in 0..8 {
                    c.d[i] = 0x1000_0001 * i as u32;
                    c.a[i] = 0x2000_0002 * i as u32;
                }
                c.a[7] = 0x8000;
            };
            let mut bus = TestBus::default();
            let mut cpu = M68k::new();
            setup(&mut cpu);
            cpu.begin_at(0x1000, ird, irc);
            crate::genesis::m68k::tests::run(&mut cpu, &mut bus, 30);
            let mut w = Writer::new();
            cpu.save(&mut w);
            let mut copy = M68k::new();
            copy.restore(&mut Reader::new(&w.buf));
            let mut bus2 = TestBus { mem: bus.mem.clone(), ..Default::default() };
            let logged = bus.log.len();
            assert_eq!(clocks_to_retire(&mut cpu, &mut bus), clocks_to_retire(&mut copy, &mut bus2));
            assert_eq!(bus.log[logged..], bus2.log[..]);
            assert_eq!((cpu.d, cpu.a, cpu.sr, cpu.pc), (copy.d, copy.a, copy.sr, copy.pc));
            assert_eq!(bus.mem, bus2.mem);
        }
    }

    #[test]
    fn movep_spreads_a_long_over_every_other_byte() {
        // movep.l d0,1(a0)
        let (_, bus, n) = run(0x01C8, 0x0001, |c, _| {
            c.d[0] = 0x1234_5678;
            c.a[0] = 0x2000;
        });
        let bytes: Vec<u16> = [0x2001, 0x2003, 0x2005, 0x2007].iter().map(|&a| bus.word(a - 1) & 0xFF).collect();
        assert_eq!((bytes, n), (vec![0x12, 0x34, 0x56, 0x78], 24));
    }

    #[test]
    fn link_and_unlk_build_and_drop_a_frame() {
        let (cpu, bus, n) = run(0x4E56, 0xFFF0, |c, _| c.a[6] = 0xCAFE_F00D); // link a6,#-16
        assert_eq!((cpu.a[6], cpu.a[7], bus.word(0x7FFC), n), (0x7FFC, 0x7FEC, 0xCAFE, 16));
        let (cpu, _, n) = run(0x4E5E, 0x4E71, |c, b| {
            c.a[6] = 0x7FFC;
            b.set_long(0x7FFC, 0xCAFE_F00D);
        }); // unlk a6
        assert_eq!((cpu.a[6], cpu.a[7], n), (0xCAFE_F00D, 0x8000, 12));
    }

    #[test]
    fn move_to_sr_in_user_mode_is_a_privilege_violation() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.sr = 0x0000;
        cpu.begin_at(0x1000, 0x46C0, 0x4E71); // move d0,sr
        assert_eq!(crate::genesis::m68k::tests::exception(&mut cpu, &mut bus), (8, 0x1000));
        assert_eq!(cpu.sr, 0x2000, "supervisor mode, SR untouched by the move");
    }
}
