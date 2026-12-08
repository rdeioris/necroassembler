//! The 68000's exception processing. Every exception saves SR, enters supervisor mode with T
//! cleared, pushes a frame on the supervisor stack, reads its handler's address from the vector
//! table (vector number times four, in supervisor data space) and refills the prefetch queue from
//! the handler: a prefetch, two idle clocks, the second prefetch.
//!
//! - Group 0, an address error (a word access at an odd address): a 14-byte frame. From the top:
//!   PC, SR, IR (the opcode in IRD), the access address (all 32 bits) and a status word with the
//!   access's R/W (bit 4, 1 = read), I/N (bit 3, 1 = a prefetch, as the vectors show) and function
//!   code (bits 2-0), its other bits IR's. A fault while building it is a double bus fault: the
//!   68000 halts.
//! - Groups 1 and 2: a 6-byte frame, PC above SR. The PC is the faulting instruction's for an
//!   illegal instruction, line A, line F and a privilege violation; the next instruction's for
//!   TRAP, TRAPV and CHK; and for trace and interrupts the instruction that would have run next.
//!   For a division by zero the vectors show the dividing instruction's own address.
//! - Interrupts: six idle clocks, PC's low word pushed, an interrupt acknowledge cycle (FC 7, the
//!   level on A3-A1) that answers the vector number or, with VPA, asks for the autovector
//!   (24 + level), four idle clocks, then SR and PC's high word. The mask is raised to the level.
//!
//! The frame's three words go out in the order the vectors show: PC's low word, SR, PC's high
//! word; a group 0 frame then IR, the address's low word, the status word, the address's high
//! word.

use super::{At, M68k, Op, Program, Sz};

/// SR's trace bit.
pub const SR_T: u16 = 0x8000;

/// Address error.
pub const ADDRESS_ERROR: u8 = 3;
/// Illegal instruction.
pub const ILLEGAL: u8 = 4;
/// Division by zero.
pub const ZERO_DIVIDE: u8 = 5;
/// CHK out of bounds.
pub const CHK: u8 = 6;
/// TRAPV with V set.
pub const TRAPV: u8 = 7;
/// Privileged instruction in user mode.
pub const PRIVILEGE: u8 = 8;
/// Trace.
pub const TRACE: u8 = 9;
/// The vector an IACK answered with VPA asks for: 24 + level.
pub const AUTOVECTOR: u8 = 24;

/// The exception's name, for the trace and the panels.
pub fn name(v: u8) -> String {
    match v {
        2 => "bus error".into(),
        ADDRESS_ERROR => "address error".into(),
        ILLEGAL => "illegal instruction".into(),
        ZERO_DIVIDE => "division by zero".into(),
        CHK => "CHK".into(),
        TRAPV => "TRAPV".into(),
        PRIVILEGE => "privilege violation".into(),
        TRACE => "trace".into(),
        10 => "line A".into(),
        11 => "line F".into(),
        24 => "spurious interrupt".into(),
        25..=31 => format!("level {} interrupt", v - AUTOVECTOR),
        32..=47 => format!("TRAP #{}", v - 32),
        _ => format!("exception {v}"),
    }
}

/// Whether an instruction that raised `v` has completed: the trace bit it started with still
/// takes a trace exception after the processing (TRAP, TRAPV, CHK, a division by zero).
pub fn completes_instruction(v: u8) -> bool {
    matches!(v, ZERO_DIVIDE | CHK | TRAPV | 32..=47)
}

/// Idle clocks before the frame goes out (the vectors; the manual's 34 clocks for the others).
fn idle_before(v: u8) -> u8 {
    match v {
        // the bus op that found the odd address spends a clock before the processing starts
        ADDRESS_ERROR => 3,
        // the vectors' one zero divisor, and the manual's 38 clocks
        ZERO_DIVIDE => 8,
        // its prefetch goes straight on to the frame (CHK's own program spends its first clocks)
        TRAPV => 0,
        _ => 4,
    }
}

