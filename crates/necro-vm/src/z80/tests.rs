//! The frame's tests: timing, R, MEMPTR, wait states, the bus request, HALT and save/restore at
//! any T-state, on a bus of 64 KB of RAM.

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
    // CB is not emulated yet (Task 3): its program panics, after the two M1 cycles
    let mut bus = TestBus::new(&[0xCB, 0x00]);
    let mut c = cpu();
    for _ in 0..7 {
        assert_eq!(c.tick(&mut bus), Tick::Busy);
    }
    assert_eq!(c.r, 2);
    assert_eq!(c.pc, 2);
}

#[test]
#[should_panic(expected = "CB 00")]
fn an_opcode_not_emulated_yet_panics() {
    let mut bus = TestBus::new(&[0xCB, 0x00]);
    let mut c = cpu();
    for _ in 0..8 {
        c.tick(&mut bus);
    }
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
    let (c, _, t) = run(&[0x41], |c, _| c.bc = 0x0000 | 0x00); // LD B,C
    assert_eq!((c.bc, t), (0, 4));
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

#[test]
fn every_unprefixed_opcode_has_its_documented_timing() {
    fn expected(op: u8, f: u8) -> u32 {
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
            assert_eq!(t, expected(op, f), "opcode {op:02X} with F={f:02X}");
        }
    }
}

#[test]
fn save_and_restore_mid_instruction_replays_identically() {
    // CALL nn, EX (SP),HL, PUSH, LD (nn),HL, DJNZ, RET Z: stop at every T-state, save, run on
    for code in [&[0xCD, 0x00, 0x40][..], &[0xE3], &[0xC5], &[0x22, 0x00, 0x40], &[0x10, 0xFE], &[0xC9]] {
        let mut bus = TestBus::new(code);
        let mut base = cpu();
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
