use super::*;

struct Memory(Vec<u8>);

impl Bus for Memory {
    fn read(&mut self, at: u16) -> u8 {
        self.0[at as usize]
    }
    fn write(&mut self, at: u16, value: u8) {
        self.0[at as usize] = value;
    }
}

/// Runs so many instructions from $0100.
fn run(program: &[u8], steps: usize) -> (Cpu, Memory) {
    let mut m = Memory(vec![0; 0x1_0000]);
    m.0[0x100..0x100 + program.len()].copy_from_slice(program);
    let mut cpu = Cpu::new();
    (0..steps).for_each(|_| cpu.step(&mut m));
    (cpu, m)
}

/// The CPU after an operation on A, whose flags start as given.
fn on_a(a: u8, f: u8, program: &[u8]) -> (u8, u8) {
    // LD BC,af; PUSH BC; POP AF
    let (cpu, _) = run(&[&[0x01, f, a, 0xC5, 0xF1], program].concat(), 4);
    (cpu.r[A], cpu.r[F])
}

#[test]
fn sums_and_their_flags() {
    assert_eq!(on_a(0x3A, 0, &[0xC6, 0xC6]), (0, Z | H | C));
    assert_eq!(on_a(0xE1, C, &[0xCE, 0x0F]), (0xF1, H));
    assert_eq!(on_a(0x3E, 0, &[0xD6, 0x3E]), (0, Z | N));
    assert_eq!(on_a(0x3E, 0, &[0xD6, 0x40]), (0xFE, N | C));
    assert_eq!(on_a(0x3B, C, &[0xDE, 0x4F]), (0xEB, N | H | C));
    assert_eq!(on_a(0x10, C, &[0xDE, 0xFF]), (0x10, N | H | C));
    assert_eq!(on_a(0x3C, 0, &[0xFE, 0x2F]), (0x3C, N | H));
    assert_eq!(on_a(0x5A, 0, &[0xE6, 0x38]), (0x18, H));
    assert_eq!(on_a(0xFF, C, &[0xEE, 0xFF]), (0, Z));
    assert_eq!(on_a(0xFF, C, &[0x3C]), (0, Z | H | C));
}

/// Every sum of two decimal numbers, and every difference.
#[test]
fn decimal() {
    let bcd = |n: u32| (n / 10 * 16 + n % 10) as u8;
    for a in 0..100 {
        for b in 0..100 {
            let (cpu, _) = run(&[0x3E, bcd(a), 0xC6, bcd(b), 0x27], 3);
            assert_eq!((cpu.r[A], cpu.r[F] & C != 0), (bcd((a + b) % 100), a + b > 99), "{a} + {b}");
            let (cpu, _) = run(&[0x3E, bcd(a), 0xD6, bcd(b), 0x27], 3);
            assert_eq!((cpu.r[A], cpu.r[F] & C != 0), (bcd((100 + a - b) % 100), a < b), "{a} - {b}");
        }
    }
}

#[test]
fn rotations() {
    assert_eq!(on_a(0x85, 0, &[0x07]), (0x0B, C));
    assert_eq!(on_a(0x95, C, &[0x17]), (0x2B, C));
    assert_eq!(on_a(0x80, 0, &[0x17]), (0, C), "RLA never says that it is zero");
    assert_eq!(on_a(0x81, 0, &[0x1F]), (0x40, C));
    assert_eq!(on_a(0x80, 0, &[0xCB, 0x27]), (0, Z | C));
    assert_eq!(on_a(0x8A, 0, &[0xCB, 0x2F]), (0xC5, 0));
    assert_eq!(on_a(0xFF, 0, &[0xCB, 0x3F]), (0x7F, C));
    assert_eq!(on_a(0xF1, C, &[0xCB, 0x37]), (0x1F, 0));
    assert_eq!(on_a(0x7F, C, &[0xCB, 0x7F]), (0x7F, Z | H | C));
}

#[test]
fn pairs() {
    // LD HL,$8A23; LD BC,$0605; ADD HL,BC; INC BC; DEC HL
    let (cpu, _) = run(&[0x21, 0x23, 0x8A, 0x01, 0x05, 0x06, 0x09, 0x03, 0x2B], 5);
    assert_eq!((cpu.pair(4), cpu.pair(0), cpu.r[F]), (0x9027, 0x0606, H));
    assert_eq!(cpu.cycles, 3 + 3 + 2 + 2 + 2);
    // LD SP,$FFF8; LD HL,SP+2; ADD SP,-8
    let (cpu, _) = run(&[0x31, 0xF8, 0xFF, 0xF8, 2, 0xE8, 0xF8], 3);
    assert_eq!((cpu.pair(4), cpu.sp, cpu.cycles), (0xFFFA, 0xFFF0, 3 + 3 + 4));
}

#[test]
fn memory() {
    // LD HL,$C000; LD A,5; LD (HL+),A; LD (HL),9; INC (HL); LDH ($80),A; LD A,($C001)
    let program = [0x21, 0, 0xC0, 0x3E, 5, 0x22, 0x36, 9, 0x34, 0xE0, 0x80, 0xFA, 1, 0xC0];
    let (cpu, m) = run(&program, 7);
    assert_eq!((m.0[0xC000], m.0[0xC001], m.0[0xFF80], cpu.r[A]), (5, 10, 5, 10));
    assert_eq!(cpu.cycles, 3 + 2 + 2 + 3 + 3 + 3 + 4);
}

#[test]
fn jumps_and_calls() {
    // CALL $0106; JR -2 (a loop); NOP; XOR A; JR Z,+1; RET; RET NZ; RET
    let program = [0xCD, 6, 1, 0x18, 0xFE, 0, 0xAF, 0x28, 1, 0xC9, 0xC0, 0xC9];
    let (cpu, _) = run(&program, 5);
    assert_eq!((cpu.pc, cpu.sp, cpu.cycles), (0x103, 0xFFFE, 6 + 1 + 3 + 2 + 4));
}

#[test]
fn interrupts() {
    // EI; NOP; HALT
    let (mut cpu, mut m) = run(&[0xFB, 0, 0x76], 1);
    assert!(!cpu.ime, "one more instruction first");
    cpu.step(&mut m);
    assert!(cpu.ime);
    cpu.step(&mut m);
    cpu.step(&mut m);
    assert!(cpu.halted);
    m.0[0x40] = 0xD9;
    let before = cpu.cycles;
    cpu.interrupt(&mut m, 0x40);
    assert_eq!((cpu.pc, cpu.ime, cpu.halted, cpu.cycles - before), (0x40, false, false, 5));
    cpu.step(&mut m);
    assert_eq!((cpu.pc, cpu.ime, cpu.sp), (0x103, true, 0xFFFE));
}