/// Saves SR, then supervisor mode with T cleared; SP moves down past a frame of `size` bytes.
fn enter(c: &mut M68k, size: u32) {
    c.t.sr = c.sr as u32;
    c.set_sr((c.sr | super::SR_S) & !SR_T);
    c.a[7] = c.a[7].wrapping_sub(size);
    c.t.ea = c.a[7];
    c.t.data = c.t.pc;
}

/// The program of exception `v`'s processing (not an interrupt's: `interrupt_program`).
pub fn program(v: u8) -> Vec<Op> {
    let mut ops = vec![];
    if v == ADDRESS_ERROR {
        ops.push(Op::Do(|c| enter(c, 14)));
    } else {
        ops.push(Op::Do(|c| enter(c, 6)));
    }
    let idle = idle_before(v);
    if idle != 0 {
        ops.push(Op::Idle(idle));
    }
    let at = if v == ADDRESS_ERROR { 8 } else { 0 };
    ops.push(Op::Write { at: At::Ea(at + 4), sz: Sz::Word, hi: false });
    frame_tail(&mut ops, at);
    if v == ADDRESS_ERROR {
        ops.extend([
            Op::Do(|c| c.t.data = c.t.ir),
            Op::Write { at: At::Ea(6), sz: Sz::Word, hi: false },
            Op::Do(|c| c.t.data = c.t.fault),
            Op::Write { at: At::Ea(4), sz: Sz::Word, hi: false },
            Op::Do(|c| c.t.data = c.t.status),
            Op::Write { at: At::Ea(0), sz: Sz::Word, hi: false },
            Op::Do(|c| c.t.data = c.t.fault),
            Op::Write { at: At::Ea(2), sz: Sz::Word, hi: true },
        ]);
    }
    ops.push(Op::Do(|c| {
        let Program::Exception(v) = c.prog else { unreachable!("an exception's program") };
        c.t.count = v as u32;
        c.t.vec = v as u32 * 4;
    }));
    handler(&mut ops);
    ops
}

/// The frame's SR (at `at`) and PC's high word (above it): `t.data` holds the PC on entry.
fn frame_tail(ops: &mut Vec<Op>, at: u8) {
    ops.extend([
        Op::Do(|c| c.t.data = c.t.sr),
        Op::Write { at: At::Ea(at), sz: Sz::Word, hi: false },
        Op::Do(|c| c.t.data = c.t.pc),
        Op::Write { at: At::Ea(at + 2), sz: Sz::Word, hi: true },
    ]);
}

/// The level of the interrupt being processed.
fn level(c: &M68k) -> u8 {
    let Program::Interrupt(level) = c.prog else { unreachable!("an interrupt's program") };
    level
}

/// The handler's address read from the vector in `t.vec`, then the prefetch queue refilled.
fn handler(ops: &mut Vec<Op>) {
    ops.extend([
        Op::Read { at: At::Vector(0), sz: Sz::Word, hi: true },
        Op::Read { at: At::Vector(2), sz: Sz::Word, hi: false },
        Op::Do(|c| {
            c.pc = c.t.data;
            c.taken(c.t.count as u8);
        }),
        Op::Np,
        Op::Idle(2),
        Op::Ir,
        Op::Np,
    ]);
}

/// An interrupt's processing, level in the program (`Program::Interrupt`): 44 clocks with an
/// IACK that answers in four.
pub fn interrupt_program() -> Vec<Op> {
    let mut ops = vec![
        Op::Idle(6),
        Op::Do(|c| {
            enter(c, 6);
            c.sr = (c.sr & !0x0700) | (level(c) as u16) << 8;
        }),
        Op::Write { at: At::Ea(4), sz: Sz::Word, hi: false },
        Op::Iack,
        Op::Do(|c| {
            let v = if c.t.data as u16 == 0xFFFF { AUTOVECTOR + level(c) } else { c.t.data as u8 };
            c.t.count = v as u32;
            c.t.vec = v as u32 * 4;
        }),
        Op::Idle(4),
    ];
    frame_tail(&mut ops, 0);
    handler(&mut ops);
    ops
}

