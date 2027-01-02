//! The Game Boy's CPU (SM83, in the LR35902) on its own, an instruction at a time, with the cycles each one
//! takes. There is no Game Boy around it: it runs the tests of what Ghoul compiles.

#[cfg(test)]
mod tests;

/// The 16-bit address space.
pub trait Bus {
    fn read(&mut self, at: u16) -> u8;
    fn write(&mut self, at: u16, value: u8);
}

pub const Z: u8 = 0x80;
pub const N: u8 = 0x40;
pub const H: u8 = 0x20;
pub const C: u8 = 0x10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cpu {
    /// B, C, D, E, H, L, the flags and A, in the order instructions number them.
    pub r: [u8; 8],
    pub sp: u16,
    pub pc: u16,
    /// Interrupts are taken, and will be after the next instruction.
    pub ime: bool,
    pub ime_next: bool,
    /// After `HALT`, until an interrupt, and after `STOP`.
    pub halted: bool,
    pub stopped: bool,
    /// Machine cycles, of four clocks each.
    pub cycles: u64,
}

pub const A: usize = 7;
pub const F: usize = 6;

impl Cpu {
    /// As the boot ROM leaves it.
    pub fn new() -> Cpu {
        Cpu { sp: 0xFFFE, pc: 0x100, ..Cpu::default() }
    }

    /// The pair that starts at a register: BC, DE, HL or FA.
    pub fn pair(&self, i: usize) -> u16 {
        u16::from_be_bytes([self.r[i], self.r[i + 1]])
    }

    fn set_pair(&mut self, i: usize, v: u16) {
        [self.r[i], self.r[i + 1]] = v.to_be_bytes();
    }

    fn read(&mut self, bus: &mut impl Bus, at: u16) -> u8 {
        self.cycles += 1;
        bus.read(at)
    }

    fn write(&mut self, bus: &mut impl Bus, at: u16, v: u8) {
        self.cycles += 1;
        bus.write(at, v);
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let v = self.read(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.fetch(bus);
        u16::from_le_bytes([low, self.fetch(bus)])
    }

    fn push(&mut self, bus: &mut impl Bus, v: u16) {
        self.cycles += 1;
        for b in v.to_be_bytes() {
            self.sp = self.sp.wrapping_sub(1);
            self.write(bus, self.sp, b);
        }
    }

    fn pop(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.read(bus, self.sp);
        let high = self.read(bus, self.sp.wrapping_add(1));
        self.sp = self.sp.wrapping_add(2);
        u16::from_le_bytes([low, high])
    }

    /// An operand of eight bits: a register, or 6 for the memory at HL.
    fn get(&mut self, bus: &mut impl Bus, i: usize) -> u8 {
        if i == 6 {
            self.read(bus, self.pair(4))
        } else {
            self.r[i]
        }
    }

    fn set(&mut self, bus: &mut impl Bus, i: usize, v: u8) {
        if i == 6 {
            self.write(bus, self.pair(4), v)
        } else {
            self.r[i] = v
        }
    }

    fn flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.r[F] = z as u8 * Z | n as u8 * N | h as u8 * H | c as u8 * C;
    }

    fn carry(&self) -> bool {
        self.r[F] & C != 0
    }

    fn holds(&self, cc: u8) -> bool {
        let flag = if cc & 2 == 0 { Z } else { C };
        (self.r[F] & flag != 0) == (cc & 1 != 0)
    }

    fn alu(&mut self, op: u8, v: u8) {
        let a = self.r[A];
        let c = (matches!(op, 1 | 3) && self.carry()) as u8;
        let result = match op {
            0 | 1 => {
                let sum = a as u16 + v as u16 + c as u16;
                self.flags(sum as u8 == 0, false, (a & 15) + (v & 15) + c > 15, sum > 255);
                sum as u8
            }
            4 => a & v,
            5 => a ^ v,
            6 => a | v,
            _ => {
                let left = a.wrapping_sub(v).wrapping_sub(c);
                let borrow = (v as u16 + c as u16) > a as u16;
                self.flags(left == 0, true, (v & 15) + c > a & 15, borrow);
                left
            }
        };
        if (4..7).contains(&op) {
            self.flags(result == 0, false, op == 4, false);
        }
        if op != 7 {
            self.r[A] = result;
        }
    }

