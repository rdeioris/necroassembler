//! The core's tests: timing, flags, R, MEMPTR, wait states, the bus request, HALT, interrupts and
//! save/restore at any T-state, on a bus of 64 KB of RAM.

use super::exec::{C, H, N, P, S, X, Y, Z};
use super::*;
use crate::{Component, Reader, Writer};

/// What the test bus saw, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Read(u16),
    Write(u16, u8),
    IoRead(u16),
    IoWrite(u16, u8),
    IntAck,
}

/// 64 KB of RAM, a number of wait states for every access of each kind, the lines and a log of
/// every completed access.
#[derive(Clone)]
struct TestBus {
    mem: Vec<u8>,
    read_waits: u32,
    write_waits: u32,
    io_read_waits: u32,
    io_write_waits: u32,
    /// Wait states given so far to the access in progress.
    waited: u32,
    /// What an I/O read answers.
    io_value: u8,
    /// The byte on the data bus in an interrupt acknowledge.
    ack: u8,
    int: bool,
    nmi: bool,
    busreq: bool,
    log: Vec<Seen>,
}

impl TestBus {
    fn new(code: &[u8]) -> TestBus {
        let mut mem = vec![0; 0x10000];
        mem[..code.len()].copy_from_slice(code);
        TestBus {
            mem,
            read_waits: 0,
            write_waits: 0,
            io_read_waits: 0,
            io_write_waits: 0,
            waited: 0,
            io_value: 0,
            ack: 0xFF,
            int: false,
            nmi: false,
            busreq: false,
            log: vec![],
        }
    }

    /// Wait until `waits` wait states were given, then Ready.
    fn answer(&mut self, waits: u32, v: u8, seen: Seen) -> Access {
        if self.waited < waits {
            self.waited += 1;
            return Access::Wait;
        }
        self.waited = 0;
        self.log.push(seen);
        Access::Ready(v)
    }
}

impl Z80Bus for TestBus {
    fn read(&mut self, addr: u16) -> Access {
        let v = self.mem[addr as usize];
        self.answer(self.read_waits, v, Seen::Read(addr))
    }
    fn write(&mut self, addr: u16, v: u8) -> Access {
        let a = self.answer(self.write_waits, 0, Seen::Write(addr, v));
        if a != Access::Wait {
            self.mem[addr as usize] = v;
        }
        a
    }
    fn io_read(&mut self, port: u16) -> Access {
        self.answer(self.io_read_waits, self.io_value, Seen::IoRead(port))
    }
    fn io_write(&mut self, port: u16, v: u8) -> Access {
        self.answer(self.io_write_waits, 0, Seen::IoWrite(port, v))
    }
    fn int_ack(&mut self) -> u8 {
        self.log.push(Seen::IntAck);
        self.ack
    }
    fn int(&self) -> bool {
        self.int
    }
    fn nmi(&self) -> bool {
        self.nmi
    }
    fn busreq(&self) -> bool {
        self.busreq
    }
    fn peek(&self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }
}

/// Ticks until an instruction retires: its T-states and its address.
fn step(cpu: &mut Z80, bus: &mut TestBus) -> (u32, u16) {
    for t in 1..=1000 {
        if let Tick::Retired { pc } = cpu.tick(bus) {
            return (t, pc);
        }
    }
    panic!("no instruction retired in 1000 T-states");
}

/// A Z80 just out of reset.
fn cpu() -> Z80 {
    let mut c = Z80::new();
    c.reset();
    c
}

fn saved(cpu: &Z80) -> Vec<u8> {
    let mut w = Writer::new();
    cpu.save(&mut w);
    w.buf
}

#[test]
fn nop_takes_four_t_states_and_counts_r_keeping_bit_7() {
    let mut bus = TestBus::new(&[0x00, 0x00, 0x00]);
    let mut c = cpu();
    c.r = 0xFF;
    for _ in 0..3 {
        assert_eq!(c.tick(&mut bus), Tick::Busy);
    }
    assert_eq!(c.tick(&mut bus), Tick::Retired { pc: 0 });
    assert_eq!(c.r, 0x80, "R's low 7 bits wrap, bit 7 stays");
    assert_eq!(c.pc, 1);
    assert_eq!(step(&mut c, &mut bus), (4, 1));
    assert_eq!(c.r, 0x81);
    c.r = 0x7F;
    step(&mut c, &mut bus);
    assert_eq!(c.r, 0x00);
}

#[test]
fn ld_a_n_takes_seven_t_states() {
    let mut bus = TestBus::new(&[0x3E, 0x42]);
    let mut c = cpu();
    assert_eq!(step(&mut c, &mut bus), (7, 0));
    assert_eq!(c.af >> 8, 0x42);
    assert_eq!(c.pc, 2);
    assert_eq!(c.r, 1, "one M1, one refresh");
    assert_eq!(bus.log, [Seen::Read(0), Seen::Read(1)]);
}

#[test]
fn ld_nn_a_takes_thirteen_t_states_and_sets_memptr() {
    // MEMPTR = A << 8 | (nn + 1) & $FF: the low byte wraps on its own
    for (nn, memptr) in [(0x1234u16, 0x1235u16), (0x40FF, 0x1200)] {
        let mut bus = TestBus::new(&[0x3E, 0x12, 0x32, nn as u8, (nn >> 8) as u8]);
        let mut c = cpu();
        step(&mut c, &mut bus);
        assert_eq!(step(&mut c, &mut bus), (13, 2));
        assert_eq!(bus.mem[nn as usize], 0x12);
        assert_eq!(c.memptr, memptr);
        assert_eq!(c.pc, 5);
        assert_eq!(bus.log.last(), Some(&Seen::Write(nn, 0x12)));
    }
}

#[test]
fn jp_nn_takes_ten_t_states_and_sets_memptr() {
    let mut bus = TestBus::new(&[0xC3, 0x00, 0x80]);
    let mut c = cpu();
    assert_eq!(step(&mut c, &mut bus), (10, 0));
    assert_eq!(c.pc, 0x8000);
    assert_eq!(c.memptr, 0x8000);
}

#[test]
fn in_and_out_with_an_immediate_port() {
    // OUT (n),A: port A << 8 | n, MEMPTR A << 8 | (n + 1) & $FF; IN A,(n): MEMPTR (A << 8 | n) + 1
    let mut bus = TestBus::new(&[0x3E, 0x12, 0xD3, 0xFF, 0xDB, 0x34]);
    bus.io_value = 0x99;
    let mut c = cpu();
    step(&mut c, &mut bus);
    assert_eq!(step(&mut c, &mut bus), (11, 2));
    assert_eq!(bus.log.last(), Some(&Seen::IoWrite(0x12FF, 0x12)));
    assert_eq!(c.memptr, 0x1200);
    assert_eq!(step(&mut c, &mut bus), (11, 4));
    assert_eq!(bus.log.last(), Some(&Seen::IoRead(0x1234)));
    assert_eq!(c.af >> 8, 0x99);
    assert_eq!(c.memptr, 0x1235);
}

#[test]
fn halt_repeats_m1_with_pc_held_and_r_counting() {
    let mut bus = TestBus::new(&[0x76, 0x3E]);
    let mut c = cpu();
    assert_eq!(step(&mut c, &mut bus), (4, 0));
    assert!(c.halted);
    assert_eq!(c.pc, 1);
    for n in 1..=5u8 {
        for _ in 0..4 {
            assert_eq!(c.tick(&mut bus), Tick::Busy, "a halted Z80 retires nothing");
        }
        assert_eq!(c.pc, 1);
        assert_eq!(c.r, 1 + n);
        assert_eq!(c.instr_pc(), 0, "still on the HALT");
    }
    // each halted M1 reads at PC and ignores the byte
    assert_eq!(bus.log, [Seen::Read(0), Seen::Read(1), Seen::Read(1), Seen::Read(1), Seen::Read(1), Seen::Read(1)]);
    assert_eq!(c.af >> 8, 0xFF);
}

#[test]
fn each_wait_adds_exactly_one_t_state() {
    // (code, plain T-states, cycles the waits apply to, the kind waited on)
    #[allow(clippy::type_complexity)]
    let cases: [(&[u8], u32, u32, fn(&mut TestBus, u32)); 5] = [
        // M1 alone
        (&[0x00], 4, 1, |b, w| b.read_waits = w),
        // M1 and a memory read
        (&[0x3E, 0x00], 7, 2, |b, w| b.read_waits = w),
        (&[0x32, 0x00, 0x80], 13, 1, |b, w| b.write_waits = w),
        (&[0xD3, 0x00], 11, 1, |b, w| b.io_write_waits = w),
        (&[0xDB, 0x00], 11, 1, |b, w| b.io_read_waits = w),
    ];
    for (code, plain, cycles, set) in cases {
        for w in 0..4 {
            let mut bus = TestBus::new(code);
            set(&mut bus, w);
            let mut c = cpu();
            let (t, _) = step(&mut c, &mut bus);
            assert_eq!(t, plain + w * cycles, "{code:02X?} with {w} wait states per access");
        }
    }
}

#[test]
fn a_bus_request_stops_before_the_next_memory_cycle_and_resumes() {
    let mut bus = TestBus::new(&[0x3E, 0x42]);
    let mut c = cpu();
    c.tick(&mut bus);
    c.tick(&mut bus);
    bus.busreq = true;
    // the M1 cycle in progress ends
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    for _ in 0..5 {
        assert_eq!(c.tick(&mut bus), Tick::BusStopped);
    }
    assert_eq!(bus.log, [Seen::Read(0)], "the operand's read has not started");
    assert_eq!(c.pc, 1);
    bus.busreq = false;
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    assert_eq!(c.tick(&mut bus), Tick::Busy);
    assert_eq!(c.tick(&mut bus), Tick::Retired { pc: 0 });
    assert_eq!(c.af >> 8, 0x42);

    // asserted before an instruction: it stops before the opcode fetch
    let mut bus = TestBus::new(&[0x00]);
    bus.busreq = true;
    let mut c = cpu();
    assert_eq!(c.tick(&mut bus), Tick::BusStopped);
    assert!(bus.log.is_empty());
    assert_eq!(c.r, 0);
    bus.busreq = false;
    assert_eq!(step(&mut c, &mut bus), (4, 0));
}

#[test]
fn save_and_restore_at_every_t_state_replays_identically() {
    // LD A,$12 then LD (nn),A, with a wait state on the write
    let code = [0x3E, 0x12, 0x32, 0x34, 0x12, 0x00];
    let mut bus = TestBus::new(&code);
    bus.write_waits = 1;
    // the run straight through: 7 T, 14 T (13 and the wait), the NOP's 4
    let mut c = cpu();
    let reference: Vec<Tick> = (0..25).map(|_| c.tick(&mut bus)).collect();
    assert_eq!(reference[6], Tick::Retired { pc: 0 });
    assert_eq!(reference[20], Tick::Retired { pc: 2 });
    let end = saved(&c);
    let end_mem = bus.mem.clone();
    for k in 7..=21 {
        let mut bus = TestBus::new(&code);
        bus.write_waits = 1;
        let mut c = cpu();
        let mut ticks: Vec<Tick> = (0..k).map(|_| c.tick(&mut bus)).collect();
        let snap = saved(&c);
        // a Z80 in another state entirely, restored
        let mut d = Z80::new();
        d.pc = 0x5555;
        d.halted = true;
        let mut r = Reader::new(&snap);
        d.restore(&mut r);
        assert!(r.done(), "restore read everything save wrote");
        assert_eq!(saved(&d), snap);
        ticks.extend((k..25).map(|_| d.tick(&mut bus)));
        assert_eq!(ticks, reference, "restored after {k} T-states");
        assert_eq!(saved(&d), end, "restored after {k} T-states");
        assert_eq!(bus.mem, end_mem);
    }
}