#[cfg(test)]
mod tests {
    use super::super::bus::Kind;
    use super::super::testbus::TestBus;
    use super::super::tests::{clocks_to_retire, exception};
    use super::super::{M68k, Program};
    use crate::genesis::timing::INTERRUPT_CLOCKS;
    use crate::{Component, Lane, Reader, Trace, Writer};

    #[test]
    fn an_interrupt_acknowledges_takes_the_autovector_and_masks() {
        let mut bus = TestBus { ipl: 6, ..Default::default() };
        bus.set_long(0x78, 0x0000_3000); // level 6 autovector
        bus.set_word(0x3000, 0x4E71);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x00FF_FE00;
        cpu.sr = 0x2300;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        clocks_to_retire(&mut cpu, &mut bus); // the nop
        let mut t = Trace::on();
        let mut c = 100;
        // Ruling 3: the manual's 44 clocks end with the handler's second prefetch, four clocks
        // after its `Ir`; so the count runs until the handler's NOP starts (its Ir is at 40, its
        // retiring at 48).
        while !(cpu.ird_pc == 0x3000 && cpu.opcode().is_some()) {
            cpu.tick(&mut bus, &mut t, c);
            c += 1;
            assert!(c < 300, "never reached the handler");
        }
        assert_eq!(cpu.sr & 0x0700, 0x0600, "mask raised to the level");
        assert_eq!(cpu.a[7], 0x00FF_FDFA, "SR and PC pushed");
        assert!(bus.log.iter().any(|l| l.0 == Kind::Iack && l.3 == 7), "an IACK cycle with FC 7");
        assert_eq!(c - 100, INTERRUPT_CLOCKS as u64);
        assert_eq!((bus.word(0xFF_FDFA), bus.word(0xFF_FDFE)), (0x2300, 0x1002), "the old SR, the next instruction");
        let point = t.points.iter().find(|p| p.lane == Lane::Exception).expect("a point");
        assert_eq!(point.text, "level 6 interrupt → 003000");
        assert!(t.runs.iter().any(|r| r.lane == Lane::Exception && r.to - r.from + 1 == 44));
    }

    #[test]
    fn an_odd_word_access_is_an_address_error_with_its_long_frame() {
        let mut bus = TestBus::default();
        bus.set_long(0x0C, 0x0000_4000);
        bus.set_word(0x4000, 0x60FE); // bra.s *: the handler stays put
        let mut cpu = M68k::new();
        cpu.a[7] = 0x00FF_FE00;
        cpu.a[0] = 0x2001;
        cpu.sr = 0x2700;
        cpu.begin_at(0x1000, 0x3010, 0x4E71); // move.w (a0),d0
        super::super::tests::run(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.ird_pc, 0x4000);
        assert_eq!(cpu.a[7], 0x00FF_FE00 - 14);
        let frame = 0x00FF_FE00 - 14;
        assert_eq!((bus.word(frame + 2) as u32) << 16 | bus.word(frame + 4) as u32, 0x2001, "the access address");
        assert_eq!(bus.word(frame + 6), 0x3010, "the instruction register");
        assert_eq!(bus.word(frame) & 0x1F, 0x15, "a read, not a prefetch, in supervisor data space");
    }

