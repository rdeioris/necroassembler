//! The core's tests: RESET, the opcodes' bus cycles, the interrupts and their timing, RDY, jamming and
//! save/restore at every cycle, on a bus of 64 KB of RAM.

use super::alu::{B, C, D, I, N, U, Z};
use super::*;
use crate::{Component, Reader, Writer};

/// A read or a write the test bus saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rw {
    Read,
    Write,
}

/// 64 KB of RAM, the lines, and a log of every access `(addr, value, Read|Write)`.
#[derive(Clone)]
struct TestBus {
    mem: Vec<u8>,
    irq: bool,
    nmi: bool,
    rdy: bool,
    log: Vec<(u16, u8, Rw)>,
}

impl TestBus {
    /// RAM with `code` at `at` and the RESET vector pointing at it.
    fn new(at: u16, code: &[u8]) -> TestBus {
        let mut mem = vec![0; 0x10000];
        mem[at as usize..at as usize + code.len()].copy_from_slice(code);
        mem[0xFFFC] = at as u8;
        mem[0xFFFD] = (at >> 8) as u8;
        TestBus { mem, irq: false, nmi: false, rdy: true, log: vec![] }
    }
}

impl Mos6502Bus for TestBus {
    fn read(&mut self, addr: u16) -> u8 {
        let v = self.mem[addr as usize];
        self.log.push((addr, v, Rw::Read));
        v
    }
    fn write(&mut self, addr: u16, v: u8) {
        self.mem[addr as usize] = v;
        self.log.push((addr, v, Rw::Write));
    }
    fn rdy(&self) -> bool {
        self.rdy
    }
    fn irq(&self) -> bool {
        self.irq
    }
    fn nmi(&self) -> bool {
        self.nmi
    }
    fn peek(&self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }
}

/// A core about to fetch at `pc`, with the bus's code there.
fn at(pc: u16, code: &[u8]) -> (Mos6502, TestBus) {
    let mut c = Mos6502::new(Variant::Nmos);
    c.set_pc(pc);
    (c, TestBus::new(pc, code))
}

/// Ticks until an instruction retires: its cycles and its address.
fn step(c: &mut Mos6502, bus: &mut TestBus) -> (u32, u16) {
    for n in 1..=100 {
        if let Tick::Retired { pc } = c.tick(bus) {
            return (n, pc);
        }
    }
    panic!("no instruction retired in 100 cycles");
}

#[test]
fn reset_reads_the_vector_after_five_dummy_cycles() {
    let mut c = Mos6502::new(Variant::Nmos);
    c.pc = 0x1234;
    c.s = 0x00;
    c.p = 0;
    let mut bus = TestBus::new(0x8000, &[0xEA]);
    let mut ticks = vec![];
    for _ in 0..7 {
        ticks.push(c.tick(&mut bus));
    }
    assert_eq!(&ticks[..6], &[Tick::Busy; 6]);
    assert_eq!(ticks[6], Tick::Interrupt { vector: 0x8000 });
    let r = Rw::Read;
    assert_eq!(
        bus.log,
        vec![
            (0x1234, 0, r),
            (0x1234, 0, r),
            (0x0100, 0, r),
            (0x01FF, 0, r),
            (0x01FE, 0, r),
            (0xFFFC, 0x00, r),
            (0xFFFD, 0x80, r),
        ]
    );
    assert_eq!((c.pc, c.s), (0x8000, 0xFD));
    assert_eq!(c.p & I, I);
    // and the program at the vector runs
    assert_eq!(step(&mut c, &mut bus), (2, 0x8000));
}

#[test]
fn power_on_resets_to_s_fd() {
    let mut c = Mos6502::new(Variant::Ricoh2A03);
    let mut bus = TestBus::new(0xC000, &[]);
    for _ in 0..7 {
        c.tick(&mut bus);
    }
    assert_eq!((c.pc, c.s, c.p & I), (0xC000, 0xFD, I));
}

#[test]
fn lda_abs_takes_four_cycles() {
    let (mut c, mut bus) = at(0x0200, &[0xAD, 0x34, 0x12]);
    bus.mem[0x1234] = 0x80;
    assert_eq!(step(&mut c, &mut bus), (4, 0x0200));
    let r = Rw::Read;
    assert_eq!(bus.log, vec![(0x0200, 0xAD, r), (0x0201, 0x34, r), (0x0202, 0x12, r), (0x1234, 0x80, r)]);
    assert_eq!((c.a, c.p & (N | Z), c.pc), (0x80, N, 0x0203));
    assert_eq!(c.last, BusOp { kind: BusKind::Read, addr: 0x1234, value: 0x80 });
}