#[test]
fn reset_sets_the_documented_registers_and_keeps_the_others() {
    let mut bus = TestBus::new(&[0x3E, 0x42]);
    let mut c = cpu();
    c.tick(&mut bus);
    c.bc = 0x1234;
    c.ix = 0x5678;
    c.i = 0x12;
    c.r = 0x34;
    c.iff1 = true;
    c.iff2 = true;
    c.im = 2;
    c.halted = true;
    c.reset();
    assert_eq!((c.pc, c.sp, c.af, c.i, c.r, c.im), (0, 0xFFFF, 0xFFFF, 0, 0, 0));
    assert!(!c.iff1 && !c.iff2 && !c.halted);
    assert_eq!((c.bc, c.ix), (0x1234, 0x5678));
    // the instruction cut short starts over: a fresh fetch at 0
    assert_eq!(step(&mut c, &mut bus), (7, 0));
}

#[test]
fn prefixes_fetch_a_second_opcode_counting_r_twice() {
    // CB 00, RLC B: two M1 cycles, one retirement at the prefix's address
    let mut bus = TestBus::new(&[0xCB, 0x00]);
    let mut c = cpu();
    c.bc = 0x8000;
    for _ in 0..7 {
        assert_eq!(c.tick(&mut bus), Tick::Busy);
    }
    // the second M1 is the CB prefix's program; the CB table's comes after it
    assert_eq!(c.program_name(), "opcode CB");
    assert_eq!(c.tick(&mut bus), Tick::Retired { pc: 0 });
    assert_eq!(c.r, 2);
    assert_eq!(c.pc, 2);
    assert_eq!(c.bc, 0x0100);
}

#[test]
fn state_json_has_the_registers() {
    let mut bus = TestBus::new(&[0x3E, 0x42]);
    let mut c = cpu();
    step(&mut c, &mut bus);
    let s = c.state_json();
    for f in [r#""af":"42FF""#, r#""pc":"0002""#, r#""sp":"FFFF""#, r#""iff1":false"#, r#""halted":false"#] {
        assert!(s.contains(f), "{f} in {s}");
    }
}

// ---- Task 2: the unprefixed instructions ----

/// Runs one instruction from address 0 after `setup`: the Z80, its bus and the T-states taken.
fn run(code: &[u8], setup: impl FnOnce(&mut Z80, &mut TestBus)) -> (Z80, TestBus, u32) {
    let mut bus = TestBus::new(code);
    let mut c = cpu();
    setup(&mut c, &mut bus);
    let (t, _) = step(&mut c, &mut bus);
    (c, bus, t)
}

/// Runs `n` instructions, returning the T-states of the last.
fn run_n(code: &[u8], n: usize, setup: impl FnOnce(&mut Z80, &mut TestBus)) -> (Z80, TestBus, u32) {
    let mut bus = TestBus::new(code);
    let mut c = cpu();
    setup(&mut c, &mut bus);
    let mut t = 0;
    for _ in 0..n {
        t = step(&mut c, &mut bus).0;
    }
    (c, bus, t)
}

#[test]
fn alu_with_a_gives_the_documented_results_flags_and_timing() {
    // (code, A, B, F in, A out, F out, T)
    #[rustfmt::skip]
    let cases: &[(&[u8], u8, u8, u8, u8, u8, u32)] = &[
        (&[0x80], 0x7F, 0x01, 0x00, 0x80, 0x94, 4),       // ADD A,B: S H P/V
        (&[0x80], 0xFF, 0x01, 0x00, 0x00, 0x51, 4),       // ADD: Z H C
        (&[0x88], 0x01, 0x01, 0x01, 0x03, 0x00, 4),       // ADC A,B with carry
        (&[0x88], 0xFF, 0x00, 0x01, 0x00, 0x51, 4),       // ADC wraps
        (&[0x90], 0x00, 0x01, 0x00, 0xFF, 0xBB, 4),       // SUB B: S Y H X N C
        (&[0x90], 0x80, 0x01, 0x00, 0x7F, 0x3E, 4),       // SUB: overflow, H, N
        (&[0x98], 0x00, 0x00, 0x01, 0xFF, 0xBB, 4),       // SBC A,B with carry
        (&[0xA0], 0xF0, 0x0F, 0x01, 0x00, 0x54, 4),       // AND B: Z H P/V, C cleared
        (&[0xA8], 0xFF, 0xFF, 0xFF, 0x00, 0x44, 4),       // XOR B: Z P/V
        (&[0xB0], 0x81, 0x01, 0x01, 0x81, 0x84, 4),       // OR B: S, parity of $81 even
        (&[0xB8], 0x10, 0x28, 0x00, 0x10, 0xBB, 4),       // CP B: Y and X from the operand
        (&[0xB8], 0x40, 0x40, 0x00, 0x40, 0x42, 4),       // CP equal: Z N
        (&[0xFE, 0x28], 0x10, 0x00, 0x00, 0x10, 0xBB, 7), // CP n
        (&[0xC6, 0x01], 0x7F, 0x00, 0x00, 0x80, 0x94, 7), // ADD A,n
        (&[0xD6, 0x01], 0x00, 0x00, 0x00, 0xFF, 0xBB, 7), // SUB n
    ];
    for &(code, a, b, f, a_out, f_out, t_out) in cases {
        let (c, _, t) = run(code, |c, _| {
            c.af = (a as u16) << 8 | f as u16;
            c.bc = (b as u16) << 8 | b as u16;
        });
        assert_eq!((c.a(), c.f(), t), (a_out, f_out, t_out), "{code:02X?} A={a:02X} B={b:02X} F={f:02X}");
    }
    // ADD A,(HL): 7 T and no MEMPTR change
    let (c, _, t) = run(&[0x86], |c, bus| {
        c.af = 0x1000;
        c.hl = 0x4000;
        c.memptr = 0x1234;
        bus.mem[0x4000] = 0x22;
    });
    assert_eq!((c.a(), t, c.memptr), (0x32, 7, 0x1234));
}

#[test]
fn daa_after_add_and_after_sub() {
    // LD A,$15; ADD A,$27; DAA
    let (c, _, t) = run_n(&[0x3E, 0x15, 0xC6, 0x27, 0x27], 3, |_, _| {});
    assert_eq!((c.a(), c.f(), t), (0x42, H | P, 4));
    // $99 + 1 = $9A -> $00 with carry
    let (c, ..) = run_n(&[0x3E, 0x99, 0xC6, 0x01, 0x27], 3, |_, _| {});
    assert_eq!((c.a(), c.f()), (0x00, Z | P | H | C));
    // LD A,$42; SUB $27; DAA -> $15 (N stays)
    let (c, ..) = run_n(&[0x3E, 0x42, 0xD6, 0x27, 0x27], 3, |_, _| {});
    assert_eq!((c.a(), c.f()), (0x15, N));
}

#[test]
fn inc_and_dec_8_keep_carry_and_set_overflow_and_half_carry() {
    let (c, _, t) = run(&[0x3C], |c, _| c.af = 0x7F01); // INC A
    assert_eq!((c.a(), c.f(), t), (0x80, S | H | P | C, 4));
    let (c, ..) = run(&[0x3D], |c, _| c.af = 0x8000); // DEC A
    assert_eq!((c.a(), c.f()), (0x7F, Y | H | X | P | N));
    let (c, _, t) = run(&[0x04], |c, _| {
        c.bc = 0xFF00;
        c.af = 0;
    }); // INC B
    assert_eq!((c.bc, c.f(), t), (0x0000, Z | H, 4));
    // INC (HL): 11 T
    let (c, bus, t) = run(&[0x34], |c, bus| {
        c.af = 0;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x0F;
    });
    assert_eq!((bus.mem[0x4000], c.f(), t), (0x10, H, 11));
    let (c, bus, t) = run(&[0x35], |c, bus| {
        c.af = 0;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x01;
    });
    assert_eq!((bus.mem[0x4000], c.f(), t), (0x00, Z | N, 11));
}

#[test]
fn sixteen_bit_arithmetic() {
    let (c, _, t) = run(&[0x03], |c, _| c.bc = 0xFFFF); // INC BC: no flags
    assert_eq!((c.bc, c.f(), t), (0, 0xFF, 6));
    let (c, _, t) = run(&[0x3B], |c, _| c.sp = 0); // DEC SP
    assert_eq!((c.sp, t), (0xFFFF, 6));
    // ADD HL,BC: H from bit 11, S Z P/V kept, Y X from the high byte
    let (c, _, t) = run(&[0x09], |c, _| {
        c.hl = 0x0FFF;
        c.bc = 0x0001;
        c.af = 0x00C4;
    });
    assert_eq!((c.hl, c.f(), c.memptr, t), (0x1000, S | Z | P | H, 0x1000, 11));
    let (c, ..) = run(&[0x29], |c, _| {
        c.hl = 0x8800;
        c.af = 0;
    });
    assert_eq!((c.hl, c.f()), (0x1000, H | C));
    let (c, ..) = run(&[0x19], |c, _| {
        c.hl = 0x2800;
        c.de = 0x0800;
        c.af = 0;
    });
    assert_eq!((c.hl, c.f()), (0x3000, Y | H));
}

#[test]
fn accumulator_rotates_and_flag_instructions() {
    let (c, _, t) = run(&[0x07], |c, _| c.af = 0x85C4); // RLCA
    assert_eq!((c.a(), c.f(), t), (0x0B, S | Z | P | X | C, 4));
    let (c, ..) = run(&[0x0F], |c, _| c.af = 0x0100); // RRCA
    assert_eq!((c.a(), c.f()), (0x80, C));
    let (c, ..) = run(&[0x17], |c, _| c.af = 0x8001); // RLA
    assert_eq!((c.a(), c.f()), (0x01, C));
    let (c, ..) = run(&[0x1F], |c, _| c.af = 0x0101); // RRA
    assert_eq!((c.a(), c.f()), (0x80, C));
    let (c, ..) = run(&[0x2F], |c, _| c.af = 0x0AC1); // CPL: H N, Y X from A
    assert_eq!((c.a(), c.f()), (0xF5, 0xF3));
}

#[test]
fn scf_and_ccf_take_y_and_x_from_a() {
    let (c, _, t) = run(&[0x37], |c, _| c.af = 0x28C6); // SCF clears H and N
    assert_eq!((c.f(), t), (S | Z | P | C | Y | X, 4));
    let (c, ..) = run(&[0x3F], |c, _| c.af = 0x0001); // CCF: H gets the old carry
    assert_eq!(c.f(), H);
    let (c, ..) = run(&[0x3F], |c, _| c.af = 0x2800); // CCF
    assert_eq!(c.f(), Y | X | C);
}

#[test]
fn loads_8_bit_with_their_timing_and_memptr() {
    let (c, _, t) = run(&[0x41], |c, _| c.bc = 0x1234); // LD B,C
    assert_eq!((c.bc, t), (0x3434, 4));
    let (c, _, t) = run(&[0x78], |c, _| c.bc = 0x5500); // LD A,B
    assert_eq!((c.a(), t), (0x55, 4));
    let (c, _, t) = run(&[0x06, 0x99], |_, _| {}); // LD B,n
    assert_eq!((c.bc >> 8, t), (0x99, 7));
    let (c, _, t) = run(&[0x7E], |c, bus| {
        // LD A,(HL)
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x5A;
    });
    assert_eq!((c.a(), t), (0x5A, 7));
    let (_, bus, t) = run(&[0x77], |c, _| {
        // LD (HL),A
        c.hl = 0x4000;
        c.af = 0x6600;
    });
    assert_eq!((bus.mem[0x4000], t), (0x66, 7));
    let (_, bus, t) = run(&[0x36, 0x77], |c, _| c.hl = 0x4000); // LD (HL),n
    assert_eq!((bus.mem[0x4000], t), (0x77, 10));
    // LD (BC),A: MEMPTR = A << 8 | (BC + 1) & $FF
    let (c, bus, t) = run(&[0x02], |c, _| {
        c.bc = 0x40FF;
        c.af = 0x1200;
    });
    assert_eq!((bus.mem[0x40FF], c.memptr, t), (0x12, 0x1200, 7));
    let (c, bus, t) = run(&[0x12], |c, _| {
        c.de = 0x4010;
        c.af = 0x3400;
    });
    assert_eq!((bus.mem[0x4010], c.memptr, t), (0x34, 0x3411, 7));
    // LD A,(BC): MEMPTR = BC + 1
    let (c, _, t) = run(&[0x0A], |c, bus| {
        c.bc = 0x4000;
        bus.mem[0x4000] = 0x77;
    });
    assert_eq!((c.a(), c.memptr, t), (0x77, 0x4001, 7));
    let (c, _, t) = run(&[0x1A], |c, bus| {
        c.de = 0x4000;
        bus.mem[0x4000] = 0x78;
    });
    assert_eq!((c.a(), c.memptr, t), (0x78, 0x4001, 7));
    // LD A,(nn)
    let (c, _, t) = run(&[0x3A, 0x00, 0x40], |_, bus| bus.mem[0x4000] = 0x9C);
    assert_eq!((c.a(), c.memptr, t), (0x9C, 0x4001, 13));
}