    fn rotate(&mut self, op: u8, v: u8) -> u8 {
        let old = self.carry() as u8;
        let (result, out) = match op {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | old, v >> 7),
            3 => (v >> 1 | old << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | v & 0x80, v & 1),
            6 => (v.rotate_left(4), 0),
            _ => (v >> 1, v & 1),
        };
        self.flags(result == 0, false, false, out != 0);
        result
    }

    /// Goes to a handler, as the hardware does when it takes an interrupt.
    pub fn interrupt(&mut self, bus: &mut impl Bus, vector: u16) {
        (self.ime, self.ime_next, self.halted) = (false, false, false);
        self.cycles += 2;
        self.push(bus, self.pc);
        self.pc = vector;
    }

    /// Runs one instruction.
    pub fn step(&mut self, bus: &mut impl Bus) {
        if self.halted || self.stopped {
            self.cycles += 1;
            return;
        }
        let enable = self.ime_next;
        let op = self.fetch(bus);
        self.run(bus, op);
        // `EI` works after the instruction that follows it, unless that is `DI`
        if enable && op != 0xF3 {
            self.ime = true;
            self.ime_next = false;
        }
    }

    fn sp_plus(&mut self, bus: &mut impl Bus) -> u16 {
        let n = self.fetch(bus);
        let (low, sp) = (self.sp as u8, self.sp);
        self.flags(false, false, (low & 15) + (n & 15) > 15, low as u16 + n as u16 > 255);
        sp.wrapping_add(n as i8 as u16)
    }

    fn run(&mut self, bus: &mut impl Bus, op: u8) {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        // the pair an instruction names, where the last is SP
        let p = (op >> 4 & 3) as usize;
        match (x, z) {
            (1, _) if op == 0x76 => self.halted = true,
            (1, _) => {
                let v = self.get(bus, z as usize);
                self.set(bus, y as usize, v);
            }
            (2, _) => {
                let v = self.get(bus, z as usize);
                self.alu(y, v);
            }
            (0, 0) => match y {
                0 => {}
                1 => {
                    let at = self.fetch16(bus);
                    let [low, high] = self.sp.to_le_bytes();
                    self.write(bus, at, low);
                    self.write(bus, at.wrapping_add(1), high);
                }
                2 => {
                    self.fetch(bus);
                    self.stopped = true;
                }
                _ => {
                    let by = self.fetch(bus) as i8;
                    if y == 3 || self.holds(y - 4) {
                        self.cycles += 1;
                        self.pc = self.pc.wrapping_add(by as u16);
                    }
                }
            },
            (0, 1) => {
                let wide = |cpu: &Cpu| if p == 3 { cpu.sp } else { cpu.pair(2 * p) };
                if y & 1 == 0 {
                    let v = self.fetch16(bus);
                    if p == 3 {
                        self.sp = v
                    } else {
                        self.set_pair(2 * p, v)
                    }
                } else {
                    let (a, b) = (self.pair(4), wide(self));
                    self.cycles += 1;
                    let zero = self.r[F] & Z != 0;
                    self.flags(zero, false, (a & 0xFFF) + (b & 0xFFF) > 0xFFF, a as u32 + b as u32 > 0xFFFF);
                    self.set_pair(4, a.wrapping_add(b));
                }
            }
            (0, 2) => {
                let at = self.pair(if p < 2 { 2 * p } else { 4 });
                if y & 1 == 0 {
                    self.write(bus, at, self.r[A]);
                } else {
                    self.r[A] = self.read(bus, at);
                }
                match p {
                    2 => self.set_pair(4, at.wrapping_add(1)),
                    3 => self.set_pair(4, at.wrapping_sub(1)),
                    _ => {}
                }
            }
            (0, 3) => {
                let by = if y & 1 == 0 { 1 } else { 0xFFFF };
                self.cycles += 1;
                if p == 3 {
                    self.sp = self.sp.wrapping_add(by)
                } else {
                    self.set_pair(2 * p, self.pair(2 * p).wrapping_add(by))
                }
            }
            (0, 4 | 5) => {
                let v = self.get(bus, y as usize);
                let (new, half) =
                    if z == 4 { (v.wrapping_add(1), v & 15 == 15) } else { (v.wrapping_sub(1), v & 15 == 0) };
                self.flags(new == 0, z == 5, half, self.carry());
                self.set(bus, y as usize, new);
            }
            (0, 6) => {
                let v = self.fetch(bus);
                self.set(bus, y as usize, v);
            }
            (0, _) => match y {
                0..=3 => {
                    self.r[A] = self.rotate(y, self.r[A]);
                    self.r[F] &= C;
                }
                4 => {
                    let (a, f) = (self.r[A], self.r[F]);
                    let mut by = 0;
                    let mut carry = f & C != 0;
                    if f & H != 0 || f & N == 0 && a & 15 > 9 {
                        by = 6;
                    }
                    if carry || f & N == 0 && a > 0x99 {
                        by |= 0x60;
                        carry = true;
                    }
                    self.r[A] = if f & N != 0 { a.wrapping_sub(by) } else { a.wrapping_add(by) };
                    self.flags(self.r[A] == 0, f & N != 0, false, carry);
                }
                5 => {
                    self.r[A] = !self.r[A];
                    self.r[F] |= N | H;
                }
                6 => self.r[F] = self.r[F] & Z | C,
                _ => self.r[F] = (self.r[F] & (Z | C)) ^ C,
            },
            _ => self.high(bus, op, y, z),
        }
    }

    /// The instructions from $C0.
    fn high(&mut self, bus: &mut impl Bus, op: u8, y: u8, z: u8) {
        match op {
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                self.cycles += 1;
                if self.holds(y) {
                    self.pc = self.pop(bus);
                    self.cycles += 1;
                }
            }
            0xC9 | 0xD9 => {
                self.pc = self.pop(bus);
                self.cycles += 1;
                self.ime |= op == 0xD9;
            }
            0xC1 | 0xD1 | 0xE1 => {
                let v = self.pop(bus);
                self.set_pair((op >> 4 & 3) as usize * 2, v);
            }
            0xF1 => {
                let [a, f] = self.pop(bus).to_be_bytes();
                (self.r[A], self.r[F]) = (a, f & 0xF0);
            }
            0xC5 | 0xD5 | 0xE5 => self.push(bus, self.pair((op >> 4 & 3) as usize * 2)),
            0xF5 => self.push(bus, u16::from_be_bytes([self.r[A], self.r[F]])),
            0xC2 | 0xCA | 0xD2 | 0xDA | 0xC3 => {
                let to = self.fetch16(bus);
                if op == 0xC3 || self.holds(y) {
                    self.pc = to;
                    self.cycles += 1;
                }
            }
            0xC4 | 0xCC | 0xD4 | 0xDC | 0xCD => {
                let to = self.fetch16(bus);
                if op == 0xCD || self.holds(y) {
                    self.push(bus, self.pc);
                    self.pc = to;
                }
            }
            0xE9 => self.pc = self.pair(4),
            0xE0 | 0xF0 | 0xE2 | 0xF2 | 0xEA | 0xFA => {
                let at = match op & 15 {
                    0 => 0xFF00 | self.fetch(bus) as u16,
                    2 => 0xFF00 | self.r[1] as u16,
                    _ => self.fetch16(bus),
                };
                if op < 0xF0 {
                    self.write(bus, at, self.r[A]);
                } else {
                    self.r[A] = self.read(bus, at);
                }
            }
            0xE8 => {
                self.sp = self.sp_plus(bus);
                self.cycles += 2;
            }
            0xF8 => {
                let v = self.sp_plus(bus);
                self.set_pair(4, v);
                self.cycles += 1;
            }
            0xF9 => {
                self.sp = self.pair(4);
                self.cycles += 1;
            }
            0xF3 => (self.ime, self.ime_next) = (false, false),
            0xFB => self.ime_next = true,
            0xCB => {
                let op = self.fetch(bus);
                let (i, n) = ((op & 7) as usize, op >> 3 & 7);
                let v = self.get(bus, i);
                match op >> 6 {
                    0 => {
                        let v = self.rotate(n, v);
                        self.set(bus, i, v);
                    }
                    1 => self.flags(v >> n & 1 == 0, false, true, self.carry()),
                    2 => self.set(bus, i, v & !(1 << n)),
                    _ => self.set(bus, i, v | 1 << n),
                }
            }
            _ if z == 7 => {
                self.push(bus, self.pc);
                self.pc = (op & 0x38) as u16;
            }
            _ if z == 6 => {
                let v = self.fetch(bus);
                self.alu(y, v);
            }
            // the CPU hangs on those that don't exist
            _ => self.stopped = true,
        }
    }
}