#[test]
fn lda_imm_and_zp_set_the_flags() {
    let (mut c, mut bus) = at(0x0300, &[0xA9, 0x00, 0xA5, 0x10]);
    bus.mem[0x10] = 0x7F;
    assert_eq!(step(&mut c, &mut bus), (2, 0x0300));
    assert_eq!((c.a, c.p & (N | Z)), (0, Z));
    assert_eq!(step(&mut c, &mut bus), (3, 0x0302));
    assert_eq!((c.a, c.p & (N | Z)), (0x7F, 0));
    assert_eq!(bus.log.last(), Some(&(0x0010, 0x7F, Rw::Read)));
}

#[test]
fn nop_reads_the_next_byte_and_drops_it() {
    let (mut c, mut bus) = at(0x0400, &[0xEA, 0x55]);
    let kinds: Vec<BusKind> = (0..2)
        .map(|_| {
            c.tick(&mut bus);
            c.last.kind
        })
        .collect();
    assert_eq!(kinds, vec![BusKind::Fetch, BusKind::Dummy]);
    assert_eq!(bus.log, vec![(0x0400, 0xEA, Rw::Read), (0x0401, 0x55, Rw::Read)]);
    assert_eq!(c.pc, 0x0401);
}

#[test]
fn stores_write_a() {
    let (mut c, mut bus) = at(0x0500, &[0xA9, 0x42, 0x85, 0x20, 0x8D, 0x00, 0x30]);
    step(&mut c, &mut bus);
    bus.log.clear();
    assert_eq!(step(&mut c, &mut bus), (3, 0x0502));
    assert_eq!(bus.log.last(), Some(&(0x0020, 0x42, Rw::Write)));
    assert_eq!(step(&mut c, &mut bus), (4, 0x0504));
    assert_eq!(bus.log.last(), Some(&(0x3000, 0x42, Rw::Write)));
    assert_eq!(c.last.kind, BusKind::Write);
    assert_eq!((bus.mem[0x20], bus.mem[0x3000]), (0x42, 0x42));
}

#[test]
fn jmp_abs_takes_three_cycles() {
    let (mut c, mut bus) = at(0x0600, &[0x4C, 0x00, 0x07]);
    assert_eq!(step(&mut c, &mut bus), (3, 0x0600));
    assert_eq!(c.pc, 0x0700);
    assert_eq!(c.instr_pc(), 0x0700);
}

#[test]
fn rdy_holds_reads_and_lets_writes_through() {
    let (mut c, mut bus) = at(0x0200, &[0xAD, 0x34, 0x12, 0x8D, 0x00, 0x30]);
    c.tick(&mut bus);
    c.tick(&mut bus);
    bus.rdy = false;
    let before = bus.log.len();
    assert_eq!(c.tick(&mut bus), Tick::Stalled { addr: 0x0202 });
    assert_eq!(c.tick(&mut bus), Tick::Stalled { addr: 0x0202 });
    assert_eq!(bus.log.len(), before);
    bus.rdy = true;
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    assert_eq!(bus.log.last(), Some(&(0x0202, 0x12, Rw::Read)));
    assert_eq!(c.tick(&mut bus), Tick::Retired { pc: 0x0200 });
    // STA abs: three reads, then the write goes on with RDY low
    for _ in 0..3 {
        c.tick(&mut bus);
    }
    bus.rdy = false;
    assert_eq!(c.tick(&mut bus), Tick::Retired { pc: 0x0203 });
    assert_eq!(bus.log.last(), Some(&(0x3000, 0x00, Rw::Write)));
    // and the next fetch waits
    assert_eq!(c.tick(&mut bus), Tick::Stalled { addr: 0x0206 });
}

#[test]
fn jam_reads_ffff_and_fffe_then_stays_jammed() {
    let (mut c, mut bus) = at(0x0200, &[0x02, 0x77]);
    bus.mem[0xFFFE] = 0x34;
    bus.mem[0xFFFF] = 0x12;
    let ticks: Vec<Tick> = (0..7).map(|_| c.tick(&mut bus)).collect();
    assert_eq!(ticks, [Tick::Busy, Tick::Busy, Tick::Busy, Tick::Busy, Tick::Jammed, Tick::Jammed, Tick::Jammed]);
    assert_eq!(c.jammed, Some(0x02));
    let r = Rw::Read;
    let addrs: Vec<(u16, Rw)> = bus.log.iter().map(|&(a, _, rw)| (a, rw)).collect();
    assert_eq!(addrs, [(0x0200, r), (0x0201, r), (0xFFFF, r), (0xFFFE, r), (0xFFFE, r), (0xFFFF, r), (0xFFFF, r)]);
    assert_eq!(c.pc, 0x0201);
    c.reset();
    assert_eq!(c.jammed, None);
    assert_eq!(c.tick(&mut bus), Tick::Busy);
}