#[test]
fn loads_16_bit_with_their_timing_and_memptr() {
    for (op, which) in [(0x01u8, 0), (0x11, 1), (0x21, 2), (0x31, 3)] {
        let (c, _, t) = run(&[op, 0x34, 0x12], |_, _| {});
        let v = [c.bc, c.de, c.hl, c.sp][which];
        assert_eq!((v, t), (0x1234, 10), "{op:02X}");
    }
    let (_, bus, t) = run(&[0x22, 0x00, 0x40], |c, _| c.hl = 0xBEEF); // LD (nn),HL
    assert_eq!((bus.mem[0x4000], bus.mem[0x4001], t), (0xEF, 0xBE, 16));
    let (c, _, t) = run(&[0x2A, 0x00, 0x40], |_, bus| {
        // LD HL,(nn)
        bus.mem[0x4000] = 0xCD;
        bus.mem[0x4001] = 0xAB;
    });
    assert_eq!((c.hl, c.memptr, t), (0xABCD, 0x4001, 16));
    let (c, _, t) = run(&[0xF9], |c, _| c.hl = 0x1234); // LD SP,HL
    assert_eq!((c.sp, t), (0x1234, 6));
    let (c, _, t) = run(&[0xE9], |c, _| {
        // JP (HL)
        c.hl = 0x1234;
        c.memptr = 0x4321;
    });
    assert_eq!((c.pc, c.memptr, t), (0x1234, 0x4321, 4));
}

#[test]
fn exchanges() {
    let (c, _, t) = run(&[0x08], |c, _| {
        c.af = 0x1122;
        c.af2 = 0x3344;
    });
    assert_eq!((c.af, c.af2, t), (0x3344, 0x1122, 4));
    let (c, _, t) = run(&[0xD9], |c, _| {
        c.bc = 1;
        c.de = 2;
        c.hl = 3;
        c.bc2 = 4;
        c.de2 = 5;
        c.hl2 = 6;
    });
    assert_eq!(((c.bc, c.de, c.hl, c.bc2, c.de2, c.hl2), t), ((4, 5, 6, 1, 2, 3), 4));
    let (c, _, t) = run(&[0xEB], |c, _| {
        c.de = 0x1111;
        c.hl = 0x2222;
    });
    assert_eq!((c.de, c.hl, t), (0x2222, 0x1111, 4));
    // EX (SP),HL: 19 T, MEMPTR = the new HL
    let (c, bus, t) = run(&[0xE3], |c, bus| {
        c.sp = 0x8000;
        c.hl = 0x1234;
        bus.mem[0x8000] = 0xCD;
        bus.mem[0x8001] = 0xAB;
    });
    assert_eq!((c.hl, c.memptr, c.sp, t), (0xABCD, 0xABCD, 0x8000, 19));
    assert_eq!((bus.mem[0x8000], bus.mem[0x8001]), (0x34, 0x12));
}

#[test]
fn jumps_calls_returns_and_restarts() {
    // JP cc,nn: 10 T taken or not, MEMPTR = nn either way
    let (c, _, t) = run(&[0xC2, 0x00, 0x40], |c, _| c.af = Z as u16); // JP NZ, not taken
    assert_eq!((c.pc, c.memptr, t), (3, 0x4000, 10));
    let (c, _, t) = run(&[0xC2, 0x00, 0x40], |c, _| c.af = 0);
    assert_eq!((c.pc, c.memptr, t), (0x4000, 0x4000, 10));
    let (c, ..) = run(&[0xFA, 0x00, 0x40], |c, _| c.af = S as u16); // JP M
    assert_eq!(c.pc, 0x4000);
    // CALL nn: 17 T, pushes the return address, MEMPTR = nn
    let (c, bus, t) = run(&[0xCD, 0x00, 0x40], |c, _| c.sp = 0x8000);
    assert_eq!((c.pc, c.sp, c.memptr, t), (0x4000, 0x7FFE, 0x4000, 17));
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0x00, 0x03));
    // CALL cc,nn: 17 T taken, 10 T not
    let (c, _, t) = run(&[0xC4, 0x00, 0x40], |c, _| {
        c.sp = 0x8000;
        c.af = 0;
    }); // CALL NZ
    assert_eq!((c.pc, c.sp, t), (0x4000, 0x7FFE, 17));
    let (c, bus, t) = run(&[0xCC, 0x00, 0x40], |c, _| {
        c.sp = 0x8000;
        c.af = 0;
    }); // CALL Z, not taken
    assert_eq!((c.pc, c.sp, c.memptr, t), (3, 0x8000, 0x4000, 10));
    assert!(bus.log.iter().all(|s| !matches!(s, Seen::Write(..))));
    // RET: 10 T, MEMPTR = the address
    let (c, _, t) = run(&[0xC9], |c, bus| {
        c.sp = 0x8000;
        bus.mem[0x8000] = 0x34;
        bus.mem[0x8001] = 0x12;
    });
    assert_eq!((c.pc, c.sp, c.memptr, t), (0x1234, 0x8002, 0x1234, 10));
    // RET cc: 11 T taken, 5 T not
    let (c, _, t) = run(&[0xC0], |c, bus| {
        c.af = 0;
        c.sp = 0x8000;
        bus.mem[0x8000] = 0x34;
        bus.mem[0x8001] = 0x12;
    });
    assert_eq!((c.pc, c.sp, t), (0x1234, 0x8002, 11));
    let (c, _, t) = run(&[0xC8], |c, _| {
        c.af = 0;
        c.sp = 0x8000;
    });
    assert_eq!((c.pc, c.sp, t), (1, 0x8000, 5));
    // RST $28: 11 T
    let (c, bus, t) = run(&[0xEF], |c, _| c.sp = 0x8000);
    assert_eq!((c.pc, c.memptr, c.sp, t), (0x28, 0x28, 0x7FFE, 11));
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0x00, 0x01));
}

#[test]
fn relative_jumps_and_djnz() {
    let (c, _, t) = run(&[0x18, 0xFE], |_, _| {}); // JR $ (to itself)
    assert_eq!((c.pc, c.memptr, t), (0, 0, 12));
    let (c, _, t) = run(&[0x18, 0x05], |_, _| {});
    assert_eq!((c.pc, c.memptr, t), (7, 7, 12));
    // JR NZ / Z / NC / C
    for (op, flags, taken) in [
        (0x20, 0, true),
        (0x20, Z, false),
        (0x28, Z, true),
        (0x28, 0, false),
        (0x30, 0, true),
        (0x30, C, false),
        (0x38, C, true),
        (0x38, 0, false),
    ] {
        let (c, _, t) = run(&[op, 0x10], |c, _| c.af = flags as u16);
        assert_eq!((c.pc, t), if taken { (0x12, 12) } else { (2, 7) }, "{op:02X} F={flags:02X}");
    }
    // DJNZ: 13 T taken (MEMPTR = target), 8 T when B reaches 0
    let (c, _, t) = run(&[0x10, 0xFE], |c, _| c.bc = 0x0200);
    assert_eq!((c.bc, c.pc, c.memptr, t), (0x0100, 0, 0, 13));
    let (c, _, t) = run(&[0x10, 0xFE], |c, _| {
        c.bc = 0x0105;
        c.memptr = 0x7777;
    });
    assert_eq!((c.bc, c.pc, c.memptr, t), (0x0005, 2, 0x7777, 8));
    let (c, _, t) = run(&[0x10, 0x00], |c, _| c.bc = 0x0000); // B wraps to $FF: taken
    assert_eq!((c.bc >> 8, t), (0xFF, 13));
}

#[test]
fn push_and_pop() {
    let (c, bus, t) = run(&[0xC5], |c, _| {
        c.sp = 0x8000;
        c.bc = 0x1234;
    });
    assert_eq!((c.sp, bus.mem[0x7FFF], bus.mem[0x7FFE], t), (0x7FFE, 0x12, 0x34, 11));
    let (_, bus, _) = run(&[0xF5], |c, _| {
        c.sp = 0x8000;
        c.af = 0xAB45;
    });
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0xAB, 0x45));
    let (c, _, t) = run(&[0xF1], |c, bus| {
        c.sp = 0x8000;
        bus.mem[0x8000] = 0x45;
        bus.mem[0x8001] = 0xAB;
    });
    assert_eq!((c.af, c.sp, t), (0xAB45, 0x8002, 10));
    let (c, _, t) = run(&[0xE1], |c, bus| {
        c.sp = 0xFFFF;
        bus.mem[0xFFFF] = 0x11;
        bus.mem[0] = 0xE1; // the high byte wraps to address 0
    });
    assert_eq!((c.hl, c.sp, t), (0xE111, 0x0001, 10));
}

#[test]
fn di_and_ei_set_the_flip_flops() {
    let (c, _, t) = run(&[0xFB], |_, _| {});
    assert_eq!((c.iff1, c.iff2, t), (true, true, 4));
    let (c, _, t) = run(&[0xF3], |c, _| {
        c.iff1 = true;
        c.iff2 = true;
    });
    assert_eq!((c.iff1, c.iff2, t), (false, false, 4));
}

/// An unprefixed opcode's T-states from the Zilog manual's tables, with B = 2 for DJNZ.
fn main_t(op: u8, f: u8) -> u32 {
    let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
    let cc = |cc: u8| match cc {
        0 => f & Z == 0,
        1 => f & Z != 0,
        2 => f & C == 0,
        3 => f & C != 0,
        4 => f & P == 0,
        5 => f & P != 0,
        6 => f & S == 0,
        _ => f & S != 0,
    };
    match (x, z) {
        (0, 0) => match y {
            0 | 1 => 4,
            2 => 13, // B is 2 in this test
            3 => 12,
            _ => {
                if cc(y - 4) {
                    12
                } else {
                    7
                }
            }
        },
        (0, 1) => {
            if y & 1 == 0 {
                10
            } else {
                11
            }
        }
        (0, 2) => match y {
            0..=3 => 7,
            4 | 5 => 16,
            _ => 13,
        },
        (0, 3) => 6,
        (0, 4 | 5) => {
            if y == 6 {
                11
            } else {
                4
            }
        }
        (0, 6) => {
            if y == 6 {
                10
            } else {
                7
            }
        }
        (0, _) => 4,
        (1, _) => {
            if op == 0x76 {
                4
            } else if y == 6 || z == 6 {
                7
            } else {
                4
            }
        }
        (2, 6) => 7,
        (2, _) => 4,
        (3, 0) => {
            if cc(y) {
                11
            } else {
                5
            }
        }
        (3, 1) => [10, 10, 10, 4, 10, 4, 10, 6][y as usize],
        (3, 2) => 10,
        (3, 3) => [10, 4, 11, 11, 19, 4, 4, 4][y as usize],
        (3, 4) => {
            if cc(y) {
                17
            } else {
                10
            }
        }
        (3, 5) => {
            if y & 1 == 0 {
                11
            } else {
                17
            }
        }
        (3, 6) => 7,
        _ => 11,
    }
}

#[test]
fn every_unprefixed_opcode_has_its_documented_timing() {
    for op in 0..=255u8 {
        if [0xCB, 0xDD, 0xED, 0xFD].contains(&op) {
            continue;
        }
        for f in [0x00u8, 0xFF] {
            let (_, _, t) = run(&[op, 0x00, 0x50], |c, _| {
                c.af = f as u16;
                c.bc = 0x0200;
                c.hl = 0x4000;
                c.sp = 0x8000;
            });
            assert_eq!(t, main_t(op, f), "opcode {op:02X} with F={f:02X}");
        }
    }
}

