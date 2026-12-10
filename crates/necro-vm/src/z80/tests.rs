//! The frame's tests: timing, R, MEMPTR, wait states, the bus request, HALT and save/restore at
//! any T-state, on a bus of 64 KB of RAM.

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
