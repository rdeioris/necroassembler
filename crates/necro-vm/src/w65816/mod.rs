//! The 65816 on its own, an instruction at a time, with the cycles each one takes. There is no Super
//! Nintendo around it: it runs the tests of what Ghoul compiles. Checked against the published vectors
//! (tests/w65816_vectors.rs).

#[cfg(test)]
mod tests;

/// The 24-bit address space.
pub trait Bus {
    fn read(&mut self, at: u32) -> u8;
    fn write(&mut self, at: u32, value: u8);
}

pub const N: u8 = 0x80;
pub const V: u8 = 0x40;
/// A is 8 bits wide.
pub const M: u8 = 0x20;
/// X and Y are 8 bits wide.
pub const X: u8 = 0x10;
pub const D: u8 = 0x08;
pub const I: u8 = 0x04;
pub const Z: u8 = 0x02;
pub const C: u8 = 0x01;

/// An interrupt from outside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Interrupt {
    Nmi,
    Irq,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cpu {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub pc: u16,
    /// The banks of the program and of the data.
    pub pbr: u8,
    pub dbr: u8,
    pub p: u8,
    /// Emulating a 6502.
    pub e: bool,
    /// After `STP`, and after `WAI` until an interrupt.
    pub stopped: bool,
    pub waiting: bool,
    pub cycles: u64,
}

/// Where an instruction's data is. The second byte of bank 0's wraps inside it.
#[derive(Clone, Copy)]
enum At {
    Zero(u16),
    Any(u32),
}

impl At {
    fn byte(self, n: u32) -> u32 {
        match self {
            At::Zero(at) => at.wrapping_add(n as u16) as u32,
            At::Any(at) => (at + n) & 0xFF_FFFF,
        }
    }
}

impl Cpu {
    /// As after a reset, from the vector.
    pub fn new(bus: &mut impl Bus) -> Cpu {
        let pc = bus.read(0xFFFC) as u16 | (bus.read(0xFFFD) as u16) << 8;
        Cpu {
            a: 0,
            x: 0,
            y: 0,
            s: 0x1FF,
            d: 0,
            pc,
            pbr: 0,
            dbr: 0,
            p: M | X | I,
            e: true,
            stopped: false,
            waiting: false,
            cycles: 0,
        }
    }

    /// The address of the next instruction.
    pub fn at(&self) -> u32 {
        (self.pbr as u32) << 16 | self.pc as u32
    }

    fn flag(&self, bit: u8) -> bool {
        self.p & bit != 0
    }

    fn set(&mut self, bit: u8, on: bool) {
        self.p = if on { self.p | bit } else { self.p & !bit };
    }

    /// Changes the flags, and what the widths change with them.
    pub fn set_p(&mut self, p: u8) {
        self.p = if self.e { p | M | X } else { p };
        if self.flag(X) {
            self.x &= 0xFF;
            self.y &= 0xFF;
        }
    }

    // ---------------------------------------------------------------------------------- the bus

    fn idle(&mut self, cycles: u64) {
        self.cycles += cycles;
    }

    fn read(&mut self, bus: &mut impl Bus, at: u32) -> u8 {
        self.cycles += 1;
        bus.read(at)
    }

    fn write(&mut self, bus: &mut impl Bus, at: u32, v: u8) {
        self.cycles += 1;
        bus.write(at, v);
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let v = self.read(bus, self.at());
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self, bus: &mut impl Bus) -> u16 {
        self.fetch(bus) as u16 | (self.fetch(bus) as u16) << 8
    }

    fn load(&mut self, bus: &mut impl Bus, at: At, wide: bool) -> u16 {
        let low = self.read(bus, at.byte(0)) as u16;
        low | if wide { (self.read(bus, at.byte(1)) as u16) << 8 } else { 0 }
    }

    fn store(&mut self, bus: &mut impl Bus, at: At, v: u16, wide: bool) {
        self.write(bus, at.byte(0), v as u8);
        if wide {
            self.write(bus, at.byte(1), (v >> 8) as u8);
        }
    }