#[test]
fn save_and_restore_mid_instruction_replays_identically() {
    // CALL nn, EX (SP),HL, PUSH, LD (nn),HL, DJNZ, RET, RET Z (taken and not), JR Z (taken and
    // not): stop at every T-state, save, run on
    for (code, flags) in [
        (&[0xCD, 0x00, 0x40][..], 0),
        (&[0xE3], 0),
        (&[0xC5], 0),
        (&[0x22, 0x00, 0x40], 0),
        (&[0x10, 0xFE], 0),
        (&[0xC9], 0),
        (&[0xC8], Z),
        (&[0xC8], 0),
        (&[0x28, 0x10], Z),
        (&[0x28, 0x10], 0),
    ] {
        let mut bus = TestBus::new(code);
        let mut base = cpu();
        base.af = flags as u16;
        base.sp = 0x8000;
        base.hl = 0x1234;
        base.bc = 0x0200;
        bus.mem[0x8000] = 0x78;
        bus.mem[0x8001] = 0x56;
        let mut total = 0;
        {
            let (mut c, mut b) = (base.clone(), bus.clone());
            total += step(&mut c, &mut b).0;
        }
        for cut in 0..total {
            let (mut c, mut b) = (base.clone(), bus.clone());
            for _ in 0..cut {
                c.tick(&mut b);
            }
            let snap = saved(&c);
            let mut d = cpu();
            d.restore(&mut Reader::new(&snap));
            let mut b2 = b.clone();
            for _ in 0..(total - cut) {
                c.tick(&mut b);
                d.tick(&mut b2);
            }
            assert_eq!(saved(&c), saved(&d), "{code:02X?} cut at {cut}");
            assert_eq!(b.mem, b2.mem);
        }
    }
}

// ---- Task 2 review: more MEMPTR, DAA ----

#[test]
fn memptr_after_immediate_io_absolute_stores_and_relative_jumps() {
    // IN A,(n): MEMPTR = (A << 8 | n) + 1, a carry into the high byte included
    let (c, bus, _) = run(&[0xDB, 0xFF], |c, _| c.af = 0x1200);
    assert_eq!((bus.log.last(), c.memptr), (Some(&Seen::IoRead(0x12FF)), 0x1300));
    // OUT (n),A: MEMPTR = A << 8 | (n + 1) & $FF
    let (c, bus, _) = run(&[0xD3, 0x34], |c, _| c.af = 0x1200);
    assert_eq!((bus.log.last(), c.memptr), (Some(&Seen::IoWrite(0x1234, 0x12)), 0x1235));
    // LD (nn),A
    let (c, ..) = run(&[0x32, 0x00, 0x40], |c, _| c.af = 0x5600);
    assert_eq!(c.memptr, 0x5601);
    // LD (nn),HL: MEMPTR = nn + 1
    let (c, ..) = run(&[0x22, 0xFF, 0x40], |c, _| c.hl = 0x1234);
    assert_eq!(c.memptr, 0x4100);
    // JR: the target; JR cc not taken leaves MEMPTR alone
    let (c, ..) = run(&[0x18, 0x10], |c, _| c.memptr = 0x7777);
    assert_eq!(c.memptr, 0x12);
    let (c, ..) = run(&[0x20, 0x10], |c, _| {
        c.af = 0;
        c.memptr = 0x7777;
    });
    assert_eq!(c.memptr, 0x12);
    let (c, ..) = run(&[0x20, 0x10], |c, _| {
        c.af = Z as u16;
        c.memptr = 0x7777;
    });
    assert_eq!(c.memptr, 0x7777);
}

#[test]
fn daa_matches_the_documented_tables_for_every_input() {
    // The Undocumented Z80 Documented, section 4.7: the correction from C, H and the nibbles, the
    // new C from C and the nibbles, the new H from N, H and the low nibble
    for a in 0..=255u8 {
        for fin in 0..8u8 {
            let f = (if fin & 1 != 0 { C } else { 0 })
                | (if fin & 2 != 0 { H } else { 0 })
                | (if fin & 4 != 0 { N } else { 0 });
            let (hi, lo, cy, hc, sub) = (a >> 4, a & 0x0F, f & C != 0, f & H != 0, f & N != 0);
            let diff = match (cy, hi, hc, lo) {
                (false, 0..=9, false, 0..=9) => 0x00,
                (false, 0..=9, true, 0..=9) => 0x06,
                (false, 0..=8, _, 0x0A..=0x0F) => 0x06,
                (false, 0x0A..=0x0F, false, 0..=9) => 0x60,
                (true, _, false, 0..=9) => 0x60,
                _ => 0x66,
            };
            let c_out = cy || matches!((hi, lo), (9..=15, 0x0A..=0x0F) | (0x0A..=0x0F, 0..=9));
            let h_out = if sub { hc && lo <= 5 } else { lo >= 0x0A };
            let r = if sub { a.wrapping_sub(diff) } else { a.wrapping_add(diff) };
            let mut want = (r & (S | Y | X)) | if r == 0 { Z } else { 0 };
            want |= if r.count_ones() % 2 == 0 { P } else { 0 };
            want |= (f & N) | if c_out { C } else { 0 } | if h_out { H } else { 0 };
            assert_eq!(exec::daa(a, f), (r, want), "DAA A={a:02X} F={f:02X}");
        }
    }
    // and through the core: 4 T
    let (c, _, t) = run(&[0x27], |c, _| c.af = 0x9A00 | (N | H) as u16);
    assert_eq!(((c.a(), c.f()), t), (exec::daa(0x9A, N | H), 4));
}

// ---- Task 3: the prefixed instructions, the block instructions, interrupts ----

#[test]
fn cb_rotates_shifts_and_bit_operations_on_registers() {
    // (opcode, register value, F in, value out, F out); the register is the opcode's bits 2-0
    #[rustfmt::skip]
    let cases: &[(u8, u8, u8, u8, u8)] = &[
        (0x00, 0x85, 0x00, 0x0B, X | C),             // RLC B
        (0x0F, 0x01, 0x00, 0x80, S | C),             // RRC A
        (0x11, 0x80, C, 0x01, C),                    // RL C: the carry goes in
        (0x1A, 0x01, 0x00, 0x00, Z | P | C),         // RR D
        (0x23, 0x81, 0x00, 0x02, C),                 // SLA E
        (0x2C, 0x81, 0x00, 0xC0, S | P | C),         // SRA H: bit 7 stays
        (0x35, 0x80, 0x00, 0x01, C),                 // SLL L: a 1 goes in
        (0x3F, 0x01, 0xFF, 0x00, Z | P | C),         // SRL A: H and N clear
        (0x7F, 0x80, 0x00, 0x80, S | H),             // BIT 7,A set: S
        (0x7F, 0x80, C, 0x80, S | H | C),            // BIT keeps C
        (0x40, 0x28, 0x00, 0x28, Z | P | H | Y | X), // BIT 0,B clear: Y X from the register
        (0x87, 0xFF, 0x00, 0xFE, 0x00),              // RES 0,A: flags untouched
        (0xF8, 0x00, 0xD7, 0x80, 0xD7),              // SET 7,B
    ];
    for &(op, v, f, out, f_out) in cases {
        let r = op & 7;
        let (c, _, t) = run(&[0xCB, op], |c, _| {
            c.bc = 0;
            c.de = 0;
            c.hl = 0;
            c.af = f as u16;
            c.set_reg8(r, v);
        });
        assert_eq!((c.reg8(r), c.f(), t, c.r), (out, f_out, 8, 2), "CB {op:02X} on {v:02X} with F={f:02X}");
    }
}

#[test]
fn cb_memory_forms_take_bits_5_and_3_of_bit_from_memptr() {
    // BIT 3,(HL): 12 T, Y and X from MEMPTR's high byte, which stays
    let (c, _, t) = run(&[0xCB, 0x5E], |c, bus| {
        c.af = 0;
        c.hl = 0x4000;
        c.memptr = 0x2800;
        bus.mem[0x4000] = 0x08;
    });
    assert_eq!((c.f(), c.memptr, t), (H | Y | X, 0x2800, 12));
    let (c, ..) = run(&[0xCB, 0x46], |c, bus| {
        c.af = 0;
        c.hl = 0x4000;
        c.memptr = 0x0000;
        bus.mem[0x4000] = 0xFE;
    });
    assert_eq!(c.f(), Z | P | H);
    // RLC (HL), RES 0,(HL), SET 7,(HL): 15 T
    let (c, bus, t) = run(&[0xCB, 0x06], |c, bus| {
        c.af = 0;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x80;
    });
    assert_eq!((bus.mem[0x4000], c.f(), t), (0x01, C, 15));
    let (_, bus, t) = run(&[0xCB, 0x86], |c, bus| {
        c.hl = 0x4000;
        bus.mem[0x4000] = 0xFF;
    });
    assert_eq!((bus.mem[0x4000], t), (0xFE, 15));
    let (_, bus, _) = run(&[0xCB, 0xFE], |c, _| c.hl = 0x4000);
    assert_eq!(bus.mem[0x4000], 0x80);
}

#[test]
fn ed_io_through_c() {
    // IN B,(C): 12 T, the port is BC, MEMPTR = BC + 1, flags from the byte, C kept
    let (c, bus, t) = run(&[0xED, 0x40], |c, bus| {
        c.bc = 0x1234;
        c.af = C as u16;
        bus.io_value = 0x80;
    });
    assert_eq!((c.bc >> 8, c.f(), c.memptr, t), (0x80, S | C, 0x1235, 12));
    assert_eq!(bus.log.last(), Some(&Seen::IoRead(0x1234)));
    // IN (C): only the flags
    let (c, ..) = run(&[0xED, 0x70], |c, _| {
        c.bc = 0x1234;
        c.hl = 0x5555;
        c.af = 0x7700;
    });
    assert_eq!((c.f(), c.a(), c.hl), (Z | P, 0x77, 0x5555));
    // OUT (C),A and OUT (C),0
    let (c, bus, t) = run(&[0xED, 0x79], |c, _| {
        c.bc = 0x1234;
        c.af = 0x5600;
    });
    assert_eq!((bus.log.last(), c.memptr, t), (Some(&Seen::IoWrite(0x1234, 0x56)), 0x1235, 12));
    let (_, bus, _) = run(&[0xED, 0x71], |c, _| c.bc = 0x1234);
    assert_eq!(bus.log.last(), Some(&Seen::IoWrite(0x1234, 0x00)));
    // IN L,(C) is the real L even after a DD prefix (ED ignores it)
    let (c, _, t) = run(&[0xDD, 0xED, 0x68], |c, bus| {
        c.bc = 0x0001;
        c.ix = 0x1111;
        c.hl = 0;
        bus.io_value = 0x42;
    });
    assert_eq!((c.hl, c.ix, t, c.r), (0x0042, 0x1111, 16, 3));
}