#[test]
fn nmi_edges_are_latched() {
    let (mut c, mut bus) = irq_setup(&[0xEA, 0xEA]);
    bus.nmi = true;
    c.tick(&mut bus);
    assert!(c.nmi_pending);
    assert!(!c.nmi_polled, "NOP polls at the top of its last tick, not yet");
    // that poll sees the latch: the NMI follows the NOP
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0400));
}

#[test]
fn an_nmi_edge_after_the_poll_waits_for_the_next_instruction() {
    // the edge comes during NOP's last cycle (the lines at the top of tick 3), after its poll
    let (mut c, mut bus) = irq_setup(&[0xEA; 4]);
    ticks(&mut c, &mut bus, 2);
    bus.nmi = true;
    c.tick(&mut bus);
    assert!(c.nmi_pending);
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0201], 0x0400));
    assert_eq!((bus.mem[0x01FF], bus.mem[0x01FE]), (0x02, 0x02));
}

#[test]
fn an_irq_during_the_second_to_last_cycle_is_taken_right_after() {
    // LDA abs: the IRQ driven during cycle 3 is seen by the poll at the top of tick 4
    let (mut c, mut bus) = irq_setup(&[0xAD, 0x00, 0x10, 0xEA]);
    ticks(&mut c, &mut bus, 3);
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0300));
    // driven only from cycle 4, the last: the next instruction runs first
    let (mut c, mut bus) = irq_setup(&[0xAD, 0x00, 0x10, 0xEA]);
    assert_eq!(ticks(&mut c, &mut bus, 4)[3], Tick::Retired { pc: 0x0200 });
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0203], 0x0300));
    // driven during cycle 3 and dropped in cycle 4: still taken, the poll saw it
    let (mut c, mut bus) = irq_setup(&[0xAD, 0x00, 0x10, 0xEA]);
    ticks(&mut c, &mut bus, 3);
    bus.irq = true;
    assert_eq!(c.tick(&mut bus), Tick::Retired { pc: 0x0200 });
    bus.irq = false;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![], 0x0300));
}

#[test]
fn the_poll_runs_again_while_rdy_holds_the_last_cycle() {
    // LDA abs held on its last read: an IRQ that comes during the stall is seen by the retried poll
    let (mut c, mut bus) = irq_setup(&[0xAD, 0x00, 0x10, 0xEA]);
    ticks(&mut c, &mut bus, 3);
    bus.rdy = false;
    assert_eq!(c.tick(&mut bus), Tick::Stalled { addr: 0x1000 });
    bus.irq = true;
    c.tick(&mut bus);
    bus.rdy = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0300));
}

/// The bus log's addresses and directions.
fn accesses(bus: &TestBus) -> Vec<(u16, Rw)> {
    bus.log.iter().map(|&(a, _, rw)| (a, rw)).collect()
}

#[test]
fn an_indexed_read_spends_a_cycle_at_the_unfixed_address_only_on_a_page_cross() {
    // LDX #$01; LDA $12FF,X; LDA $1200,X
    let (mut c, mut bus) = at(0x0200, &[0xA2, 0x01, 0xBD, 0xFF, 0x12, 0xBD, 0x00, 0x12]);
    bus.mem[0x1300] = 0x5A;
    step(&mut c, &mut bus);
    bus.log.clear();
    assert_eq!(step(&mut c, &mut bus), (5, 0x0202));
    let r = Rw::Read;
    assert_eq!(accesses(&bus), [(0x0202, r), (0x0203, r), (0x0204, r), (0x1200, r), (0x1300, r)]);
    assert_eq!(c.a, 0x5A);
    bus.log.clear();
    assert_eq!(step(&mut c, &mut bus), (4, 0x0205));
    assert_eq!(accesses(&bus), [(0x0205, r), (0x0206, r), (0x0207, r), (0x1201, r)]);
}

