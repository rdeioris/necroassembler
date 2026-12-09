//! The logic and bit instructions: AND, ANDI, OR, ORI, EOR, EORI, NOT, ANDI/ORI/EORI to CCR and to
//! SR, BTST, BCHG, BCLR, BSET, Scc and TAS.
//!
//! AND, OR, EOR and NOT set N and Z from the result and clear V and C, leaving X; their bus cycles
//! are the arithmetic's (`arith`'s helpers build them). The bit instructions set only Z, to the
//! complement of the bit tested before it changes; the bit number comes from a data register or
//! from an immediate byte, modulo 32 on a data register and modulo 8 on a byte in memory. Scc
//! writes $FF when its condition holds and $00 when it does not. To SR, the immediate instructions
//! are privileged, and they refill the prefetch queue as MOVE to SR does.
//!
//! TAS tests a byte and sets its bit 7 in one indivisible read-modify-write cycle: the 68000 holds
//! the bus from the read to the write, so no other master gets it between the two (see `RmwRead`).

use super::arith::{from_register, immediate, prefetch_then_idle, to_register, unary};
use super::{condition, opcode, privileged, refill, reg_x, set_logic, PerSize, Z};
use crate::genesis::m68k::ea::{self, Mode, Size, LOAD_D, STORE_D};
use crate::genesis::m68k::{At, M68k, Op};

const SIZES: [Size; 3] = [Size::B, Size::W, Size::L];

const AND: u8 = 0;
const OR: u8 = 1;
const EOR: u8 = 2;
const NOT: u8 = 3;

/// `t.data <- t.data op t.src` (NOT: `!t.data`) at the size, with the logic flags.
fn logic<const OP: u8, const S: u8>(c: &mut M68k) {
    let size = SIZES[S as usize];
    let (d, s) = (c.t.data, c.t.src);
    let r = match OP {
        AND => d & s,
        OR => d | s,
        EOR => d ^ s,
        _ => !d,
    } & size.mask();
    c.t.data = r;
    set_logic(c, r, size);
}

const LOGIC: [PerSize; 4] = [per_size!(logic, AND), per_size!(logic, OR), per_size!(logic, EOR), per_size!(logic, NOT)];

/// The bit instructions, numbered as in bits 7-6 of their opcodes.
const BTST: u8 = 0;
const BCHG: u8 = 1;
const BCLR: u8 = 2;
const BSET: u8 = 3;

/// Bit `t.src` of `t.data` (modulo 32 on a register, 8 on a byte): Z <- its complement, then the
/// bit is changed, cleared or set.
fn bit<const OP: u8, const BYTE: bool>(c: &mut M68k) {
    let m = 1u32 << (c.t.src & if BYTE { 7 } else { 31 });
    c.sr = if c.t.data & m == 0 { c.sr | Z } else { c.sr & !Z };
    match OP {
        BCHG => c.t.data ^= m,
        BCLR => c.t.data &= !m,
        BSET => c.t.data |= m,
        _ => {}
    }
}

/// By instruction, then on a register (0) or a byte (1).
const BIT: [[fn(&mut M68k); 2]; 4] = [
    [bit::<BTST, false>, bit::<BTST, true>],
    [bit::<BCHG, false>, bit::<BCHG, true>],
    [bit::<BCLR, false>, bit::<BCLR, true>],
    [bit::<BSET, false>, bit::<BSET, true>],
];

/// The condition in bits 11-8 of the opcode holds.
fn holds(c: &M68k) -> bool {
    condition(c, opcode(c) >> 8)
}

/// The op index of a `Jump` target, `n` ops past the current end of `ops`.
fn ahead(ops: &[Op], n: usize) -> u8 {
    u8::try_from(ops.len() + n).expect("a program under 256 ops")
}