#[test]
fn ed_16_bit_arithmetic_and_loads() {
    // (opcode, HL, rr, F in, HL out, F out)
    #[rustfmt::skip]
    let cases: &[(u8, u16, u16, u8, u16, u8)] = &[
        (0x52, 0x1000, 0x0001, C, 0x0FFE, H | X | N),                // SBC HL,DE
        (0x62, 0x1234, 0x1234, 0, 0x0000, Z | N),                    // SBC HL,HL
        (0x42, 0x8000, 0x0001, 0, 0x7FFF, Y | H | X | P | N),        // SBC HL,BC: overflow
        (0x42, 0x0000, 0x0001, 0, 0xFFFF, S | Y | H | X | N | C),    // a borrow
        (0x4A, 0x7FFF, 0x0000, C, 0x8000, S | H | P),                // ADC HL,BC: overflow
        (0x6A, 0x8000, 0x8000, 0, 0x0000, Z | P | C),                // ADC HL,HL
    ];
    for &(op, hl, rr, f, hl_out, f_out) in cases {
        let (c, _, t) = run(&[0xED, op], |c, _| {
            c.hl = hl;
            c.bc = rr;
            c.de = rr;
            c.af = f as u16;
        });
        assert_eq!((c.hl, c.f(), c.memptr, t), (hl_out, f_out, hl.wrapping_add(1), 15), "ED {op:02X}");
    }
    // LD (nn),rr and LD rr,(nn): 20 T, MEMPTR = nn + 1
    let (c, bus, t) = run(&[0xED, 0x43, 0x00, 0x40], |c, _| c.bc = 0xBEEF);
    assert_eq!((bus.mem[0x4000], bus.mem[0x4001], c.memptr, t), (0xEF, 0xBE, 0x4001, 20));
    let (_, bus, _) = run(&[0xED, 0x73, 0x00, 0x40], |c, _| c.sp = 0x1234);
    assert_eq!((bus.mem[0x4000], bus.mem[0x4001]), (0x34, 0x12));
    let (c, _, t) = run(&[0xED, 0x5B, 0x00, 0x40], |_, bus| {
        bus.mem[0x4000] = 0xCD;
        bus.mem[0x4001] = 0xAB;
    });
    assert_eq!((c.de, c.memptr, t), (0xABCD, 0x4001, 20));
    let (c, ..) = run(&[0xED, 0x6B, 0x00, 0x40], |_, bus| bus.mem[0x4001] = 0x12);
    assert_eq!(c.hl, 0x1200);
}

#[test]
fn ed_neg_retn_reti_im_and_the_i_and_r_loads() {
    // NEG and mirrors: 8 T
    for (op, a, a_out, f_out) in
        [(0x44, 0x01, 0xFF, S | Y | H | X | N | C), (0x4C, 0x80, 0x80, S | P | N | C), (0x7C, 0x00, 0x00, Z | N)]
    {
        let (c, _, t) = run(&[0xED, op], |c, _| c.af = (a as u16) << 8);
        assert_eq!((c.a(), c.f(), t), (a_out, f_out, 8), "ED {op:02X} A={a:02X}");
    }
    // RETN, RETI and mirrors: 14 T, IFF1 <- IFF2
    for op in [0x45, 0x4D, 0x55, 0x5D, 0x65, 0x6D, 0x75, 0x7D] {
        let (c, _, t) = run(&[0xED, op], |c, bus| {
            c.sp = 0x8000;
            c.iff1 = false;
            c.iff2 = true;
            bus.mem[0x8000] = 0x34;
            bus.mem[0x8001] = 0x12;
        });
        assert_eq!((c.pc, c.sp, c.memptr, c.iff1, c.iff2, t), (0x1234, 0x8002, 0x1234, true, true, 14), "ED {op:02X}");
    }
    // IM and mirrors: 8 T
    for (op, mode) in [(0x46, 0), (0x4E, 0), (0x56, 1), (0x5E, 2), (0x66, 0), (0x6E, 0), (0x76, 1), (0x7E, 2)] {
        let (c, _, t) = run(&[0xED, op], |c, _| c.im = 3);
        assert_eq!((c.im, t), (mode, 8), "ED {op:02X}");
    }
    // LD I,A and LD R,A: 9 T; R takes A after both refreshes
    let (c, _, t) = run(&[0xED, 0x47], |c, _| c.af = 0x8500);
    assert_eq!((c.i, t), (0x85, 9));
    let (c, _, t) = run(&[0xED, 0x4F], |c, _| c.af = 0x8500);
    assert_eq!((c.r, t), (0x85, 9));
    // LD A,I: P/V = IFF2, C kept
    let (c, _, t) = run(&[0xED, 0x57], |c, _| {
        c.i = 0x80;
        c.iff2 = true;
        c.af = C as u16;
    });
    assert_eq!((c.a(), c.f(), t), (0x80, S | P | C, 9));
    let (c, ..) = run(&[0xED, 0x57], |c, _| c.af = 0xFFFF);
    assert_eq!((c.a(), c.f()), (0x00, Z | C));
    // LD A,R: R after the two refreshes
    let (c, ..) = run(&[0xED, 0x5F], |c, _| {
        c.r = 0x10;
        c.af = 0;
    });
    assert_eq!((c.a(), c.f()), (0x12, 0));
}

#[test]
fn ed_rrd_rld_and_undefined_opcodes() {
    // RRD: 18 T, MEMPTR = HL + 1
    let (c, bus, t) = run(&[0xED, 0x67], |c, bus| {
        c.af = 0x8400 | C as u16;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x20;
    });
    assert_eq!((c.a(), bus.mem[0x4000], c.f(), c.memptr, t), (0x80, 0x42, S | C, 0x4001, 18));
    // RLD
    let (c, bus, t) = run(&[0xED, 0x6F], |c, bus| {
        c.af = 0x7A00;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x31;
    });
    assert_eq!((c.a(), bus.mem[0x4000], c.f(), t), (0x73, 0x1A, Y, 18));
    // undefined: 8 T, nothing but PC and R
    for op in [0x00, 0x3F, 0x77, 0x7F, 0x80, 0xA4, 0xBC, 0xC0, 0xFF] {
        let (c, bus, t) = run(&[0xED, op], |c, _| c.af = 0x1234);
        assert_eq!((c.af, c.pc, c.r, t, bus.log.len()), (0x1234, 2, 2, 8, 2), "ED {op:02X}");
    }
}

#[test]
fn ldi_ldd_and_ldir() {
    // LDI: 16 T, S Z C kept, Y and X from A + the byte, P/V while BC is not 0
    let (c, bus, t) = run(&[0xED, 0xA0], |c, bus| {
        c.af = 0x00C1;
        c.hl = 0x4000;
        c.de = 0x5000;
        c.bc = 0x0002;
        c.memptr = 0x7777;
        bus.mem[0x4000] = 0x0A;
    });
    assert_eq!((bus.mem[0x5000], c.hl, c.de, c.bc, c.f(), c.memptr, t), (0x0A, 0x4001, 0x5001, 1, 0xED, 0x7777, 16));
    // LDD
    let (c, bus, t) = run(&[0xED, 0xA8], |c, bus| {
        c.af = 0;
        c.hl = 0x4001;
        c.de = 0x5001;
        c.bc = 0x0001;
        bus.mem[0x4001] = 0x08;
    });
    assert_eq!((bus.mem[0x5001], c.hl, c.de, c.bc, c.f(), t), (0x08, 0x4000, 0x5000, 0, X, 16));
    // LDIR: 21 T and PC back while BC is not 0 (MEMPTR = the instruction's address + 1), then 16 T
    let mut bus = TestBus::new(&[0xED, 0xB0]);
    bus.mem[0x4000] = 0x11;
    bus.mem[0x4001] = 0x22;
    let mut c = cpu();
    (c.af, c.hl, c.de, c.bc, c.memptr) = (0, 0x4000, 0x5000, 2, 0x7777);
    assert_eq!(step(&mut c, &mut bus), (21, 0));
    assert_eq!((c.pc, c.bc, c.memptr, c.f(), c.r), (0, 1, 1, P, 2));
    assert_eq!(step(&mut c, &mut bus), (16, 0));
    assert_eq!((c.pc, c.bc, c.memptr, c.f(), c.r), (2, 0, 1, Y, 4));
    assert_eq!((bus.mem[0x5000], bus.mem[0x5001], c.hl, c.de), (0x11, 0x22, 0x4002, 0x5002));
    // LDDR
    let (c, bus, _) = run_n(&[0xED, 0xB8], 2, |c, bus| {
        (c.hl, c.de, c.bc) = (0x4001, 0x5001, 2);
        bus.mem[0x4000] = 0x33;
        bus.mem[0x4001] = 0x44;
    });
    assert_eq!((bus.mem[0x5000], bus.mem[0x5001], c.hl, c.de, c.bc, c.pc), (0x33, 0x44, 0x3FFF, 0x4FFF, 0, 2));
}

#[test]
fn cpi_cpd_and_cpir() {
    // CPI: 16 T, H N from A - (HL), C kept, Y X from A - (HL) - H, MEMPTR + 1
    let (c, _, t) = run(&[0xED, 0xA1], |c, bus| {
        c.af = 0x1000 | C as u16;
        c.hl = 0x4000;
        c.bc = 2;
        c.memptr = 0x1000;
        bus.mem[0x4000] = 0x01;
    });
    assert_eq!((c.a(), c.hl, c.bc, c.f(), c.memptr, t), (0x10, 0x4001, 1, Y | H | X | P | N | C, 0x1001, 16));
    // CPD: MEMPTR - 1
    let (c, ..) = run(&[0xED, 0xA9], |c, bus| {
        c.af = 0x1000;
        c.hl = 0x4000;
        c.bc = 1;
        c.memptr = 0x1000;
        bus.mem[0x4000] = 0x01;
    });
    assert_eq!((c.hl, c.bc, c.f(), c.memptr), (0x3FFF, 0, Y | H | X | N, 0x0FFF));
    // CPIR: repeats (21 T, MEMPTR = the instruction + 1) until the byte matches (16 T, MEMPTR + 1)
    let mut bus = TestBus::new(&[0xED, 0xB1]);
    bus.mem[0x4000] = 0x01;
    bus.mem[0x4001] = 0x02;
    let mut c = cpu();
    (c.af, c.hl, c.bc, c.memptr) = (0x0200, 0x4000, 5, 0);
    assert_eq!(step(&mut c, &mut bus), (21, 0));
    assert_eq!((c.pc, c.bc, c.memptr), (0, 4, 1));
    assert_eq!(step(&mut c, &mut bus), (16, 0));
    assert_eq!((c.pc, c.bc, c.hl, c.memptr, c.f()), (2, 3, 0x4002, 2, Z | P | N));
}

#[test]
fn ini_ind_outi_outd_and_their_repeats() {
    // INI: 16 T, the port BC, MEMPTR = BC + 1 before B counts; N from the byte's bit 7,
    // P/V = parity((byte + C + 1) & 7 ^ B)
    let (c, bus, t) = run(&[0xED, 0xA2], |c, bus| {
        c.bc = 0x0210;
        c.hl = 0x4000;
        c.af = 0;
        bus.io_value = 0x80;
    });
    assert_eq!((bus.mem[0x4000], c.bc, c.hl, c.memptr, c.f(), t), (0x80, 0x0110, 0x4001, 0x0211, P | N, 16));
    assert_eq!(bus.log[2], Seen::IoRead(0x0210));
    // IND: C - 1 in k, which passes 255 here: H and C
    let (c, _, _) = run(&[0xED, 0xAA], |c, bus| {
        c.bc = 0x0210;
        c.hl = 0x4000;
        bus.io_value = 0xF5;
    });
    assert_eq!((c.bc, c.hl, c.memptr, c.f()), (0x0110, 0x3FFF, 0x020F, H | P | N | C));
    // OUTI: B counts first, the port is the new BC, k = byte + the new L
    let (c, bus, t) = run(&[0xED, 0xA3], |c, bus| {
        c.bc = 0x0210;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0xFF;
    });
    assert_eq!((c.bc, c.hl, c.memptr, c.f(), t), (0x0110, 0x4001, 0x0111, H | N | C, 16));
    assert_eq!(bus.log.last(), Some(&Seen::IoWrite(0x0110, 0xFF)));
    // OUTD: MEMPTR = the new BC - 1
    let (c, ..) = run(&[0xED, 0xAB], |c, bus| {
        c.bc = 0x0210;
        c.hl = 0x4000;
        bus.mem[0x4000] = 0x01;
    });
    assert_eq!((c.bc, c.hl, c.memptr, c.f()), (0x0110, 0x3FFF, 0x010F, H | C));
    // INIR, OTIR, INDR, OTDR: 21 T while B is not 0, then 16 T with Z
    for op in [0xB2, 0xB3, 0xBA, 0xBB] {
        let mut bus = TestBus::new(&[0xED, op]);
        let mut c = cpu();
        (c.bc, c.hl) = (0x0210, 0x4000);
        assert_eq!(step(&mut c, &mut bus), (21, 0), "ED {op:02X}");
        assert_eq!((c.pc, c.bc), (0, 0x0110));
        assert_eq!(step(&mut c, &mut bus), (16, 0), "ED {op:02X}");
        assert_eq!((c.pc, c.bc, c.f() & Z), (2, 0x0010, Z));
    }
}