#[test]
fn an_indexed_store_always_reads_the_unfixed_address_first() {
    // LDY #$01; STA ($10),Y with the pointer $12FF wrapping in page 0's $FF/$00 too
    let (mut c, mut bus) = at(0x0200, &[0xA0, 0x10, 0x91, 0xFF]);
    (bus.mem[0xFF], bus.mem[0x00]) = (0x00, 0x12);
    step(&mut c, &mut bus);
    bus.log.clear();
    assert_eq!(step(&mut c, &mut bus), (6, 0x0202));
    let (r, w) = (Rw::Read, Rw::Write);
    assert_eq!(accesses(&bus), [(0x0202, r), (0x0203, r), (0x00FF, r), (0x0000, r), (0x1210, r), (0x1210, w)]);
}

#[test]
fn a_read_modify_write_writes_the_byte_back_then_the_result() {
    // INC $1234
    let (mut c, mut bus) = at(0x0200, &[0xEE, 0x34, 0x12]);
    bus.mem[0x1234] = 0x41;
    assert_eq!(step(&mut c, &mut bus), (6, 0x0200));
    let tail: Vec<_> = bus.log[3..].to_vec();
    assert_eq!(tail, [(0x1234, 0x41, Rw::Read), (0x1234, 0x41, Rw::Write), (0x1234, 0x42, Rw::Write)]);
    assert_eq!(c.last.kind, BusKind::Write);
}

#[test]
fn jmp_indirect_takes_the_high_byte_from_the_same_page() {
    let (mut c, mut bus) = at(0x0200, &[0x6C, 0xFF, 0x10]);
    (bus.mem[0x10FF], bus.mem[0x1000], bus.mem[0x1100]) = (0x34, 0x12, 0x99);
    assert_eq!(step(&mut c, &mut bus), (5, 0x0200));
    assert_eq!(&accesses(&bus)[3..], [(0x10FF, Rw::Read), (0x1000, Rw::Read)]);
    assert_eq!(c.pc, 0x1234);
}

#[test]
fn decimal_99_plus_1_is_0_with_carry() {
    // SED; CLC; LDA #$99; ADC #$01
    let (mut c, mut bus) = at(0x0200, &[0xF8, 0x18, 0xA9, 0x99, 0x69, 0x01]);
    for _ in 0..4 {
        step(&mut c, &mut bus);
    }
    assert_eq!((c.a, c.p & C, c.p & D), (0x00, C, D));
    // the 2A03 ignores D
    let mut c = Mos6502::new(Variant::Ricoh2A03);
    c.set_pc(0x0200);
    for _ in 0..4 {
        step(&mut c, &mut bus);
    }
    assert_eq!((c.a, c.p & C), (0x9A, 0));
}

#[test]
fn branches_take_two_three_or_four_cycles() {
    // BNE not taken (Z set by LDA #0), BEQ +2 taken in the page, then BEQ +$10 into the next page
    let (mut c, mut bus) = at(0x02F0, &[0xA9, 0x00, 0xD0, 0x02, 0xF0, 0x02, 0xEA, 0xEA, 0xF0, 0x10]);
    step(&mut c, &mut bus);
    assert_eq!(step(&mut c, &mut bus), (2, 0x02F2));
    assert_eq!(step(&mut c, &mut bus), (3, 0x02F4));
    assert_eq!(c.pc, 0x02F8);
    bus.log.clear();
    assert_eq!(step(&mut c, &mut bus), (4, 0x02F8));
    assert_eq!(c.pc, 0x030A);
    let r = Rw::Read;
    assert_eq!(accesses(&bus), [(0x02F8, r), (0x02F9, r), (0x02FA, r), (0x020A, r)]);
}

#[test]
fn jsr_and_rts_push_and_pull_the_return_address_minus_one() {
    // JSR $0300 ... RTS at $0300
    let (mut c, mut bus) = at(0x0200, &[0x20, 0x00, 0x03]);
    bus.mem[0x0300] = 0x60;
    c.s = 0xFF;
    assert_eq!(step(&mut c, &mut bus), (6, 0x0200));
    assert_eq!((c.pc, c.s, bus.mem[0x01FF], bus.mem[0x01FE]), (0x0300, 0xFD, 0x02, 0x02));
    assert_eq!(step(&mut c, &mut bus), (6, 0x0300));
    assert_eq!((c.pc, c.s), (0x0203, 0xFF));
}

