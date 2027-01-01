use super::*;

/// 16 MB, of which a few pages are used.
#[derive(Default)]
struct Memory(std::collections::HashMap<u32, u8>);

impl Bus for Memory {
    fn read(&mut self, at: u32) -> u8 {
        *self.0.get(&at).unwrap_or(&0)
    }
    fn write(&mut self, at: u32, value: u8) {
        self.0.insert(at, value);
    }
}

fn start(program: &[u8]) -> (Cpu, Memory) {
    let mut m = Memory::default();
    let mut put = |at: u32, bytes: &[u8]| {
        bytes.iter().enumerate().for_each(|(i, b)| m.write(at + i as u32, *b));
    };
    put(0xFFFC, &[0, 0x80]);
    put(0xFFEA, &[0, 0x90]);
    put(0xFFEE, &[0, 0xA0]);
    put(0x9000, &[0x40]);
    put(0xA000, &[0x40]);
    put(0x8000, program);
    (Cpu::new(&mut m), m)
}

/// CLC; XCE; REP #$30
const NATIVE: [u8; 4] = [0x18, 0xFB, 0xC2, 0x30];

fn run(program: &[u8], steps: usize) -> (Cpu, Memory) {
    let (mut cpu, mut m) = start(&[&NATIVE, program].concat());
    (0..3 + steps).for_each(|_| cpu.step(&mut m));
    (cpu, m)
}

#[test]
fn widths() {
    // LDA #$1234; TAX; SEP #$20; LDA #$56; TAY
    let (cpu, _) = run(&[0xA9, 0x34, 0x12, 0xAA, 0xE2, 0x20, 0xA9, 0x56, 0xA8], 5);
    assert_eq!((cpu.a, cpu.x, cpu.y), (0x1256, 0x1234, 0x1256));
    // LDX #$1234; SEP #$10; REP #$10
    let (cpu, _) = run(&[0xA2, 0x34, 0x12, 0xE2, 0x10, 0xC2, 0x10], 3);
    assert_eq!(cpu.x, 0x34);
}

#[test]
fn a_block_moves() {
    // LDA #2; LDX #$8000; LDY #$10; MVN $7E,$00 (the destination first)
    let (cpu, mut m) = run(&[0xA9, 2, 0, 0xA2, 0, 0x80, 0xA0, 0x10, 0, 0x54, 0x7E, 0x00], 6);
    assert_eq!((0..4).map(|i| m.read(0x7E0010 + i)).collect::<Vec<_>>(), [0x18, 0xFB, 0xC2, 0]);
    assert_eq!((cpu.a, cpu.x, cpu.y, cpu.dbr), (0xFFFF, 0x8003, 0x13, 0x7E));
    assert_eq!(cpu.pc, 0x8010);
}

#[test]
fn interrupts() {
    // SEP #$20; CLI; WAI
    let (mut cpu, mut m) = run(&[0xE2, 0x20, 0x58, 0xCB], 3);
    assert!(cpu.waiting);
    let before = (cpu.p, cpu.pc, cpu.s);
    assert!(cpu.interrupt(&mut m, Interrupt::Nmi));
    assert_eq!((cpu.pc, cpu.p & I, cpu.waiting), (0x9000, I, false));
    assert!(!cpu.interrupt(&mut m, Interrupt::Irq), "kept out in the handler");
    cpu.step(&mut m);
    assert_eq!((cpu.p, cpu.pc, cpu.s), before);
    assert!(cpu.interrupt(&mut m, Interrupt::Irq));
    assert_eq!(cpu.pc, 0xA000);
}