/// The program of a logic or bit instruction, or None when `op` is not one.
pub fn decode(op: u16) -> Option<Vec<Op>> {
    let mut ops = vec![];
    let ea = Mode::from_ea(op);
    let size = Size::from_bits(op >> 6);
    match op >> 12 {
        0 => match op {
            0x003C | 0x023C | 0x0A3C => to_sr(&mut ops, kind_i(op)?, false),
            0x007C | 0x027C | 0x0A7C => to_sr(&mut ops, kind_i(op)?, true),
            // MOVEP has An in the ea field (moves.rs)
            _ if op & 0x0100 != 0 || op & 0x0F00 == 0x0800 => {
                let (kind, ea, dynamic) = ((op >> 6 & 3) as u8, ea?, op & 0x0100 != 0);
                // BTST reads any data operand (a static one not an immediate); the others write it
                let ok = match kind {
                    BTST => ea.is_data() && (dynamic || ea != Mode::Imm),
                    _ => ea.is_data_alterable(),
                };
                if !ok {
                    return None;
                }
                bits(&mut ops, kind, ea, dynamic);
            }
            _ => {
                let (kind, size, ea) = (kind_i(op)?, size?, ea?);
                if !ea.is_data_alterable() {
                    return None;
                }
                immediate(&mut ops, LOGIC[kind as usize], false, size, ea);
            }
        },
        4 => {
            let ea = ea?;
            if !ea.is_data_alterable() {
                return None;
            }
            match op & 0xFF00 {
                0x4600 => unary(&mut ops, LOGIC[NOT as usize], size?, ea),
                0x4A00 if op & 0xC0 == 0xC0 => tas(&mut ops, ea),
                _ => return None,
            }
        }
        // Scc (An in the ea field is DBcc)
        5 if op & 0xC0 == 0xC0 => {
            let ea = ea?;
            if !ea.is_data_alterable() {
                return None;
            }
            scc(&mut ops, ea);
        }
        0x8 | 0xC | 0xB => {
            let kind = match op >> 12 {
                0x8 => OR,
                0xC => AND,
                _ => EOR,
            };
            let (opmode, ea, x) = (op >> 6 & 7, ea?, (op >> 9 & 7) as u8);
            match opmode {
                // <ea>,Dn (line B's is CMP, arith.rs)
                0..=2 if kind != EOR && ea.is_data() => {
                    to_register(&mut ops, LOGIC[kind as usize], false, SIZES[opmode as usize], ea, x)
                }
                // EOR Dn,Dy: Dn is the source
                4..=6 if kind == EOR && matches!(ea, Mode::D(_)) => {
                    let Mode::D(y) = ea else { unreachable!() };
                    to_register(&mut ops, LOGIC[EOR as usize], false, SIZES[opmode as usize - 4], Mode::D(x), y)
                }
                // Dn,<ea> in memory (with Dy or -(Ay) these are ABCD, SBCD and EXG, with An CMPM)
                4..=6 if ea.is_memory() && ea.is_data_alterable() => {
                    from_register(&mut ops, LOGIC[kind as usize], SIZES[opmode as usize - 4], ea)
                }
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(ops)
}

/// The operation of ORI, ANDI, EORI (bits 11-8 of the opcode).
fn kind_i(op: u16) -> Option<u8> {
    match op & 0x0F00 {
        0x0000 => Some(OR),
        0x0200 => Some(AND),
        0x0A00 => Some(EOR),
        _ => None,
    }
}

/// SR (or its low byte, CCR) op `t.src`.
fn status<const OP: u8, const SR: bool>(c: &mut M68k) {
    let (v, s) = (c.sr, c.t.src as u16);
    let r = match OP {
        AND => v & s,
        OR => v | s,
        _ => v ^ s,
    };
    c.set_sr(if SR { r } else { (v & 0xFF00) | (r & 0xFF) });
}

const STATUS: [[fn(&mut M68k); 2]; 3] = [
    [status::<AND, false>, status::<AND, true>],
    [status::<OR, false>, status::<OR, true>],
    [status::<EOR, false>, status::<EOR, true>],
];

/// ANDI, ORI, EORI #<data>,CCR and (privileged) ,SR: the immediate word, eight idle clocks, the
/// operation, then the prefetch queue refilled under the new SR.
fn to_sr(ops: &mut Vec<Op>, kind: u8, sr: bool) {
    if sr {
        privileged(ops);
    }
    ops.extend([Op::Do(|c| c.t.src = c.irc as u32), Op::Np, Op::Idle(8), Op::Do(STATUS[kind as usize][sr as usize])]);
    refill(ops);
}

/// BTST, BCHG, BCLR, BSET with the bit number in Dn (`dynamic`) or in an immediate byte. On Dn:
/// the prefetch, then two idle clocks (BCLR four), and two more when the bit is in the upper
/// word, as the vectors show (BTST: never). In memory a byte read, the prefetch and the write;
/// BTST Dn,#<data> tests the immediate byte, then idles two clocks.
fn bits(ops: &mut Vec<Op>, kind: u8, ea: Mode, dynamic: bool) {
    if dynamic {
        ops.push(Op::Do(|c| c.t.src = c.d[reg_x(c)]));
    } else {
        ea::read(ops, Mode::Imm, Size::B, true);
    }
    let op = BIT[kind as usize];
    match ea {
        Mode::D(n) => {
            ops.extend([Op::Do(LOAD_D[n as usize][2]), Op::Do(op[0])]);
            if kind != BTST {
                ops.push(Op::Do(STORE_D[n as usize][2]));
            }
            ops.extend([Op::Ir, Op::Np, Op::Idle(if kind == BCLR { 4 } else { 2 })]);
            if kind != BTST {
                ops.push(Op::Jump(|c| c.t.src & 31 < 16, ahead(ops, 2)));
                ops.push(Op::Idle(2));
            }
        }
        _ => {
            ea::address(ops, ea, Size::B);
            ea::read(ops, ea, Size::B, false);
            ops.extend([Op::Do(op[1]), Op::Ir, Op::Np]);
            match ea {
                Mode::Imm => ops.push(Op::Idle(2)),
                _ if kind != BTST => ea::write(ops, ea, Size::B),
                _ => {}
            }
        }
    }
}

/// Scc <ea>: $FF when the condition holds, else $00. On Dn two idle clocks after the prefetch when
/// it holds; in memory the byte is read first, then written after the prefetch, like CLR's.
fn scc(ops: &mut Vec<Op>, ea: Mode) {
    let value = Op::Do(|c| c.t.data = if holds(c) { 0xFF } else { 0 });
    match ea {
        Mode::D(n) => {
            ops.extend([value, Op::Do(STORE_D[n as usize][0]), Op::Ir, Op::Np]);
            ops.push(Op::Jump(|c| !holds(c), ahead(ops, 2)));
            ops.push(Op::Idle(2));
        }
        _ => {
            ea::address(ops, ea, Size::B);
            ea::read(ops, ea, Size::B, false);
            ops.extend([value, Op::Ir, Op::Np]);
            ea::write(ops, ea, Size::B);
        }
    }
}

/// TAS's test: the byte's flags, then its bit 7 set.
fn test_and_set(c: &mut M68k) {
    set_logic(c, c.t.data, Size::B);
    c.t.data |= 0x80;
}

/// TAS <ea>: in memory the read-modify-write cycle (read, two idle clocks, write: one 10-clock
/// cycle in the vectors), then the prefetch.
fn tas(ops: &mut Vec<Op>, ea: Mode) {
    match ea {
        Mode::D(n) => {
            ops.extend([Op::Do(LOAD_D[n as usize][0]), Op::Do(test_and_set), Op::Do(STORE_D[n as usize][0])]);
            prefetch_then_idle(ops, Size::B, 0);
        }
        _ => {
            ea::address(ops, ea, Size::B);
            ops.extend([
                Op::RmwRead { at: At::Ea(0) },
                Op::Do(test_and_set),
                Op::Idle(2),
                Op::RmwWrite { at: At::Ea(0) },
                Op::Ir,
                Op::Np,
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{N, X};
    use super::*;
    use crate::genesis::m68k::bus::Kind;
    use crate::genesis::m68k::testbus::TestBus;
    use crate::genesis::m68k::tests::{clocks_to_retire, run};
    use crate::{Lane, Trace};

    fn exec(ird: u16, irc: u16, setup: impl Fn(&mut M68k, &mut TestBus)) -> (M68k, TestBus, u64) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        setup(&mut cpu, &mut bus);
        cpu.begin_at(0x1000, ird, irc);
        let n = clocks_to_retire(&mut cpu, &mut bus);
        (cpu, bus, n)
    }

    #[test]
    fn tas_is_one_read_modify_write_cycle() {
        let mut bus = TestBus::default();
        bus.mem.insert(0x2000, 0x01);
        let mut cpu = M68k::new();
        cpu.a[0] = 0x2000;
        cpu.begin_at(0x1000, 0x4AD0, 0x4E71); // tas (a0)
        let n = clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(bus.mem[&0x2000], 0x81);
        let kinds: Vec<_> = bus.log.iter().map(|l| (l.0, l.1)).collect();
        assert_eq!(kinds, [(Kind::Read, 0x2000), (Kind::Write, 0x2000), (Kind::Fetch, 0x1004)]);
        assert!(bus.rmw_seen, "the read and the write are flagged rmw");
        // the vectors: TAS (An) is `t 10` then the prefetch, 14 clocks
        assert_eq!(n, 14);
    }

    #[test]
    fn a_bus_request_waits_until_tas_has_written() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[0] = 0x2000;
        cpu.begin_at(0x1000, 0x4AD0, 0x4E71); // tas (a0)
        let mut c = 0;
        let mut t = Trace::default();
        while bus.log.is_empty() {
            cpu.tick(&mut bus, &mut t, c);
            c += 1;
        }
        bus.br = true;
        run(&mut cpu, &mut bus, 50);
        let kinds: Vec<_> = bus.log.iter().map(|l| l.0).collect();
        assert_eq!(kinds, [Kind::Read, Kind::Write], "the write went out with BR pending, the prefetch did not");
        assert_eq!(cpu.waiting, Some("bus granted to DMA"));
        bus.br = false;
        clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(bus.log.last().map(|l| l.0), Some(Kind::Fetch));
    }

    #[test]
    fn the_bus_is_not_granted_from_tas_s_read_to_its_write() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[0] = 0x2000;
        cpu.begin_at(0x1000, 0x4AD0, 0x4E71); // tas (a0)
        assert!(cpu.bus_granted(), "no bus cycle running yet");
        let mut t = Trace::default();
        let mut c = 0;
        // the read's cycle, the two idle clocks and the write's cycle: never granted
        while bus.log.len() < 2 {
            cpu.tick(&mut bus, &mut t, c);
            c += 1;
            if bus.log.len() < 2 {
                assert!(!cpu.bus_granted(), "granted on clock {c}");
            }
        }
        assert_eq!(bus.log.iter().map(|l| l.0).collect::<Vec<_>>(), [Kind::Read, Kind::Write]);
        assert!(!cpu.bus_granted(), "the write's cycle has its last clock to run");
        cpu.tick(&mut bus, &mut t, c);
        assert!(cpu.bus_granted(), "the write done: the bus can go before the prefetch");
    }

    #[test]
    fn the_bus_lane_shows_tas_as_one_span() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[0] = 0xFF_0000;
        cpu.begin_at(0x1000, 0x4AD0, 0x4E71);
        let mut t = Trace::on();
        for c in 10..24 {
            cpu.tick(&mut bus, &mut t, c);
        }
        let bus_runs: Vec<_> =
            t.runs.iter().filter(|r| r.lane == Lane::Bus).map(|r| (r.from, r.to, r.kind, r.text.as_str())).collect();
        assert_eq!(bus_runs, [(10, 19, "tas", "tas FF0000"), (20, 23, "fetch", "fetch.w 001004 = 0000")]);
    }

    #[test]
    fn tas_on_a_register() {
        let (cpu, bus, n) = exec(0x4AC1, 0x4E71, |c, _| c.d[1] = 0x1234_5600);
        assert_eq!((cpu.d[1], cpu.sr & 0x1F, n), (0x1234_5680, Z, 4));
        assert!(!bus.rmw_seen);
    }

    #[test]
    fn and_or_eor_not_keep_x() {
        // and.w d1,d0
        let (cpu, _, n) = exec(0xC041, 0x4E71, |c, _| {
            c.d[0] = 0xFFFF_8F0F;
            c.d[1] = 0x0000_F0FF;
            c.sr = 0x2713;
        });
        assert_eq!((cpu.d[0], cpu.sr & 0x1F, n), (0xFFFF_800F, X | N, 4));
        // eor.l d1,d0: Dn is the source, the ea the destination; four idle clocks
        let (cpu, _, n) = exec(0xB380, 0x4E71, |c, _| {
            c.d[0] = 0xFFFF_0000;
            c.d[1] = 0xFFFF_0000;
        });
        assert_eq!((cpu.d[0], cpu.d[1], cpu.sr & 0x1F, n), (0, 0xFFFF_0000, Z, 8));
        // not.b (a0)
        let (_, bus, n) = exec(0x4610, 0x4E71, |c, b| {
            c.a[0] = 0x2000;
            b.mem.insert(0x2000, 0x0F);
        });
        assert_eq!((bus.mem[&0x2000], n), (0xF0, 12));
        // ori.b #$80,d0
        let (cpu, _, _) = exec(0x0000, 0x0080, |c, _| c.sr = 0x2701);
        assert_eq!((cpu.d[0], cpu.sr & 0x1F), (0x80, N));
    }

    #[test]
    fn andi_to_ccr_keeps_the_system_byte_and_to_sr_can_leave_supervisor_mode() {
        let (cpu, _, n) = exec(0x023C, 0x0004, |c, _| c.sr = 0x271F);
        assert_eq!((cpu.sr, n), (0x2704, 20));
        // andi #$0700,sr: user mode, the stacks swap, the refill fetches with user FC
        let (cpu, bus, _) = exec(0x027C, 0x0700, |c, _| {
            c.a[7] = 0x8000;
            c.usp = 0x4000;
        });
        assert_eq!((cpu.sr, cpu.a[7], cpu.ssp), (0x0700, 0x4000, 0x8000));
        assert_eq!(bus.log.last().map(|l| l.3), Some(2));
        // in user mode, a privilege violation
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.sr = 0;
        cpu.begin_at(0x1000, 0x007C, 0x0700); // ori #$0700,sr
        assert_eq!(crate::genesis::m68k::tests::exception(&mut cpu, &mut bus), (8, 0x1000));
        assert!(bus.log.iter().all(|l| l.0 != Kind::Fetch || l.1 != 0x1004), "no prefetch past the instruction");
    }

    #[test]
    fn bit_numbers_are_modulo_32_on_a_register_and_8_in_memory() {
        // btst d1,d0 with bit 33 tests bit 1
        let (cpu, _, n) = exec(0x0300, 0x4E71, |c, _| {
            c.d[0] = 0;
            c.d[1] = 33;
        });
        assert_eq!((cpu.sr & Z, n), (Z, 6));
        // bset d1,(a0) with bit 9 sets bit 1
        let (cpu, bus, n) = exec(0x03D0, 0x4E71, |c, b| {
            c.a[0] = 0x2000;
            c.d[1] = 9;
            b.mem.insert(0x2000, 0x01);
        });
        assert_eq!((bus.mem[&0x2000], cpu.sr & Z, n), (0x03, Z, 12));
    }

    #[test]
    fn bit_changes_on_a_register_take_longer_in_the_upper_word() {
        // bclr #3,d0 and bclr #20,d0
        let (cpu, _, n) = exec(0x0880, 0x0003, |c, _| c.d[0] = 0xFF);
        assert_eq!((cpu.d[0], cpu.sr & Z, n), (0xF7, 0, 12));
        assert_eq!(exec(0x0880, 0x0014, |_, _| {}).2, 14);
        // bchg d1,d0: 6 and 8 clocks
        assert_eq!(exec(0x0340, 0x4E71, |c, _| c.d[1] = 15).2, 6);
        assert_eq!(exec(0x0340, 0x4E71, |c, _| c.d[1] = 16).2, 8);
    }

    #[test]
    fn scc_writes_all_ones_or_zeros() {
        // seq d0: Z set, so $FF and two more clocks; sne d0: $00
        let (cpu, _, n) = exec(0x57C0, 0x4E71, |c, _| c.sr = 0x2704);
        assert_eq!((cpu.d[0], n), (0xFF, 6));
        let (cpu, _, n) = exec(0x56C0, 0x4E71, |c, _| {
            c.d[0] = 0x1234_5678;
            c.sr = 0x2704;
        });
        assert_eq!((cpu.d[0], n), (0x1234_5600, 4));
        // sge (a0) with N and V set
        let (_, bus, n) = exec(0x5CD0, 0x4E71, |c, _| {
            c.a[0] = 0x2000;
            c.sr = 0x270A;
        });
        assert_eq!((bus.mem[&0x2000], n), (0xFF, 12));
    }
}