#[test]
fn brk_pushes_b_and_bit_5_and_sets_i() {
    let (mut c, mut bus) = at(0x0200, &[0x00, 0xFF]);
    (bus.mem[0xFFFE], bus.mem[0xFFFF]) = (0x00, 0x90);
    (c.s, c.p) = (0xFF, 0x20);
    assert_eq!(step(&mut c, &mut bus), (7, 0x0200));
    assert_eq!((bus.mem[0x01FF], bus.mem[0x01FE], bus.mem[0x01FD]), (0x02, 0x02, 0x30));
    assert_eq!((c.pc, c.p), (0x9000, 0x24));
}

#[test]
fn sha_crossing_a_page_writes_to_the_page_its_value_names() {
    // LDA #$FF; LDX #$2F; LDY #$02; SHA $12FF,Y: the value is A & X & ($12 + 1) = $03, at $0301
    let (mut c, mut bus) = at(0x0200, &[0xA9, 0xFF, 0xA2, 0x2F, 0xA0, 0x02, 0x9F, 0xFF, 0x12]);
    for _ in 0..3 {
        step(&mut c, &mut bus);
    }
    assert_eq!(step(&mut c, &mut bus), (5, 0x0206));
    assert_eq!(bus.log.last(), Some(&(0x0301, 0x03, Rw::Write)));
}

#[test]
fn ane_and_lxa_or_in_their_constants() {
    // LDA #$00; LDX #$FF; ANE #$FF; LDA #$00; LXA #$0F
    let (mut c, mut bus) = at(0x0200, &[0xA9, 0x00, 0xA2, 0xFF, 0x8B, 0xFF, 0xA9, 0x00, 0xAB, 0x0F]);
    for _ in 0..3 {
        step(&mut c, &mut bus);
    }
    assert_eq!(c.a, 0xEE);
    step(&mut c, &mut bus);
    step(&mut c, &mut bus);
    assert_eq!((c.a, c.x), (0x0E, 0x0E));
}

/// A core at $0200 with `code`, I clear, S = $FF, the IRQ/BRK vector at $0300 and the NMI vector at
/// $0400, both handlers NOPs.
fn irq_setup(code: &[u8]) -> (Mos6502, TestBus) {
    let (mut c, mut bus) = at(0x0200, code);
    (c.s, c.p) = (0xFF, U);
    (bus.mem[0xFFFE], bus.mem[0xFFFF], bus.mem[0xFFFA], bus.mem[0xFFFB]) = (0x00, 0x03, 0x00, 0x04);
    for handler in [0x0300, 0x0400] {
        bus.mem[handler..handler + 16].fill(0xEA);
    }
    (c, bus)
}

/// `n` ticks.
fn ticks(c: &mut Mos6502, bus: &mut TestBus, n: usize) -> Vec<Tick> {
    (0..n).map(|_| c.tick(bus)).collect()
}

/// Ticks until an interrupt sequence ends (at most 100): the instructions retired on the way.
fn until_interrupt(c: &mut Mos6502, bus: &mut TestBus) -> (Vec<u16>, u16) {
    let mut retired = vec![];
    for _ in 0..100 {
        match c.tick(bus) {
            Tick::Retired { pc } => retired.push(pc),
            Tick::Interrupt { vector } => return (retired, vector),
            _ => {}
        }
    }
    panic!("no interrupt in 100 cycles");
}

#[test]
fn an_irq_runs_its_seven_cycles_after_the_instruction() {
    let (mut c, mut bus) = irq_setup(&[0xEA, 0xEA]);
    bus.irq = true;
    assert_eq!(ticks(&mut c, &mut bus, 2)[1], Tick::Retired { pc: 0x0200 });
    bus.log.clear();
    let t = ticks(&mut c, &mut bus, 7);
    assert_eq!(&t[..6], &[Tick::Busy; 6]);
    assert_eq!(t[6], Tick::Interrupt { vector: 0x0300 });
    let (r, w) = (Rw::Read, Rw::Write);
    assert_eq!(
        bus.log,
        [
            (0x0201, 0xEA, r),
            (0x0201, 0xEA, r),
            (0x01FF, 0x02, w),
            (0x01FE, 0x01, w),
            (0x01FD, U, w),
            (0xFFFE, 0x00, r),
            (0xFFFF, 0x03, r),
        ]
    );
    assert_eq!((c.pc, c.s, c.p & I), (0x0300, 0xFC, I));
    // the handler's first instruction runs; the IRQ still held is masked by I now
    assert_eq!(ticks(&mut c, &mut bus, 2)[1], Tick::Retired { pc: 0x0300 });
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    assert_eq!(c.instr_pc(), 0x0301);
}