/// One instruction at `pc` (code written there), after `setup`.
fn step_at(pc: u16, code: &[u8], setup: impl FnOnce(&mut Z80, &mut TestBus)) -> (Z80, TestBus, u32) {
    let mut bus = TestBus::new(&[]);
    bus.mem[pc as usize..pc as usize + code.len()].copy_from_slice(code);
    let mut c = cpu();
    setup(&mut c, &mut bus);
    c.set_pc(pc);
    let (t, at) = step(&mut c, &mut bus);
    assert_eq!(at, pc);
    (c, bus, t)
}

#[test]
fn a_repeating_pass_sets_memptr_to_the_instruction_plus_1_and_y_x_from_its_high_byte() {
    // LDDR at $2800, BC 2 -> 1: Y and X from $28, not from A + the byte
    let (c, _, t) = step_at(0x2800, &[0xED, 0xB8], |c, bus| {
        (c.af, c.hl, c.de, c.bc, c.memptr) = (0, 0x4001, 0x5001, 2, 0x7777);
        bus.mem[0x4001] = 0x00;
    });
    assert_eq!((t, c.pc, c.bc, c.memptr, c.f()), (21, 0x2800, 1, 0x2801, Y | X | P));
    // CPDR, no match
    let (c, _, t) = step_at(0x2800, &[0xED, 0xB9], |c, bus| {
        (c.af, c.hl, c.bc, c.memptr) = (0x0100, 0x4001, 2, 0x7777);
        bus.mem[0x4001] = 0x00;
    });
    assert_eq!((t, c.pc, c.bc, c.hl, c.memptr, c.f()), (21, 0x2800, 1, 0x4000, 0x2801, Y | X | P | N));
    // CPIR ending on BC = 0 without a match: 16 T, Z and P/V clear, MEMPTR + 1 as CPI's
    let (c, _, t) = step_at(0x2800, &[0xED, 0xB1], |c, bus| {
        (c.af, c.hl, c.bc, c.memptr) = (0x0100, 0x4000, 1, 0x1000);
        bus.mem[0x4000] = 0x00;
    });
    assert_eq!((t, c.pc, c.bc, c.hl, c.memptr, c.f()), (16, 0x2802, 0, 0x4001, 0x1001, N));
    // INIR INDR OTIR OTDR: MEMPTR = the instruction + 1, not BC +- 1 as INI's
    for op in [0xB2, 0xBA, 0xB3, 0xBB] {
        let (c, _, t) = step_at(0x2800, &[0xED, op], |c, _| (c.bc, c.hl) = (0x0210, 0x4000));
        assert_eq!((t, c.pc, c.bc, c.memptr, c.f() & (Y | X)), (21, 0x2800, 0x0110, 0x2801, Y | X), "ED {op:02X}");
    }
}

/// The repeating I/O block instructions' H and P/V, in each of their cases (C set with the byte's
/// bit 7 set or clear, H set or not; C clear), from SingleStepTests' vectors (the test named).
#[test]
fn a_repeating_io_pass_changes_h_and_p_v() {
    // (vector, opcode, PC, BC, HL, AF, the byte, the final F)
    let cases = [
        ("ED B2 0003", 0xB2, 0x8B51, 0xD516, 0x4A2E, 0xA24C, 0x1A, 0x8C),
        ("ED B2 0001", 0xB2, 0x361D, 0x3237, 0x42E9, 0x811B, 0x9A, 0x22),
        ("ED B2 0000", 0xB2, 0x7BD7, 0x6D9D, 0x13B2, 0x2774, 0x76, 0x29),
        ("ED B2 00B2", 0xB2, 0xEB25, 0xB0AD, 0x3960, 0x37B6, 0x68, 0xBD),
        ("ED B2 0007", 0xB2, 0x5F7E, 0xFFD8, 0xA02C, 0xE55D, 0xAC, 0x8B),
        ("ED B2 0024", 0xB2, 0xBE65, 0xC17B, 0x0766, 0x0E1C, 0xDA, 0xBB),
        ("ED B3 0006", 0xB3, 0xCCDA, 0x718B, 0x6020, 0x3F63, 0xF5, 0x1F),
        ("ED BA 0020", 0xBA, 0x72A3, 0xA096, 0x60B7, 0x3582, 0x73, 0xB5),
        ("ED BB 0002", 0xBB, 0x50EA, 0x2683, 0x12D1, 0x123C, 0x83, 0x07),
    ];
    for (name, op, pc, bc, hl, af, v, f) in cases {
        let (c, ..) = step_at(pc, &[0xED, op], |c, bus| {
            (c.bc, c.hl, c.af) = (bc, hl, af);
            bus.io_value = v;
            bus.mem[hl as usize] = v;
        });
        assert_eq!((c.f(), c.memptr), (f, pc.wrapping_add(1)), "{name}");
    }
}

#[test]
fn q_gives_scf_and_ccf_f_s_y_and_x_unless_the_instruction_before_set_the_flags() {
    // after NOP (no flags set, Q = 0): Y X = A | F
    let mut bus = TestBus::new(&[0x00, 0x37]);
    let mut c = cpu();
    c.af = 0x0028;
    step(&mut c, &mut bus);
    assert_eq!(c.q, 0);
    step(&mut c, &mut bus);
    assert_eq!((c.f(), c.q), (Y | X | C, Y | X | C));
    // after CP (flags set, Q = F): Y X = A only
    let mut bus = TestBus::new(&[0xFE, 0x00, 0x3F]);
    let mut c = cpu();
    c.af = 0x2000;
    step(&mut c, &mut bus);
    assert_eq!(c.q, c.f());
    step(&mut c, &mut bus);
    assert_eq!(c.f() & (Y | X), Y);
    // RES and SET do not set the flags (CB 80: RES 0,B; DD CB d C6: SET 0,(IX+d))
    for code in [&[0xFE, 0x00, 0xCB, 0x80][..], &[0xFE, 0x00, 0xDD, 0xCB, 0x00, 0xC6]] {
        let mut bus = TestBus::new(code);
        let mut c = cpu();
        step(&mut c, &mut bus);
        step(&mut c, &mut bus);
        assert_eq!(c.q, 0, "{code:02X?}");
    }
    // POP AF and EX AF,AF' do not set the flags; a DD prefix clears Q
    let mut bus = TestBus::new(&[0xFE, 0x00, 0x08, 0x37]);
    let mut c = cpu();
    c.af2 = 0x0008;
    step(&mut c, &mut bus);
    step(&mut c, &mut bus);
    assert_eq!(c.q, 0);
    let mut bus = TestBus::new(&[0xFE, 0x00, 0xDD, 0x37]);
    let mut c = cpu();
    step(&mut c, &mut bus);
    (c.af, c.q) = (0x0028, 0x28); // as if the CP had set Y and X: SCF would take none of them
    step(&mut c, &mut bus);
    assert_eq!(c.f() & (Y | X), Y | X, "Q was cleared by DD, so F's Y and X count");
}

#[test]
fn set_pc_starts_an_instruction_there() {
    let mut bus = TestBus::new(&[0x00]);
    bus.mem[0x1234] = 0x3E; // LD A,n
    bus.mem[0x1235] = 0x77;
    let mut c = cpu();
    c.tick(&mut bus); // inside the NOP at 0
    c.set_pc(0x1234);
    assert_eq!(c.instr_pc(), 0x1234);
    assert_eq!(step(&mut c, &mut bus), (7, 0x1234));
    assert_eq!(c.a(), 0x77);
}

#[test]
fn ix_and_iy_take_hl_s_place() {
    let (c, _, t) = run(&[0xDD, 0x21, 0x34, 0x12], |_, _| {});
    assert_eq!((c.ix, t, c.r), (0x1234, 14, 2));
    let (c, _, t) = run(&[0xFD, 0x21, 0x34, 0x12], |c, _| c.hl = 0);
    assert_eq!((c.iy, c.hl, t), (0x1234, 0, 14));
    // IXH IXL IYH IYL
    let (c, _, t) = run(&[0xDD, 0x26, 0x55], |c, _| {
        c.ix = 0x4011;
        c.hl = 0;
    });
    assert_eq!((c.ix, c.hl, t), (0x5511, 0, 11));
    let (c, _, t) = run(&[0xDD, 0x2C], |c, _| {
        c.ix = 0x40FF;
        c.af = 0;
    });
    assert_eq!((c.ix, c.f(), t), (0x4000, Z | H, 8));
    let (c, _, t) = run(&[0xFD, 0x84], |c, _| {
        c.af = 0x0100;
        c.iy = 0x2000;
    });
    assert_eq!((c.a(), t), (0x21, 8));
    let (c, ..) = run(&[0xDD, 0x65], |c, _| c.ix = 0x1234);
    assert_eq!(c.ix, 0x3434);
    let (c, ..) = run(&[0xFD, 0x45], |c, _| c.iy = 0x1234);
    assert_eq!(c.bc >> 8, 0x34);
    // ADD IX,IX and ADD IY,BC: 15 T, MEMPTR = the old index + 1
    let (c, _, t) = run(&[0xDD, 0x29], |c, _| {
        c.ix = 0x8800;
        c.hl = 0x1111;
        c.af = 0;
    });
    assert_eq!((c.ix, c.hl, c.f(), c.memptr, t), (0x1000, 0x1111, H | C, 0x8801, 15));
    let (c, ..) = run(&[0xFD, 0x09], |c, _| {
        c.iy = 0x1000;
        c.bc = 1;
    });
    assert_eq!(c.iy, 0x1001);
    // INC IX 10, PUSH IX 15, POP IY 14, EX (SP),IX 23, JP (IX) 8, LD SP,IY 10
    let (c, _, t) = run(&[0xDD, 0x23], |c, _| c.ix = 0xFFFF);
    assert_eq!((c.ix, t), (0, 10));
    let (_, bus, t) = run(&[0xDD, 0xE5], |c, _| {
        c.sp = 0x8000;
        c.ix = 0xABCD;
    });
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE], t), (0xAB, 0xCD, 15));
    let (c, _, t) = run(&[0xFD, 0xE1], |c, bus| {
        c.sp = 0x8000;
        bus.mem[0x8000] = 0x34;
        bus.mem[0x8001] = 0x12;
    });
    assert_eq!((c.iy, t), (0x1234, 14));
    let (c, bus, t) = run(&[0xDD, 0xE3], |c, bus| {
        c.sp = 0x8000;
        c.ix = 0x1234;
        bus.mem[0x8000] = 0xCD;
        bus.mem[0x8001] = 0xAB;
    });
    assert_eq!((c.ix, c.memptr, bus.mem[0x8000], bus.mem[0x8001], t), (0xABCD, 0xABCD, 0x34, 0x12, 23));
    let (c, _, t) = run(&[0xDD, 0xE9], |c, _| c.ix = 0x4321);
    assert_eq!((c.pc, t), (0x4321, 8));
    let (c, _, t) = run(&[0xFD, 0xF9], |c, _| c.iy = 0x4321);
    assert_eq!((c.sp, t), (0x4321, 10));
    // LD (nn),IX and LD IY,(nn): 20 T
    let (c, bus, t) = run(&[0xDD, 0x22, 0x00, 0x40], |c, _| c.ix = 0xBEEF);
    assert_eq!((bus.mem[0x4000], bus.mem[0x4001], c.memptr, t), (0xEF, 0xBE, 0x4001, 20));
    let (c, _, t) = run(&[0xFD, 0x2A, 0x00, 0x40], |_, bus| bus.mem[0x4001] = 0x12);
    assert_eq!((c.iy, t), (0x1200, 20));
    // EX DE,HL ignores the prefix
    let (c, _, t) = run(&[0xDD, 0xEB], |c, _| {
        c.de = 1;
        c.hl = 2;
        c.ix = 3;
    });
    assert_eq!((c.de, c.hl, c.ix, t), (2, 1, 3, 8));
}