    #[test]
    fn the_address_error_point_names_the_access() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.a[0] = 0x0100_2001;
        cpu.begin_at(0x1000, 0x3010, 0x4E71);
        let mut t = Trace::on();
        for c in 0..100 {
            cpu.tick(&mut bus, &mut t, c);
        }
        let p = t.points.iter().find(|p| p.lane == Lane::Exception).expect("a point");
        assert_eq!(p.text, "address error reading 002001");
    }

    #[test]
    fn stop_waits_for_an_interrupt_above_the_mask() {
        let mut bus = TestBus::default();
        bus.set_long(0x70, 0x0000_3000); // level 4
        bus.set_word(0x3000, 0x60FE); // bra.s *
        let mut cpu = M68k::new();
        cpu.a[7] = 0x00FF_FE00;
        cpu.sr = 0x2700;
        cpu.begin_at(0x1000, 0x4E72, 0x2300); // stop #$2300
        super::super::tests::run(&mut cpu, &mut bus, 1000);
        assert_eq!(cpu.waiting, Some("stopped"));
        bus.ipl = 3;
        super::super::tests::run(&mut cpu, &mut bus, 100);
        assert_eq!(cpu.waiting, Some("stopped"), "level 3 is not above the mask");
        bus.ipl = 4;
        super::super::tests::run(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.ird_pc, 0x3000);
        assert_eq!(bus.word(0xFF_FDFE), 0x1004, "the instruction past the STOP pushed");
    }

    #[test]
    fn trap_pushes_the_next_instruction_and_names_its_handler() {
        let mut bus = TestBus::default();
        bus.set_long(0x80, 0x0000_0400);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0x0000; // user mode: the frame goes on the supervisor stack
        cpu.ssp = 0x9000;
        cpu.begin_at(0x1000, 0x4E40, 0x4E71); // trap #0
        let mut t = Trace::on();
        for c in 0..34 {
            cpu.tick(&mut bus, &mut t, c);
        }
        assert_eq!((cpu.retired, cpu.ird_pc, cpu.a[7], cpu.usp, cpu.sr), (Some(0x1000), 0x400, 0x8FFA, 0x8000, 0x2000));
        assert_eq!((bus.word(0x8FFA), bus.word(0x8FFE)), (0x0000, 0x1002));
        assert_eq!(t.points.iter().find(|p| p.lane == Lane::Exception).unwrap().text, "TRAP #0 → 000400");
    }

    #[test]
    fn an_instruction_begun_with_t_set_is_followed_by_a_trace() {
        let mut bus = TestBus::default();
        bus.set_long(0x24, 0x0000_5000);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0xA700;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4, "the nop runs");
        assert_eq!(exception(&mut cpu, &mut bus), (9, 0x1002));
        assert_eq!((bus.word(0x7FFA), bus.word(0x7FFE)), (0xA700, 0x1002));
        assert_eq!(cpu.sr & 0x8000, 0, "T cleared");
    }

    #[test]
    fn level_7_is_taken_on_its_rising_edge_only() {
        let mut bus = TestBus { ipl: 7, ..Default::default() };
        bus.set_long(0x7C, 0x0000_6000);
        bus.set_word(0x6000, 0x4E71);
        bus.set_word(0x6002, 0x4E71);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0x2700;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(exception(&mut cpu, &mut bus), (31, 0x1002));
        // still at 7 with the mask at 7: no new edge, the handler runs
        clocks_to_retire(&mut cpu, &mut bus);
        assert_eq!(cpu.retired, Some(0x6000));
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), 4);
        assert_eq!(cpu.retired, Some(0x6002));
    }

    #[test]
    fn a_fault_in_an_address_errors_processing_is_a_double_bus_fault() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8001; // the frame's writes are odd
        cpu.a[0] = 0x2001;
        cpu.begin_at(0x1000, 0x3010, 0x4E71);
        super::super::tests::run(&mut cpu, &mut bus, 100);
        assert!(cpu.halted.as_deref().unwrap().starts_with("double bus fault"));
    }

    #[test]
    fn save_and_restore_mid_interrupt() {
        let mut bus = TestBus { ipl: 2, ..Default::default() };
        bus.set_long(0x68, 0x3000);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0x2000;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        super::super::tests::run(&mut cpu, &mut bus, 20);
        assert_eq!(cpu.prog, Program::Interrupt(2));
        let mut w = Writer::new();
        cpu.save(&mut w);
        let mut copy = M68k::new();
        copy.restore(&mut Reader::new(&w.buf));
        let mut w2 = Writer::new();
        copy.save(&mut w2);
        assert_eq!(w.buf, w2.buf);
        let mut bus2 = TestBus { ipl: 2, mem: bus.mem.clone(), ..Default::default() };
        assert_eq!(clocks_to_retire(&mut cpu, &mut bus), clocks_to_retire(&mut copy, &mut bus2));
        assert_eq!((cpu.retired, copy.retired), (Some(0x3000), Some(0x3000)), "the interrupt retires nothing");
        assert_eq!(bus.log[bus.log.len() - bus2.log.len()..], bus2.log);
    }

    /// The PC in the 6-byte frame at `sp`.
    fn stacked_pc(bus: &TestBus, sp: u32) -> u32 {
        (bus.word(sp + 2) as u32) << 16 | bus.word(sp + 4) as u32
    }

    /// Runs `ird` at 1000h in supervisor mode with SSP at 8000h: the exception it raises and the
    /// PC its frame holds.
    fn raised_by(ird: u16) -> (u8, u32) {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.begin_at(0x1000, ird, 0x4E71);
        let (v, _) = exception(&mut cpu, &mut bus);
        assert_eq!(cpu.a[7], 0x7FFA);
        (v, stacked_pc(&bus, 0x7FFA))
    }

    #[test]
    fn illegal_instructions_and_lines_a_and_f_push_the_faulting_instruction() {
        assert_eq!(raised_by(0x4AFC), (4, 0x1000), "ILLEGAL");
        assert_eq!(raised_by(0x4E7A), (4, 0x1000), "MOVEC, a 68010 opcode, undecoded on the 68000");
        assert_eq!(raised_by(0xA123), (10, 0x1000), "line A");
        assert_eq!(raised_by(0xF123), (11, 0x1000), "line F");
    }

    #[test]
    fn a_privilege_violation_pushes_the_faulting_instruction() {
        let mut bus = TestBus::default();
        let mut cpu = M68k::new();
        cpu.sr = 0x0000;
        cpu.a[7] = 0x4000;
        cpu.ssp = 0x8000;
        cpu.begin_at(0x1000, 0x007C, 0x0700); // ori #$0700,sr
        exception(&mut cpu, &mut bus);
        assert_eq!((cpu.a[7], cpu.usp), (0x7FFA, 0x4000), "the frame is on the supervisor stack");
        assert_eq!((bus.word(0x7FFA), stacked_pc(&bus, 0x7FFA)), (0x0000, 0x1000));
    }

    #[test]
    fn a_trace_is_taken_before_a_pending_interrupt() {
        let mut bus = TestBus { ipl: 6, ..Default::default() };
        bus.set_long(0x24, 0x5000);
        bus.set_long(0x78, 0x6000);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0xA300;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(exception(&mut cpu, &mut bus), (9, 0x1002), "the trace first");
        assert_eq!(exception(&mut cpu, &mut bus), (30, 0x5000), "then the interrupt, before the trace handler");
        assert_eq!(stacked_pc(&bus, 0x7FF4), 0x5000);
    }

    #[test]
    fn a_trap_begun_with_t_set_is_followed_by_a_trace() {
        let mut bus = TestBus::default();
        bus.set_long(0x80, 0x0400);
        bus.set_long(0x24, 0x5000);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0xA700;
        cpu.begin_at(0x1000, 0x4E40, 0x4E71); // trap #0
        assert_eq!(exception(&mut cpu, &mut bus), (32, 0x1000));
        assert_eq!(exception(&mut cpu, &mut bus), (9, 0x0400), "the trace, at the TRAP handler");
        assert_eq!((stacked_pc(&bus, 0x7FFA), stacked_pc(&bus, 0x7FF4)), (0x1002, 0x0400));
        assert_eq!(bus.word(0x7FF4), 0x2700, "the trace pushes the SR the TRAP left, T clear");
    }

    #[test]
    fn an_iack_answered_with_a_vector_number_takes_that_vector() {
        let mut bus = TestBus { ipl: 5, iack_vector: Some(0x40), ..Default::default() };
        bus.set_long(0x100, 0x7000);
        let mut cpu = M68k::new();
        cpu.a[7] = 0x8000;
        cpu.sr = 0x2000;
        cpu.begin_at(0x1000, 0x4E71, 0x4E71);
        assert_eq!(exception(&mut cpu, &mut bus), (0x40, 0x1002));
        assert_eq!((cpu.pc, cpu.sr & 0x0700), (0x7000, 0x0500));
        let iack = bus.log.iter().find(|l| l.0 == Kind::Iack).expect("an IACK");
        assert_eq!((iack.1, iack.3), (0xFF_FFFB, 7), "level 5 on A3-A1");
    }
}