#[test]
fn an_irq_is_masked_by_i() {
    let (mut c, mut bus) = irq_setup(&[0xEA, 0xEA, 0xEA]);
    c.p |= I;
    bus.irq = true;
    let t = ticks(&mut c, &mut bus, 6);
    assert_eq!([t[1], t[3], t[5]], [0x0200, 0x0201, 0x0202].map(|pc| Tick::Retired { pc }));
}

#[test]
fn an_nmi_is_taken_once_per_edge() {
    let (mut c, mut bus) = irq_setup(&[0xEA; 8]);
    c.p |= I;
    bus.nmi = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0400));
    assert_eq!(bus.mem[0x01FD], U | I, "an NMI pushes B clear");
    // the line held: no second NMI
    assert_eq!(ticks(&mut c, &mut bus, 6)[5], Tick::Retired { pc: 0x0402 });
    bus.nmi = false;
    c.tick(&mut bus);
    bus.nmi = true;
    assert_eq!(until_interrupt(&mut c, &mut bus).1, 0x0400);
}

#[test]
fn an_nmi_by_brks_fifth_cycle_hijacks_it() {
    for (late, vector) in [(false, 0x0400), (true, 0x0300)] {
        let (mut c, mut bus) = irq_setup(&[0x00, 0xFF]);
        // the lines a tick reads are the previous cycle's: before the 5th tick = during the 4th
        ticks(&mut c, &mut bus, if late { 5 } else { 4 });
        bus.nmi = true;
        let t = ticks(&mut c, &mut bus, if late { 2 } else { 3 });
        assert_eq!(*t.last().unwrap(), Tick::Retired { pc: 0x0200 });
        assert_eq!(c.pc, vector, "late {late}");
        assert_eq!(bus.mem[0x01FD], U | B, "BRK pushes B set, hijacked or not");
        if late {
            // too late to hijack: the NMI comes after the BRK handler's first instruction
            assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0300], 0x0400));
        } else {
            // consumed by the hijack
            assert_eq!(ticks(&mut c, &mut bus, 4)[3], Tick::Retired { pc: 0x0401 });
        }
    }
}

#[test]
fn an_nmi_during_an_irqs_sequence_hijacks_it() {
    let (mut c, mut bus) = irq_setup(&[0xEA, 0xEA]);
    bus.irq = true;
    ticks(&mut c, &mut bus, 2 + 4);
    bus.nmi = true;
    assert_eq!(ticks(&mut c, &mut bus, 3)[2], Tick::Interrupt { vector: 0x0400 });
    assert_eq!(bus.mem[0x01FD], U, "the IRQ's P, B clear");
    assert_eq!(&bus.log[bus.log.len() - 2..], [(0xFFFA, 0x00, Rw::Read), (0xFFFB, 0x04, Rw::Read)]);
    // the NMI was consumed and I masks the IRQ: the handler runs on
    assert_eq!(ticks(&mut c, &mut bus, 4)[3], Tick::Retired { pc: 0x0401 });
}

#[test]
fn cli_sei_and_plp_change_the_mask_one_instruction_late() {
    // CLI with IRQ held: not taken after CLI (its poll saw I set) but after the next instruction
    let (mut c, mut bus) = irq_setup(&[0x58, 0xEA, 0xEA]);
    c.p |= I;
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200, 0x0201], 0x0300));
    // SEI with IRQ held: taken right after SEI (its poll saw I clear), with I set in the pushed P
    let (mut c, mut bus) = irq_setup(&[0x78, 0xEA]);
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0300));
    assert_eq!(bus.mem[0x01FD], U | I);
    // PLP pulling I clear: taken after the next instruction
    let (mut c, mut bus) = irq_setup(&[0x28, 0xEA, 0xEA]);
    (c.s, c.p) = (0xFE, U | I);
    bus.mem[0x01FF] = U;
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200, 0x0201], 0x0300));
}

#[test]
fn rti_restores_i_before_its_poll() {
    // RTI returning to $0200 with I clear, IRQ held: taken at once, before the code at $0200
    let (mut c, mut bus) = irq_setup(&[0x40]);
    bus.mem[0x0500] = 0x40;
    c.set_pc(0x0500);
    (c.s, c.p) = (0xFC, U | I);
    (bus.mem[0x01FD], bus.mem[0x01FE], bus.mem[0x01FF]) = (U, 0x00, 0x02);
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0500], 0x0300));
    assert_eq!((bus.mem[0x01FF], bus.mem[0x01FE]), (0x02, 0x00), "the pushed address is RTI's target");
}

