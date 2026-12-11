//! The core's tests: RESET, the first opcodes' bus cycles, RDY, jamming and save/restore at every
//! cycle, on a bus of 64 KB of RAM.

use super::alu::{C, D, I, N, Z};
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
    let (mut c, mut bus) = at(0x0200, &[0xEA]);
    bus.nmi = true;
    c.tick(&mut bus);
    assert!(c.nmi_pending);
    // the edge came during the fetch, before NOP's poll (at the end of that cycle): polled
    assert!(c.nmi_polled);
}

#[test]
fn an_nmi_edge_after_the_poll_waits_for_the_next_instruction() {
    let (mut c, mut bus) = at(0x0200, &[0xEA, 0xEA]);
    c.tick(&mut bus);
    bus.nmi = true;
    c.tick(&mut bus);
    assert!(c.nmi_pending);
    assert!(!c.nmi_polled, "the edge came on the last cycle, after the poll");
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

/// The state a save records.
fn saved(c: &Mos6502) -> Vec<u8> {
    let mut w = Writer::new();
    c.save(&mut w);
    w.buf
}

#[test]
fn a_save_at_every_cycle_restores_exactly() {
    let code = [0xAD, 0x34, 0x12, 0x8D, 0x00, 0x30, 0x4C, 0x00, 0x02];
    let mut bus0 = TestBus::new(0x0200, &code);
    bus0.mem[0x1234] = 0x99;
    // the reference run: RESET, then LDA abs, STA abs, JMP abs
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
}