    /// The 6502's own pushes stay in page 1 while it is emulated. Those of the new instructions don't, and
    /// `page` puts the pointer back after them.
    fn push(&mut self, bus: &mut impl Bus, v: u8) {
        self.write(bus, self.s as u32, v);
        self.s = self.s.wrapping_sub(1);
        self.page();
    }

    fn pull(&mut self, bus: &mut impl Bus) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.page();
        self.read(bus, self.s as u32)
    }

    fn push_new(&mut self, bus: &mut impl Bus, v: u8) {
        self.write(bus, self.s as u32, v);
        self.s = self.s.wrapping_sub(1);
    }

    fn pull_new(&mut self, bus: &mut impl Bus) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.read(bus, self.s as u32)
    }

    fn page(&mut self) {
        if self.e {
            self.s = 0x100 | self.s & 0xFF;
        }
    }

    fn push16(&mut self, bus: &mut impl Bus, v: u16) {
        self.push(bus, (v >> 8) as u8);
        self.push(bus, v as u8);
    }

    fn pull16(&mut self, bus: &mut impl Bus) -> u16 {
        self.pull(bus) as u16 | (self.pull(bus) as u16) << 8
    }

    fn push16_new(&mut self, bus: &mut impl Bus, v: u16) {
        self.push_new(bus, (v >> 8) as u8);
        self.push_new(bus, v as u8);
        self.page();
    }

    // ------------------------------------------------------------------------------- addressing

    /// The direct page's offset: it costs a cycle when the page isn't aligned.
    fn offset(&mut self, bus: &mut impl Bus) -> u16 {
        let n = self.fetch(bus) as u16;
        if self.d & 0xFF != 0 {
            self.idle(1);
        }
        n
    }

    /// An address in the direct page, which wraps in it as the 6502's page zero does when it can.
    fn direct(&self, n: u16, index: u16) -> u16 {
        if self.e && self.d & 0xFF == 0 {
            self.d | n.wrapping_add(index) & 0xFF
        } else {
            self.d.wrapping_add(n).wrapping_add(index)
        }
    }

    /// The pointer at `n` in the direct page.
    fn pointer(&mut self, bus: &mut impl Bus, n: u16, index: u16) -> u16 {
        let (low, high) = (self.direct(n, index), self.direct(n, index.wrapping_add(1)));
        self.read(bus, low as u32) as u16 | (self.read(bus, high as u32) as u16) << 8
    }

    fn far_pointer(&mut self, bus: &mut impl Bus) -> u32 {
        let n = self.offset(bus);
        let at = self.d.wrapping_add(n);
        let low = self.load(bus, At::Zero(at), true) as u32;
        low | (self.read(bus, at.wrapping_add(2) as u32) as u32) << 16
    }

    fn data(&self, at: u16) -> u32 {
        (self.dbr as u32) << 16 | at as u32
    }

    /// Adds an index to an address: reading costs a cycle more past a page or with a 16-bit index, and
    /// writing always does.
    fn indexed(&mut self, at: u32, index: u16, writes: bool) -> At {
        let sum = at + index as u32;
        if writes || !self.flag(X) || at >> 8 != sum >> 8 {
            self.idle(1);
        }
        At::Any(sum & 0xFF_FFFF)
    }

    /// The modes of the eight instructions that take them all, by the low five bits of their opcode.
    fn mode(&mut self, bus: &mut impl Bus, op: u8, writes: bool) -> At {
        match op & 0x1F {
            0x01 => {
                let n = self.offset(bus);
                self.idle(1);
                let at = self.pointer(bus, n, self.x);
                At::Any(self.data(at))
            }
            0x03 => {
                let n = self.fetch(bus) as u16;
                self.idle(1);
                At::Zero(self.s.wrapping_add(n))
            }
            0x04..=0x06 => {
                let n = self.offset(bus);
                At::Zero(self.d.wrapping_add(n))
            }
            0x07 => At::Any(self.far_pointer(bus)),
            0x0C..=0x0E => {
                let at = self.fetch16(bus);
                At::Any(self.data(at))
            }
            0x0F | 0x1F => {
                let at = self.fetch16(bus) as u32 | (self.fetch(bus) as u32) << 16;
                At::Any((at + if op & 0x10 != 0 { self.x as u32 } else { 0 }) & 0xFF_FFFF)
            }
            0x11 | 0x12 => {
                let n = self.offset(bus);
                let at = self.pointer(bus, n, 0);
                let at = self.data(at);
                if op & 0x1F == 0x12 {
                    At::Any(at)
                } else {
                    self.indexed(at, self.y, writes)
                }
            }
            0x13 => {
                let n = self.fetch(bus) as u16;
                self.idle(1);
                let at = self.load(bus, At::Zero(self.s.wrapping_add(n)), true);
                self.idle(1);
                At::Any((self.data(at) + self.y as u32) & 0xFF_FFFF)
            }
            0x14..=0x16 => self.direct_indexed(bus, self.x),
            0x17 => {
                let at = self.far_pointer(bus);
                At::Any((at + self.y as u32) & 0xFF_FFFF)
            }
            0x19 => self.absolute_indexed(bus, self.y, writes),
            0x1C..=0x1E => self.absolute_indexed(bus, self.x, writes),
            _ => unreachable!("{op:02X} has no such mode"),
        }
    }

    fn direct_indexed(&mut self, bus: &mut impl Bus, index: u16) -> At {
        let n = self.offset(bus);
        self.idle(1);
        At::Zero(self.direct(n, index))
    }

    fn absolute_indexed(&mut self, bus: &mut impl Bus, index: u16, writes: bool) -> At {
        let at = self.fetch16(bus);
        self.indexed(self.data(at), index, writes)
    }

    fn immediate(&mut self, bus: &mut impl Bus, wide: bool) -> u16 {
        if wide {
            self.fetch16(bus)
        } else {
            self.fetch(bus) as u16
        }
    }

    // ------------------------------------------------------------------------------- arithmetic

    fn nz(&mut self, v: u16, wide: bool) {
        let (sign, mask) = if wide { (0x8000, 0xFFFF) } else { (0x80, 0xFF) };
        self.set(N, v & sign != 0);
        self.set(Z, v & mask == 0);
    }

    fn set_a(&mut self, v: u16) {
        let wide = !self.flag(M);
        self.a = if wide { v } else { self.a & 0xFF00 | v & 0xFF };
        self.nz(v, wide);
    }

    fn index(&mut self, v: u16) -> u16 {
        let wide = !self.flag(X);
        self.nz(v, wide);
        if wide {
            v
        } else {
            v & 0xFF
        }
    }

    fn add(&mut self, v: u16, subtract: bool) {
        let wide = !self.flag(M);
        let (digits, mask) = if wide { (4, 0xFFFF) } else { (2, 0xFF) };
        let (a, b) = ((self.a & mask) as i32, (if subtract { !v } else { v } & mask) as i32);
        let mut carry = self.flag(C) as i32;
        let mut sum = 0;
        let mut signed = a + b + carry;
        if self.flag(D) {
            for n in 0..digits {
                let at = 4 * n;
                let mut digit = (a >> at & 15) + (b >> at & 15) + carry;
                if n == digits - 1 {
                    signed = digit << at | sum;
                }
                match subtract {
                    false if digit > 9 => digit += 6,
                    true if digit <= 15 => digit -= 6,
                    _ => {}
                }
                carry = (digit > 15) as i32;
                sum |= (digit & 15) << at;
            }
        } else {
            sum = signed;
            carry = (sum > mask as i32) as i32;
        }
        let sign = mask as i32 / 2 + 1;
        self.set(V, !(a ^ b) & (a ^ signed) & sign != 0);
        self.set(C, carry != 0);
        self.set_a(sum as u16);
    }

    fn compare(&mut self, a: u16, v: u16, wide: bool) {
        let mask = if wide { 0xFFFF } else { 0xFF };
        self.set(C, a & mask >= v);
        self.nz((a & mask).wrapping_sub(v), wide);
    }

    /// The shifts, `INC` and `DEC`, by the opcode's high bits.
    fn modify(&mut self, op: u8, v: u16) -> u16 {
        let wide = !self.flag(M);
        let sign = if wide { 0x8000 } else { 0x80 };
        let carry = self.flag(C) as u16;
        let out = match op >> 5 {
            0 | 1 => {
                self.set(C, v & sign != 0);
                v << 1 | if op >> 5 == 1 { carry } else { 0 }
            }
            2 | 3 => {
                self.set(C, v & 1 != 0);
                v >> 1 | if op >> 5 == 3 { carry * sign } else { 0 }
            }
            6 => v.wrapping_sub(1),
            _ => v.wrapping_add(1),
        };
        self.nz(out, wide);
        out
    }

    fn change(&mut self, bus: &mut impl Bus, at: At, f: impl Fn(&mut Cpu, u16) -> u16) {
        let wide = !self.flag(M);
        let v = self.load(bus, at, wide);
        self.idle(1);
        let v = f(self, v);
        self.store(bus, at, v, wide);
    }

    fn branch(&mut self, bus: &mut impl Bus, taken: bool) {
        let by = self.fetch(bus) as i8;
        if taken {
            let to = self.pc.wrapping_add(by as u16);
            self.idle(1 + (self.e && to >> 8 != self.pc >> 8) as u64);
            self.pc = to;
        }
    }

    fn enter(&mut self, bus: &mut impl Bus, vector: u16, pushed: u8) {
        if !self.e {
            self.push(bus, self.pbr);
        }
        self.push16(bus, self.pc);
        self.push(bus, pushed);
        self.set(I, true);
        self.set(D, false);
        self.pbr = 0;
        self.pc = self.load(bus, At::Zero(vector), true);
    }

    /// Takes an interrupt, unless it is an IRQ that is kept out. True if it did.
    pub fn interrupt(&mut self, bus: &mut impl Bus, which: Interrupt) -> bool {
        self.waiting = false;
        if self.stopped || which == Interrupt::Irq && self.flag(I) {
            return false;
        }
        self.idle(2);
        let vector = match (which, self.e) {
            (Interrupt::Nmi, false) => 0xFFEA,
            (Interrupt::Irq, false) => 0xFFEE,
            (Interrupt::Nmi, true) => 0xFFFA,
            (Interrupt::Irq, true) => 0xFFFE,
        };
        let pushed = if self.e { self.p & !X } else { self.p };
        self.enter(bus, vector, pushed);
        true
    }

    // ------------------------------------------------------------------------------ instructions

    /// Runs one instruction. `MVN` and `MVP` move one byte, and come again for the next.
    pub fn step(&mut self, bus: &mut impl Bus) {
        if self.stopped || self.waiting {
            return self.idle(1);
        }
        let op = self.fetch(bus);
        let (wide, wide_x) = (!self.flag(M), !self.flag(X));
        match op {
            // BIT #
            0x89 => {
                let v = self.immediate(bus, wide);
                let a = if wide { self.a } else { self.a & 0xFF };
                self.set(Z, a & v == 0);
            }
            // ORA AND EOR ADC STA LDA CMP SBC
            _ if op & 1 == 1 && op & 0x0F != 0x0B => {
                let stores = op >> 5 == 4;
                let v = if op & 0x1F == 0x09 {
                    self.immediate(bus, wide)
                } else {
                    let at = self.mode(bus, op, stores);
                    if stores {
                        return self.store(bus, at, self.a, wide);
                    }
                    self.load(bus, at, wide)
                };
                self.operate(op, v, wide);
            }
            // the same, (d)
            _ if op & 0x1F == 0x12 => {
                let at = self.mode(bus, op, op >> 5 == 4);
                if op >> 5 == 4 {
                    return self.store(bus, at, self.a, wide);
                }
                let v = self.load(bus, at, wide);
                self.operate(op, v, wide);
            }
            // ASL ROL LSR ROR, and DEC INC
            0x06 | 0x26 | 0x46 | 0x66 | 0xC6 | 0xE6 | 0x0E | 0x2E | 0x4E | 0x6E | 0xCE | 0xEE | 0x16 | 0x36 | 0x56
            | 0x76 | 0xD6 | 0xF6 | 0x1E | 0x3E | 0x5E | 0x7E | 0xDE | 0xFE => {
                let at = self.mode(bus, op, true);
                self.change(bus, at, |cpu, v| cpu.modify(op, v));
            }
            0x0A | 0x2A | 0x4A | 0x6A | 0x1A | 0x3A => {
                self.idle(1);
                let a = if wide { self.a } else { self.a & 0xFF };
                let out = self.modify([op, 0xE0, 0xC0][(op >> 4 & 1) as usize * (1 + (op >> 5) as usize)], a);
                self.set_a(out);
            }
            // TSB TRB
            0x04 | 0x0C | 0x14 | 0x1C => {
                let at = if op & 8 == 0 {
                    let n = self.offset(bus);
                    At::Zero(self.d.wrapping_add(n))
                } else {
                    let at = self.fetch16(bus);
                    At::Any(self.data(at))
                };
                self.change(bus, at, |cpu, v| {
                    let a = if wide { cpu.a } else { cpu.a & 0xFF };
                    cpu.set(Z, a & v == 0);
                    if op & 0x10 == 0 {
                        v | a
                    } else {
                        v & !a
                    }
                });
            }
            // BIT
            0x24 | 0x2C | 0x34 | 0x3C => {
                let at = self.mode(bus, op, false);
                let v = self.load(bus, at, wide);
                let (a, top) = if wide { (self.a, v >> 8) } else { (self.a & 0xFF, v) };
                self.p = self.p & !(N | V) | top as u8 & (N | V);
                self.set(Z, a & v == 0);
            }
            // STZ
            0x64 | 0x74 | 0x9C | 0x9E => {
                let at = match op {
                    0x64 => self.mode(bus, 0x04, true),
                    0x74 => self.mode(bus, 0x14, true),
                    0x9C => self.mode(bus, 0x0C, true),
                    _ => self.mode(bus, 0x1C, true),
                };
                self.store(bus, at, 0, wide);
            }
            // LDY LDX CPY CPX #
            0xA0 | 0xA2 | 0xC0 | 0xE0 => {
                let v = self.immediate(bus, wide_x);
                self.with_index(op, v, wide_x);
            }
            0xA4 | 0xAC | 0xB4 | 0xBC | 0xC4 | 0xCC | 0xE4 | 0xEC | 0xA6 | 0xAE => {
                let at = self.mode(bus, op, false);
                let v = self.load(bus, at, wide_x);
                self.with_index(op, v, wide_x);
            }
            0xB6 | 0xBE => {
                let at = if op == 0xB6 {
                    self.direct_indexed(bus, self.y)
                } else {
                    self.absolute_indexed(bus, self.y, false)
                };
                let v = self.load(bus, at, wide_x);
                self.with_index(op, v, wide_x);
            }
            // STY STX
            0x84 | 0x8C | 0x94 | 0x86 | 0x8E | 0x96 => {
                let at = if op == 0x96 { self.direct_indexed(bus, self.y) } else { self.mode(bus, op, true) };
                let v = if op & 2 == 0 { self.y } else { self.x };
                self.store(bus, at, v, wide_x);
            }
            0x88 | 0xC8 | 0xCA | 0xE8 => {
                self.idle(1);
                let by = if matches!(op, 0x88 | 0xCA) { 0xFFFF } else { 1 };
                if matches!(op, 0x88 | 0xC8) {
                    self.y = self.index(self.y.wrapping_add(by));
                } else {
                    self.x = self.index(self.x.wrapping_add(by));
                }
            }
            // moves between registers
            0xAA | 0xA8 | 0xBA | 0x9B | 0xBB => {
                self.idle(1);
                let v = match op {
                    0xAA | 0xA8 => self.a,
                    0xBA => self.s,
                    0x9B => self.x,
                    _ => self.y,
                };
                let v = self.index(v);
                match op {
                    0xA8 | 0x9B => self.y = v,
                    _ => self.x = v,
                }
            }
            0x8A => {
                self.idle(1);
                self.set_a(self.x);
            }
            0x98 => {
                self.idle(1);
                self.set_a(self.y);
            }
            0x9A | 0x1B => {
                self.idle(1);
                self.s = if op == 0x9A { self.x } else { self.a };
                self.page();
            }
            0x3B => {
                self.idle(1);
                self.a = self.s;
                self.nz(self.a, true);
            }
            0x5B => {
                self.idle(1);
                self.d = self.a;
                self.nz(self.a, true);
            }
            0x7B => {
                self.idle(1);
                self.a = self.d;
                self.nz(self.a, true);
            }
            0xEB => {
                self.idle(2);
                self.a = self.a.swap_bytes();
                self.nz(self.a, false);
            }
            // the flags
            0x18 | 0x38 | 0x58 | 0x78 | 0xB8 | 0xD8 | 0xF8 => {
                self.idle(1);
                let (bit, on) = match op {
                    0x18 | 0x38 => (C, op == 0x38),
                    0x58 | 0x78 => (I, op == 0x78),
                    0xB8 => (V, false),
                    _ => (D, op == 0xF8),
                };
                self.set(bit, on);
            }
            0xC2 | 0xE2 => {
                let v = self.fetch(bus);
                self.idle(1);
                self.set_p(if op == 0xE2 { self.p | v } else { self.p & !v });
            }
            0xFB => {
                self.idle(1);
                let carry = self.flag(C);
                self.set(C, self.e);
                self.e = carry;
                self.set_p(self.p);
                self.page();
            }
            // the stack
            0x08 => {
                self.idle(1);
                self.push(bus, self.p);
            }
            0x28 => {
                self.idle(2);
                let p = self.pull(bus);
                self.set_p(p);
            }
            0x48 | 0xDA | 0x5A => {
                self.idle(1);
                let (v, wide) = match op {
                    0x48 => (self.a, wide),
                    0xDA => (self.x, wide_x),
                    _ => (self.y, wide_x),
                };
                if wide {
                    self.push16(bus, v);
                } else {
                    self.push(bus, v as u8);
                }
            }
            0x68 | 0xFA | 0x7A => {
                self.idle(2);
                let wide = if op == 0x68 { wide } else { wide_x };
                let v = if wide { self.pull16(bus) } else { self.pull(bus) as u16 };
                match op {
                    0x68 => self.set_a(v),
                    0xFA => self.x = self.index(v),
                    _ => self.y = self.index(v),
                }
            }
            0x8B | 0x4B => {
                self.idle(1);
                self.push(bus, if op == 0x8B { self.dbr } else { self.pbr });
            }
            0xAB => {
                self.idle(2);
                self.dbr = self.pull_new(bus);
                self.page();
                self.nz(self.dbr as u16, false);
            }
            0x0B => {
                self.idle(1);
                self.push16_new(bus, self.d);
            }
            0x2B => {
                self.idle(2);
                self.d = self.pull_new(bus) as u16 | (self.pull_new(bus) as u16) << 8;
                self.page();
                self.nz(self.d, true);
            }
            // PEA PEI PER
            0xF4 => {
                let v = self.fetch16(bus);
                self.push16_new(bus, v);
            }
            0xD4 => {
                let n = self.offset(bus);
                let v = self.load(bus, At::Zero(self.d.wrapping_add(n)), true);
                self.push16_new(bus, v);
            }
            0x62 => {
                let by = self.fetch16(bus);
                self.idle(1);
                self.push16_new(bus, self.pc.wrapping_add(by));
            }
            // branches and jumps
            0x10 | 0x30 => self.branch(bus, self.flag(N) == (op == 0x30)),
            0x50 | 0x70 => self.branch(bus, self.flag(V) == (op == 0x70)),
            0x90 | 0xB0 => self.branch(bus, self.flag(C) == (op == 0xB0)),
            0xD0 | 0xF0 => self.branch(bus, self.flag(Z) == (op == 0xF0)),
            0x80 => self.branch(bus, true),
            0x82 => {
                let by = self.fetch16(bus);
                self.idle(1);
                self.pc = self.pc.wrapping_add(by);
            }
            0x4C => self.pc = self.fetch16(bus),
            0x5C => {
                let to = self.fetch16(bus);
                self.pbr = self.fetch(bus);
                self.pc = to;
            }
            0x6C | 0xDC => {
                let at = self.fetch16(bus);
                let to = self.load(bus, At::Zero(at), true);
                if op == 0xDC {
                    self.pbr = self.read(bus, at.wrapping_add(2) as u32);
                }
                self.pc = to;
            }
            0x7C | 0xFC => {
                let low = self.fetch(bus) as u16;
                if op == 0xFC {
                    // the address pushed is that of the last byte, not read yet
                    self.push_new(bus, (self.pc >> 8) as u8);
                    self.push_new(bus, self.pc as u8);
                }
                let at = (low | (self.fetch(bus) as u16) << 8).wrapping_add(self.x);
                self.idle(1);
                let bank = (self.pbr as u32) << 16;
                let low = self.read(bus, bank | at as u32) as u16;
                self.pc = low | (self.read(bus, bank | at.wrapping_add(1) as u32) as u16) << 8;
                self.page();
            }
            0x20 => {
                let to = self.fetch16(bus);
                self.idle(1);
                self.push16(bus, self.pc.wrapping_sub(1));
                self.pc = to;
            }
            0x22 => {
                let to = self.fetch16(bus);
                self.push_new(bus, self.pbr);
                self.idle(1);
                let bank = self.fetch(bus);
                self.push16_new(bus, self.pc.wrapping_sub(1));
                (self.pbr, self.pc) = (bank, to);
            }
            0x60 => {
                self.idle(3);
                self.pc = self.pull16(bus).wrapping_add(1);
            }
            0x6B => {
                self.idle(2);
                let to = self.pull_new(bus) as u16 | (self.pull_new(bus) as u16) << 8;
                self.pbr = self.pull_new(bus);
                self.page();
                self.pc = to.wrapping_add(1);
            }
            0x40 => {
                self.idle(2);
                let p = self.pull(bus);
                self.set_p(p);
                self.pc = self.pull16(bus);
                if !self.e {
                    self.pbr = self.pull(bus);
                }
            }
            // BRK COP
            0x00 | 0x02 => {
                self.fetch(bus);
                let vector = match (op, self.e) {
                    (0, false) => 0xFFE6,
                    (0, true) => 0xFFFE,
                    (_, false) => 0xFFE4,
                    (_, true) => 0xFFF4,
                };
                self.enter(bus, vector, self.p);
            }
            // MVP MVN
            0x44 | 0x54 => {
                self.dbr = self.fetch(bus);
                let from = (self.fetch(bus) as u32) << 16;
                let v = self.read(bus, from | self.x as u32);
                self.write(bus, self.data(self.y), v);
                self.idle(2);
                let by = if op == 0x54 { 1 } else { 0xFFFF };
                let mask = if wide_x { 0xFFFF } else { 0xFF };
                self.x = self.x.wrapping_add(by) & mask;
                self.y = self.y.wrapping_add(by) & mask;
                self.a = self.a.wrapping_sub(1);
                if self.a != 0xFFFF {
                    self.pc = self.pc.wrapping_sub(3);
                }
            }
            0xEA => self.idle(1),
            0x42 => {
                self.fetch(bus);
            }
            0xCB => {
                self.idle(2);
                self.waiting = true;
            }
            0xDB => {
                self.idle(2);
                self.stopped = true;
            }
            _ => unreachable!("opcode {op:02X}"),
        }
    }

    fn operate(&mut self, op: u8, v: u16, wide: bool) {
        match op >> 5 {
            0 => self.set_a(self.a | v),
            1 => self.set_a(self.a & v),
            2 => self.set_a(self.a ^ v),
            3 => self.add(v, false),
            5 => self.set_a(v),
            6 => self.compare(self.a, v, wide),
            _ => self.add(v, true),
        }
    }

    /// Loads X or Y, or compares it.
    fn with_index(&mut self, op: u8, v: u16, wide: bool) {
        match (op >> 5, op & 2) {
            (5, 0) => self.y = self.index(v),
            (5, _) => self.x = self.index(v),
            (6, _) => self.compare(self.y, v, wide),
            _ => self.compare(self.x, v, wide),
        }
    }
}