#[test]
fn indexed_memory_operands() {
    // LD B,(IX-2): 19 T, MEMPTR = IX+d
    let (c, _, t) = run(&[0xDD, 0x46, 0xFE], |c, bus| {
        c.ix = 0x4000;
        bus.mem[0x3FFE] = 0x5A;
    });
    assert_eq!((c.bc >> 8, c.memptr, t, c.r), (0x5A, 0x3FFE, 19, 2));
    // LD H,(IX+5) loads the real H; LD (IY+2),L stores the real L
    let (c, ..) = run(&[0xDD, 0x66, 0x05], |c, bus| {
        c.ix = 0x4000;
        c.hl = 0;
        bus.mem[0x4005] = 0x77;
    });
    assert_eq!((c.hl, c.ix), (0x7700, 0x4000));
    let (_, bus, t) = run(&[0xFD, 0x75, 0x02], |c, _| {
        c.iy = 0x4000;
        c.hl = 0x1299;
    });
    assert_eq!((bus.mem[0x4002], t), (0x99, 19));
    // LD (IX+3),n: 19 T
    let (c, bus, t) = run(&[0xDD, 0x36, 0x03, 0xAB], |c, _| c.ix = 0x4000);
    assert_eq!((bus.mem[0x4003], c.memptr, c.pc, t), (0xAB, 0x4003, 4, 19));
    // ADD A,(IX+1): 19 T
    let (c, _, t) = run(&[0xDD, 0x86, 0x01], |c, bus| {
        c.ix = 0x4000;
        c.af = 0x1000;
        bus.mem[0x4001] = 0x22;
    });
    assert_eq!((c.a(), t), (0x32, 19));
    // INC (IX-1), DEC (IY+0): 23 T
    let (c, bus, t) = run(&[0xDD, 0x34, 0xFF], |c, bus| {
        c.ix = 0x4000;
        c.af = 0;
        bus.mem[0x3FFF] = 0x7F;
    });
    assert_eq!((bus.mem[0x3FFF], c.f(), t), (0x80, S | H | P, 23));
    let (c, bus, t) = run(&[0xFD, 0x35, 0x00], |c, bus| {
        c.iy = 0x4000;
        c.af = 0;
        bus.mem[0x4000] = 0x01;
    });
    assert_eq!((bus.mem[0x4000], c.f(), t), (0x00, Z | N, 23));
}

#[test]
fn ddcb_and_fdcb() {
    // RLC (IX+5): 23 T, R + 2 (the displacement and the opcode are plain reads), MEMPTR = IX+d
    let (c, bus, t) = run(&[0xDD, 0xCB, 0x05, 0x06], |c, bus| {
        c.ix = 0x4000;
        c.af = 0;
        bus.mem[0x4005] = 0x80;
    });
    assert_eq!((bus.mem[0x4005], c.f(), c.memptr, c.pc, c.r, t), (0x01, C, 0x4005, 4, 2, 23));
    // RLC (IX+5),B and RLC (IX+5),H: the result also goes to the real register
    let (c, bus, _) = run(&[0xDD, 0xCB, 0x05, 0x00], |c, bus| {
        c.ix = 0x4000;
        bus.mem[0x4005] = 0x80;
    });
    assert_eq!((bus.mem[0x4005], c.bc >> 8, c.ix), (0x01, 0x01, 0x4000));
    let (c, ..) = run(&[0xDD, 0xCB, 0x05, 0x04], |c, bus| {
        c.ix = 0x4000;
        c.hl = 0;
        bus.mem[0x4005] = 0x80;
    });
    assert_eq!((c.hl, c.ix), (0x0100, 0x4000));
    // RES 0,(IY-2),L
    let (c, bus, t) = run(&[0xFD, 0xCB, 0xFE, 0x85], |c, bus| {
        c.iy = 0x4000;
        c.hl = 0;
        bus.mem[0x3FFE] = 0xFF;
    });
    assert_eq!((bus.mem[0x3FFE], c.hl, t), (0xFE, 0x00FE, 23));
    // SET 0,(IY+0)
    let (_, bus, _) = run(&[0xFD, 0xCB, 0x00, 0xC6], |c, _| c.iy = 0x4000);
    assert_eq!(bus.mem[0x4000], 0x01);
    // BIT 0,(IX+0): 20 T, Y and X from IX+d's high byte, no write, no register copy (any bits 2-0)
    for op in [0x46, 0x40, 0x44] {
        let (c, bus, t) = run(&[0xDD, 0xCB, 0x00, op], |c, bus| {
            c.ix = 0x2800;
            c.af = 0;
            c.bc = 0;
            c.hl = 0;
            bus.mem[0x2800] = 0x01;
        });
        assert_eq!((c.f(), c.bc, c.hl, t), (H | Y | X, 0, 0, 20), "DD CB 00 {op:02X}");
        assert!(bus.log.iter().all(|s| !matches!(s, Seen::Write(..))));
    }
    let (c, ..) = run(&[0xFD, 0xCB, 0x01, 0x7E], |c, bus| {
        c.iy = 0x4000;
        c.af = 0;
        bus.mem[0x4001] = 0x80;
    });
    assert_eq!(c.f(), S | H);
}

#[test]
fn prefixes_repeat_and_act_as_nops_before_other_opcodes() {
    // DD before an opcode without HL: 4 T and one R more
    let (c, _, t) = run(&[0xDD, 0x00], |_, _| {});
    assert_eq!((t, c.r, c.pc), (8, 2, 2));
    let (c, _, t) = run(&[0xFD, 0x47], |c, _| c.af = 0x5500);
    assert_eq!((c.bc >> 8, t), (0x55, 8));
    // repeated prefixes: each 4 T and one R; the last one counts; one retirement at the first
    let (c, _, t) = run(&[0xDD, 0xDD, 0x21, 0x34, 0x12], |_, _| {});
    assert_eq!((c.ix, t, c.r, c.pc), (0x1234, 18, 3, 5));
    let (c, ..) = run(&[0xFD, 0xDD, 0x21, 0x34, 0x12], |c, _| c.iy = 0);
    assert_eq!((c.ix, c.iy), (0x1234, 0));
    let (c, ..) = run(&[0xDD, 0xFD, 0x21, 0x34, 0x12], |c, _| c.ix = 0);
    assert_eq!((c.ix, c.iy), (0, 0x1234));
    // DD before ED: ED's instruction, the DD a NOP
    let (c, _, t) = run(&[0xDD, 0xED, 0x44], |c, _| c.af = 0x0100);
    assert_eq!((c.a(), t, c.r), (0xFF, 12, 3));
    // a DD HALT is a HALT
    let (c, _, t) = run(&[0xDD, 0x76], |_, _| {});
    assert_eq!((c.halted, t), (true, 8));
}

/// An ED opcode's T-states from the Zilog manual's tables, written apart from the decoder.
fn ed_t(op: u8) -> u32 {
    let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
    match (x, z) {
        (1, 0 | 1) => 12,
        (1, 2) => 15,
        (1, 3) => 20,
        (1, 4 | 6) => 8,
        (1, 5) => 14,
        (1, 7) => match y {
            0..=3 => 9,
            4 | 5 => 18,
            _ => 8,
        },
        // a block instruction's last (or only) pass
        (2, 0..=3) if y >= 4 => 16,
        _ => 8,
    }
}

/// A DD or FD opcode's T-states (not DD CB).
fn index_t(op: u8, f: u8) -> u32 {
    match (op >> 6, (op >> 3) & 7, op & 7) {
        (0, 6, 4 | 5) => 23,
        (0, 6, 6) => 19,
        (1, 6, 6) => 8,
        (1, 6, _) | (1, _, 6) | (2, _, 6) => 19,
        _ => main_t(op, f) + 4,
    }
}

#[test]
fn every_prefixed_opcode_has_its_documented_timing() {
    for op in 0..=255u8 {
        // CB
        let want = if op & 7 != 6 {
            8
        } else if op >> 6 == 1 {
            12
        } else {
            15
        };
        let (c, _, t) = run(&[0xCB, op], |c, _| c.hl = 0x4000);
        assert_eq!((t, c.r, c.pc), (want, 2, 2), "CB {op:02X}");
        // ED, the block instructions ending at once (BC or B reaches 0)
        let (c, _, t) = run(&[0xED, op, 0x00, 0x50], |c, _| {
            c.bc = if op & 2 != 0 { 0x0101 } else { 0x0001 };
            c.hl = 0x4000;
            c.de = 0x5000;
            c.sp = 0x8000;
        });
        assert_eq!(t, ed_t(op), "ED {op:02X}");
        if op != 0x4F {
            assert_eq!(c.r, 2, "ED {op:02X}");
        }
        // DD and FD, but for the prefixes
        if ![0xCB, 0xDD, 0xED, 0xFD].contains(&op) {
            for prefix in [0xDD, 0xFD] {
                for f in [0x00u8, 0xFF] {
                    let (c, _, t) = run(&[prefix, op, 0x00, 0x50, 0x00], |c, _| {
                        c.af = f as u16;
                        c.bc = 0x0200;
                        c.hl = 0x4000;
                        c.ix = 0x4000;
                        c.iy = 0x4000;
                        c.sp = 0x8000;
                    });
                    assert_eq!(t, index_t(op, f), "{prefix:02X} {op:02X} with F={f:02X}");
                    assert_eq!(c.r, 2, "{prefix:02X} {op:02X}");
                }
            }
        }
        // DDCB and FDCB: BIT 20 T, the others 23 T
        for prefix in [0xDD, 0xFD] {
            let (c, _, t) = run(&[prefix, 0xCB, 0x01, op], |c, _| {
                c.ix = 0x4000;
                c.iy = 0x4000;
            });
            let want = if op >> 6 == 1 { 20 } else { 23 };
            assert_eq!((t, c.r, c.pc), (want, 2, 4), "{prefix:02X} CB 01 {op:02X}");
        }
    }
    // the block instructions' repeats: 21 T
    for op in [0xB0, 0xB1, 0xB2, 0xB3, 0xB8, 0xB9, 0xBA, 0xBB] {
        let (c, _, t) = run(&[0xED, op], |c, _| {
            c.bc = 0x0202;
            c.af = 0x0100;
            c.hl = 0x4000;
        });
        assert_eq!((t, c.pc), (21, 0), "ED {op:02X} repeating");
    }
}

/// Ticks until an interrupt's processing ends: its T-states and the handler's address. Fails if an
/// instruction retires first.
fn until_interrupt(cpu: &mut Z80, bus: &mut TestBus) -> (u32, u16) {
    for t in 1..=1000 {
        match cpu.tick(bus) {
            Tick::Interrupt { vector } => return (t, vector),
            Tick::Retired { pc } => panic!("an instruction at {pc:04X} retired before the interrupt"),
            _ => {}
        }
    }
    panic!("no interrupt in 1000 T-states");
}

/// The next `n` events (ticks that are not `Busy`).
fn events(cpu: &mut Z80, bus: &mut TestBus, n: usize) -> Vec<Tick> {
    let mut seen = vec![];
    for _ in 0..10_000 {
        match cpu.tick(bus) {
            Tick::Busy => {}
            e => seen.push(e),
        }
        if seen.len() == n {
            return seen;
        }
    }
    panic!("only {seen:?} in 10000 T-states");
}

/// A Z80 with interrupts enabled in mode `im`, SP at $8000, on `code` with INT asserted.
fn int_setup(code: &[u8], im: u8) -> (Z80, TestBus) {
    let mut bus = TestBus::new(code);
    bus.int = true;
    let mut c = cpu();
    c.iff1 = true;
    c.iff2 = true;
    c.im = im;
    c.sp = 0x8000;
    (c, bus)
}