#[test]
fn a_taken_branch_in_its_page_doesnt_poll_on_its_last_cycle() {
    // BEQ +0 taken (Z set) without a page cross. The branch polls at the top of its 2nd tick (the
    // lines of cycle 1) and not on its 3rd: an IRQ from cycle 2 waits for the next instruction
    let (mut c, mut bus) = irq_setup(&[0xF0, 0x00, 0xEA, 0xEA]);
    c.p |= Z;
    ticks(&mut c, &mut bus, 2);
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200, 0x0202], 0x0300));
    // the same branch crossing a page polls again at the top of its 4th tick: an IRQ from cycle 3
    // is taken right after it
    let (mut c, mut bus) = irq_setup(&[]);
    (bus.mem[0x02FD], bus.mem[0x02FE]) = (0xF0, 0x10);
    c.set_pc(0x02FD);
    c.p |= Z;
    ticks(&mut c, &mut bus, 3);
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x02FD], 0x0300));
    assert_eq!((bus.mem[0x01FF], bus.mem[0x01FE]), (0x03, 0x0F));
    // and a not-taken branch polls on its last cycle as any instruction: an IRQ from cycle 1 is taken
    let (mut c, mut bus) = irq_setup(&[0xF0, 0x00, 0xEA]);
    c.tick(&mut bus);
    bus.irq = true;
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0300));
}

#[test]
fn rdy_lets_runs_of_writes_through_and_stops_at_the_next_read() {
    // BRK: three pushes, then the vector's read waits
    let (mut c, mut bus) = irq_setup(&[0x00, 0xFF]);
    ticks(&mut c, &mut bus, 2);
    bus.rdy = false;
    assert_eq!(ticks(&mut c, &mut bus, 4), [Tick::Busy, Tick::Busy, Tick::Busy, Tick::Stalled { addr: 0xFFFE }]);
    assert_eq!(bus.log.iter().filter(|e| e.2 == Rw::Write).count(), 3);
    // an IRQ's sequence the same
    let (mut c, mut bus) = irq_setup(&[0xEA, 0xEA]);
    bus.irq = true;
    ticks(&mut c, &mut bus, 4);
    bus.rdy = false;
    assert_eq!(ticks(&mut c, &mut bus, 4)[3], Tick::Stalled { addr: 0xFFFE });
    // JSR: two pushes, then the target's high byte waits
    let (mut c, mut bus) = irq_setup(&[0x20, 0x00, 0x03]);
    ticks(&mut c, &mut bus, 3);
    bus.rdy = false;
    assert_eq!(ticks(&mut c, &mut bus, 3), [Tick::Busy, Tick::Busy, Tick::Stalled { addr: 0x0202 }]);
    assert_eq!((bus.mem[0x01FF], bus.mem[0x01FE]), (0x02, 0x02));
    // INC abs: the dummy write and the write, then the next fetch waits
    let (mut c, mut bus) = irq_setup(&[0xEE, 0x00, 0x10]);
    ticks(&mut c, &mut bus, 4);
    bus.rdy = false;
    let t = ticks(&mut c, &mut bus, 3);
    assert_eq!(t, [Tick::Busy, Tick::Retired { pc: 0x0200 }, Tick::Stalled { addr: 0x0203 }]);
    assert_eq!(bus.mem[0x1000], 1);
    // a dummy read waits too: LDA $10FF,X crossing a page, held on the unfixed address
    let (mut c, mut bus) = irq_setup(&[0xBD, 0xFF, 0x10]);
    c.x = 1;
    ticks(&mut c, &mut bus, 3);
    bus.rdy = false;
    assert_eq!(c.tick(&mut bus), Tick::Stalled { addr: 0x1000 });
}

#[test]
fn an_nmi_edge_during_a_stall_is_latched() {
    let (mut c, mut bus) = irq_setup(&[0xAD, 0x00, 0x10, 0xEA]);
    c.tick(&mut bus);
    bus.rdy = false;
    bus.nmi = true;
    c.tick(&mut bus);
    bus.nmi = false;
    c.tick(&mut bus);
    bus.rdy = true;
    // LDA abs polls before its last cycle and sees the latch
    assert_eq!(until_interrupt(&mut c, &mut bus), (vec![0x0200], 0x0400));
}