#[test]
fn mode_0_and_mode_1_interrupts_restart_at_38h_in_13_t_states() {
    for im in [0, 1] {
        let (mut c, mut bus) = int_setup(&[0x00], im);
        assert_eq!(step(&mut c, &mut bus), (4, 0));
        assert_eq!(until_interrupt(&mut c, &mut bus), (13, 0x38), "mode {im}");
        assert_eq!((c.pc, c.sp, c.memptr, c.r, c.iff1, c.iff2), (0x38, 0x7FFE, 0x38, 2, false, false));
        assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0x00, 0x01), "the address after the NOP");
        // the acknowledge reads no memory
        assert_eq!(bus.log, [Seen::Read(0), Seen::IntAck, Seen::Write(0x7FFF, 0), Seen::Write(0x7FFE, 1)]);
        // IFF1 is clear: the handler runs
        assert_eq!(step(&mut c, &mut bus), (4, 0x38));
    }
    // mode 0 runs the restart on the bus; mode 1 ignores it
    let (mut c, mut bus) = int_setup(&[0x00], 0);
    bus.ack = 0xEF;
    step(&mut c, &mut bus);
    assert_eq!(until_interrupt(&mut c, &mut bus), (13, 0x28));
    let (mut c, mut bus) = int_setup(&[0x00], 1);
    bus.ack = 0xEF;
    step(&mut c, &mut bus);
    assert_eq!(until_interrupt(&mut c, &mut bus), (13, 0x38));
}

#[test]
fn a_mode_2_interrupt_reads_its_vector_in_19_t_states() {
    let (mut c, mut bus) = int_setup(&[0x00], 2);
    c.i = 0x40;
    bus.mem[0x40FF] = 0x34;
    bus.mem[0x4100] = 0x12;
    step(&mut c, &mut bus);
    assert_eq!(until_interrupt(&mut c, &mut bus), (19, 0x1234));
    assert_eq!((c.pc, c.sp, c.memptr, c.iff1, c.iff2), (0x1234, 0x7FFE, 0x1234, false, false));
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0x00, 0x01));
    assert_eq!(bus.log[bus.log.len() - 2..], [Seen::Read(0x40FF), Seen::Read(0x4100)]);
    // the vector's low byte is the bus's
    let (mut c, mut bus) = int_setup(&[0x00], 2);
    c.i = 0x40;
    bus.ack = 0x10;
    bus.mem[0x4010] = 0x00;
    bus.mem[0x4011] = 0x20;
    step(&mut c, &mut bus);
    assert_eq!(until_interrupt(&mut c, &mut bus), (19, 0x2000));
}

#[test]
fn an_nmi_on_a_rising_edge_calls_66h_in_11_t_states_keeping_iff2() {
    let (mut c, mut bus) = int_setup(&[0x00, 0x00, 0x00], 1);
    bus.int = false;
    bus.nmi = true;
    assert_eq!(step(&mut c, &mut bus), (4, 0));
    assert_eq!(until_interrupt(&mut c, &mut bus), (11, 0x66));
    assert_eq!((c.pc, c.sp, c.memptr, c.r, c.iff1, c.iff2), (0x66, 0x7FFE, 0x66, 2, false, true));
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0x00, 0x01));
    // its M1 reads at PC and ignores the byte
    assert_eq!(bus.log[1], Seen::Read(1));
    // the line held high is no new edge; RETN gives IFF1 back
    bus.mem[0x66] = 0xED;
    bus.mem[0x67] = 0x45;
    assert_eq!(step(&mut c, &mut bus), (14, 0x66));
    assert_eq!((c.pc, c.iff1), (1, true));
    // a new edge (low, then high again) is taken with interrupts disabled
    bus.nmi = false;
    c.iff1 = false;
    bus.int = true;
    assert_eq!(step(&mut c, &mut bus), (4, 1));
    bus.nmi = true;
    assert_eq!(step(&mut c, &mut bus), (4, 2));
    assert_eq!(until_interrupt(&mut c, &mut bus), (11, 0x66));
    // an NMI comes before an INT
    let (mut c, mut bus) = int_setup(&[0x00], 1);
    bus.nmi = true;
    step(&mut c, &mut bus);
    assert_eq!(until_interrupt(&mut c, &mut bus), (11, 0x66));
}

#[test]
fn interrupts_leave_halt_and_push_the_address_after_it() {
    for nmi in [false, true] {
        let (mut c, mut bus) = int_setup(&[0x76], 1);
        bus.int = false;
        assert_eq!(step(&mut c, &mut bus), (4, 0));
        for _ in 0..10 {
            assert_eq!(c.tick(&mut bus), Tick::Busy);
        }
        assert!(c.halted);
        if nmi {
            bus.nmi = true;
        } else {
            bus.int = true;
        }
        let (_, vector) = until_interrupt(&mut c, &mut bus);
        assert_eq!(vector, if nmi { 0x66 } else { 0x38 });
        assert!(!c.halted);
        assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE]), (0x00, 0x01));
    }
}

#[test]
fn ei_delays_interrupts_by_one_instruction() {
    // EI; NOP with INT held: the INT comes after the NOP
    let (mut c, mut bus) = int_setup(&[0xFB, 0x00, 0x00], 1);
    (c.iff1, c.iff2) = (false, false);
    let seen = events(&mut c, &mut bus, 3);
    assert_eq!(seen, [Tick::Retired { pc: 0 }, Tick::Retired { pc: 1 }, Tick::Interrupt { vector: 0x38 }]);
    assert_eq!(bus.mem[0x7FFE], 0x02);
    // EI; EI; NOP: each EI delays it again
    let (mut c, mut bus) = int_setup(&[0xFB, 0xFB, 0x00, 0x00], 1);
    (c.iff1, c.iff2) = (false, false);
    let seen = events(&mut c, &mut bus, 4);
    assert_eq!(seen[2..], [Tick::Retired { pc: 2 }, Tick::Interrupt { vector: 0x38 }]);
    // DI: none
    let (mut c, mut bus) = int_setup(&[0xF3, 0x00, 0x00], 1);
    let seen = events(&mut c, &mut bus, 3);
    assert_eq!(seen, [Tick::Retired { pc: 0 }, Tick::Retired { pc: 1 }, Tick::Retired { pc: 2 }]);
}

#[test]
fn no_interrupt_comes_between_a_prefix_and_its_opcode() {
    let (mut c, mut bus) = int_setup(&[0xDD, 0x00], 1);
    bus.nmi = true;
    assert_eq!(step(&mut c, &mut bus), (8, 0));
    assert_eq!(until_interrupt(&mut c, &mut bus), (11, 0x66));
    assert_eq!(bus.mem[0x7FFE], 0x02);
    let (mut c, mut bus) = int_setup(&[0xDD, 0xCB, 0x00, 0x46], 1);
    c.ix = 0x4000;
    assert_eq!(step(&mut c, &mut bus), (20, 0));
    assert_eq!(until_interrupt(&mut c, &mut bus), (13, 0x38));
    assert_eq!(bus.mem[0x7FFE], 0x04);
}

#[test]
fn an_interrupt_comes_between_the_repeats_of_a_block_instruction() {
    let (mut c, mut bus) = int_setup(&[0xED, 0xB0], 1);
    (c.hl, c.de, c.bc) = (0x4000, 0x5000, 3);
    assert_eq!(step(&mut c, &mut bus), (21, 0));
    assert_eq!(until_interrupt(&mut c, &mut bus), (13, 0x38));
    // it returns to the LDIR, which goes on
    assert_eq!((bus.mem[0x7FFF], bus.mem[0x7FFE], c.bc), (0x00, 0x00, 2));
}

#[test]
fn an_int_accepted_after_ld_a_i_or_ld_a_r_clears_p_v() {
    for op in [0x57, 0x5F] {
        // not accepted: P/V = IFF2
        let (mut c, mut bus) = int_setup(&[0xED, op], 1);
        bus.int = false;
        step(&mut c, &mut bus);
        assert_eq!(c.f() & P, P, "ED {op:02X}");
        // accepted at its end: P/V reads 0
        let (mut c, mut bus) = int_setup(&[0xED, op], 1);
        (c.i, c.r) = (0x80, 0xFE);
        step(&mut c, &mut bus);
        until_interrupt(&mut c, &mut bus);
        assert_eq!((c.a(), c.f() & (S | P)), (0x80, S), "ED {op:02X}");
        // an NMI keeps it: IFF2 is not cleared
        let (mut c, mut bus) = int_setup(&[0xED, op], 1);
        bus.int = false;
        bus.nmi = true;
        step(&mut c, &mut bus);
        until_interrupt(&mut c, &mut bus);
        assert_eq!(c.f() & P, P, "ED {op:02X} then an NMI");
    }
    // another instruction's P/V is left alone
    let (mut c, mut bus) = int_setup(&[0xAF], 1); // XOR A: P set
    step(&mut c, &mut bus);
    until_interrupt(&mut c, &mut bus);
    assert_eq!(c.f() & P, P);
}

#[test]
fn a_bus_request_holds_the_interrupt_acknowledge() {
    let (mut c, mut bus) = int_setup(&[0x00], 1);
    step(&mut c, &mut bus);
    bus.busreq = true;
    for _ in 0..3 {
        assert_eq!(c.tick(&mut bus), Tick::BusStopped);
    }
    assert_eq!(c.r, 1);
    bus.busreq = false;
    assert_eq!(until_interrupt(&mut c, &mut bus), (13, 0x38));
}

#[test]
fn save_and_restore_mid_prefixed_instruction_or_interrupt_replays_identically() {
    type Setup = fn(&mut Z80, &mut TestBus);
    let cases: &[(&[u8], Setup)] = &[
        // RLC (IX+5),B; INC (IY-1); LD (IX+3),n; LDIR, INIR, CPDR, OTDR repeating; DD DD RLD
        (&[0xDD, 0xCB, 0x05, 0x00], |c, _| c.ix = 0x4000),
        (&[0xFD, 0x34, 0xFF], |c, _| c.iy = 0x4000),
        (&[0xDD, 0x36, 0x03, 0xAB], |c, _| c.ix = 0x4000),
        (&[0xED, 0xB0], |c, _| (c.hl, c.de, c.bc) = (0x4000, 0x5000, 3)),
        (&[0xED, 0xB2], |c, _| (c.hl, c.bc) = (0x4000, 0x0310)),
        (&[0xED, 0xB9], |c, _| (c.hl, c.bc, c.af) = (0x4000, 3, 0x7700)),
        (&[0xED, 0xBB], |c, _| (c.hl, c.bc) = (0x4000, 0x0310)),
        (&[0xDD, 0xDD, 0xED, 0x6F], |c, _| c.hl = 0x4000),
        // a mode 2 interrupt, an NMI out of HALT, a mode 0 interrupt with a wait on each write
        (&[0x00, 0x00], |c, bus| {
            (c.iff1, c.iff2, c.im, c.i) = (true, true, 2, 0x40);
            bus.int = true;
            bus.mem[0x40FF] = 0x34;
        }),
        (&[0x76], |_, bus| bus.nmi = true),
        (&[0x00, 0x00], |c, bus| {
            (c.iff1, c.iff2, c.im) = (true, true, 0);
            bus.int = true;
            bus.write_waits = 1;
        }),
    ];
    for (code, setup) in cases {
        let mut bus = TestBus::new(code);
        let mut base = cpu();
        base.sp = 0x8000;
        setup(&mut base, &mut bus);
        bus.mem[0x4000] = 0x11;
        bus.mem[0x4001] = 0x22;
        let total = 70;
        for cut in 0..total {
            let (mut c, mut b) = (base.clone(), bus.clone());
            let mut ticks: Vec<Tick> = (0..cut).map(|_| c.tick(&mut b)).collect();
            let snap = saved(&c);
            let mut d = cpu();
            d.restore(&mut Reader::new(&snap));
            let mut b2 = b.clone();
            let mut replay = ticks.clone();
            for _ in cut..total {
                ticks.push(c.tick(&mut b));
                replay.push(d.tick(&mut b2));
            }
            assert_eq!(ticks, replay, "{code:02X?} cut at {cut}");
            assert_eq!(saved(&c), saved(&d), "{code:02X?} cut at {cut}");
            assert_eq!(b.mem, b2.mem);
            assert_eq!(b.log, b2.log);
        }
    }
}