#[test]
fn reset_frees_a_jammed_core_and_forgets_a_latched_nmi() {
    let (mut c, mut bus) = irq_setup(&[0x02]);
    (bus.mem[0xFFFC], bus.mem[0xFFFD]) = (0x00, 0x05);
    bus.mem[0x0500] = 0xEA;
    ticks(&mut c, &mut bus, 8);
    assert_eq!(c.jammed, Some(0x02));
    bus.nmi = true;
    c.tick(&mut bus);
    assert!(c.nmi_pending);
    c.reset();
    bus.log.clear();
    let t = ticks(&mut c, &mut bus, 7);
    assert_eq!(t[6], Tick::Interrupt { vector: 0x0500 });
    assert_eq!(bus.log.iter().filter(|e| e.2 == Rw::Write).count(), 0, "RESET's stack cycles are reads");
    assert_eq!((c.jammed, c.s, c.p & I), (None, 0xFC, I));
    // the NMI held across the reset makes no new edge
    assert_eq!(ticks(&mut c, &mut bus, 2)[1], Tick::Retired { pc: 0x0500 });
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    assert_eq!(c.instr_pc(), 0x0501);
}

#[test]
fn reset_in_the_middle_of_an_instruction_drops_it() {
    let (mut c, mut bus) = irq_setup(&[0x8D, 0x00, 0x10]);
    (bus.mem[0xFFFC], bus.mem[0xFFFD]) = (0x00, 0x05);
    ticks(&mut c, &mut bus, 2);
    c.reset();
    let t = ticks(&mut c, &mut bus, 7);
    assert_eq!(t[6], Tick::Interrupt { vector: 0x0500 });
    assert_eq!(bus.log.iter().filter(|e| e.2 == Rw::Write).count(), 0, "the store never happens");
    // RESET's first two cycles read at the PC it found
    assert_eq!((bus.log[2].0, bus.log[3].0), (0x0202, 0x0202));
}

/// The state a save records.
fn saved(c: &Mos6502) -> Vec<u8> {
    let mut w = Writer::new();
    c.save(&mut w);
    w.buf
}

#[test]
fn a_save_at_every_cycle_restores_exactly() {
    let code = [0xAD, 0x34, 0x12, 0x8D, 0x00, 0x30, 0x4C, 0x00, 0x02];
    for nmi in [false, true] {
        let mut bus0 = TestBus::new(0x0200, &code);
        bus0.mem[0x1234] = 0x99;
        (bus0.mem[0xFFFA], bus0.mem[0xFFFB]) = (0x00, 0x02);
        // the NMI's edge comes during RESET and is taken after LDA, in the cycles STA and JMP had
        bus0.nmi = nmi;
        // the reference run: RESET, then LDA abs, STA abs, JMP abs (or the NMI's sequence)
        let total = 7 + 4 + 4 + 3;
        let mut reference = Mos6502::new(Variant::Nmos);
        let mut ref_bus = bus0.clone();
        let mut ref_ticks = vec![];
        for _ in 0..total {
            ref_ticks.push(reference.tick(&mut ref_bus));
        }
        for cut in 0..=total {
            let mut c = Mos6502::new(Variant::Nmos);
            let mut bus = bus0.clone();
            let mut ticks = vec![];
            for _ in 0..cut {
                ticks.push(c.tick(&mut bus));
            }
            let buf = saved(&c);
            let mut fresh = Mos6502::new(Variant::Ricoh2A03);
            let mut r = Reader::new(&buf);
            fresh.restore(&mut r);
            assert!(r.done());
            assert_eq!(fresh, c, "cut at cycle {cut}");
            for _ in cut..total {
                ticks.push(fresh.tick(&mut bus));
            }
            assert_eq!(ticks, ref_ticks, "cut at cycle {cut}");
            assert_eq!(bus.log, ref_bus.log, "cut at cycle {cut}");
            assert_eq!(saved(&fresh), saved(&reference), "cut at cycle {cut}");
        }
        let sequences = ref_ticks.iter().filter(|t| matches!(t, Tick::Interrupt { .. })).count();
        assert_eq!(sequences, 1 + nmi as usize, "RESET, and the NMI if asserted");
    }
}

#[test]
fn the_disassemblers_lengths_are_how_far_the_core_moves_pc() {
    for op in 0..=255u8 {
        let (name, _) = dasm::decode(op);
        let control = op & 0x1F == 0x10 || matches!(name, "JMP" | "JSR" | "RTS" | "RTI" | "BRK" | "JAM");
        if control {
            continue;
        }
        let (mut c, mut bus) = at(0x0200, &[op, 0x34, 0x12]);
        step(&mut c, &mut bus);
        let (_, len) = dasm::disasm(|a| bus.peek(a), 0x0200);
        assert_eq!(c.pc, 0x0200 + len as u16, "{op:02X} {name}");
    }
}
