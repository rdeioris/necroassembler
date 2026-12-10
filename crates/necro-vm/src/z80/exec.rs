//! What the unprefixed instructions compute: the 8-bit and 16-bit ALU as pure functions from
//! operands and flags to a result and flags (so the CB, ED, DD and FD forms use them as they are),
//! and the register and condition helpers the opcode programs in `decode.rs` share. The `Do` steps
//! find their registers from `t.opcode`, the opcode the last M1 fetched.
//!
//! Flags follow *The Undocumented Z80 Documented*: S Z Y H X P/V N C, with Y (bit 5) and X (bit 3)
//! copied from the result (from the operand for CP; from A for SCF and CCF).

use super::Z80;

pub const S: u8 = 0x80;
pub const Z: u8 = 0x40;
pub const Y: u8 = 0x20;
pub const H: u8 = 0x10;
pub const X: u8 = 0x08;
pub const P: u8 = 0x04;
pub const N: u8 = 0x02;
pub const C: u8 = 0x01;

/// P/V as parity: set when the byte has an even number of 1 bits.
pub fn parity(v: u8) -> u8 {
    if v.count_ones() % 2 == 0 {
        P
    } else {
        0
    }
}

/// S, Z and the copies of bits 5 and 3 for a result.
pub fn szyx(v: u8) -> u8 {
    (v & (S | Y | X)) | if v == 0 { Z } else { 0 }
}

/// a + b + carry: the result and all the flags.
pub fn add8(a: u8, b: u8, carry: u8) -> (u8, u8) {
    let r = a as u16 + b as u16 + carry as u16;
    let res = r as u8;
    let mut f = szyx(res) | ((a ^ b ^ res) & H);
    if (a ^ res) & (b ^ res) & 0x80 != 0 {
        f |= P;
    }
    if r > 0xFF {
        f |= C;
    }
    (res, f)
}

/// a - b - carry: the result and all the flags.
pub fn sub8(a: u8, b: u8, carry: u8) -> (u8, u8) {
    let r = a as i16 - b as i16 - carry as i16;
    let res = r as u8;
    let mut f = szyx(res) | ((a ^ b ^ res) & H) | N;
    if (a ^ b) & (a ^ res) & 0x80 != 0 {
        f |= P;
    }
    if r < 0 {
        f |= C;
    }
    (res, f)
}

/// The ALU operation `op` (the opcode's bits 5-3: ADD ADC SUB SBC AND XOR OR CP) on A and `b`,
/// given F: the new A (unchanged for CP) and the new F.
pub fn alu(op: u8, a: u8, b: u8, f: u8) -> (u8, u8) {
    match op & 7 {
        0 => add8(a, b, 0),
        1 => add8(a, b, f & C),
        2 => sub8(a, b, 0),
        3 => sub8(a, b, f & C),
        4 => {
            let r = a & b;
            (r, szyx(r) | H | parity(r))
        }
        5 => {
            let r = a ^ b;
            (r, szyx(r) | parity(r))
        }
        6 => {
            let r = a | b;
            (r, szyx(r) | parity(r))
        }
        _ => {
            let (_, fl) = sub8(a, b, 0);
            (a, (fl & !(Y | X)) | (b & (Y | X)))
        }
    }
}

/// INC: C stays; P/V is the overflow from $7F.
pub fn inc8(v: u8, f: u8) -> (u8, u8) {
    let r = v.wrapping_add(1);
    let mut fl = (f & C) | szyx(r);
    if r & 0x0F == 0 {
        fl |= H;
    }
    if v == 0x7F {
        fl |= P;
    }
    (r, fl)
}

/// DEC: C stays; P/V is the overflow from $80.
pub fn dec8(v: u8, f: u8) -> (u8, u8) {
    let r = v.wrapping_sub(1);
    let mut fl = (f & C) | szyx(r) | N;
    if v & 0x0F == 0 {
        fl |= H;
    }
    if v == 0x80 {
        fl |= P;
    }
    (r, fl)
}

/// ADD HL,rr (and IX, IY): S Z P/V stay, H is the carry out of bit 11, C out of bit 15, Y and X
/// come from the high byte of the result.
pub fn add16(a: u16, b: u16, f: u8) -> (u16, u8) {
    let r = a as u32 + b as u32;
    let res = r as u16;
    let mut fl = (f & (S | Z | P)) | ((res >> 8) as u8 & (Y | X)) | (((a ^ b ^ res) >> 8) as u8 & H);
    if r > 0xFFFF {
        fl |= C;
    }
    (res, fl)
}

/// DAA: adjusts A after a BCD add or subtract (N tells which).
pub fn daa(a: u8, f: u8) -> (u8, u8) {
    let mut adjust = 0;
    let mut carry = f & C != 0;
    if f & H != 0 || a & 0x0F > 9 {
        adjust |= 0x06;
    }
    if carry || a > 0x99 {
        adjust |= 0x60;
        carry = true;
    }
    let sub = f & N != 0;
    let r = if sub { a.wrapping_sub(adjust) } else { a.wrapping_add(adjust) };
    let half = if sub { f & H != 0 && a & 0x0F < 6 } else { a & 0x0F > 9 };
    (r, szyx(r) | parity(r) | (f & N) | if half { H } else { 0 } | if carry { C } else { 0 })
}

/// RLCA, RRCA, RLA, RRA (`kind` 0-3, the opcode's bits 5-3): S Z P/V stay, H and N clear.
pub fn rot_acc(kind: u8, a: u8, f: u8) -> (u8, u8) {
    let (r, carry) = match kind & 3 {
        0 => (a.rotate_left(1), a >> 7),
        1 => (a.rotate_right(1), a & 1),
        2 => (a << 1 | (f & C), a >> 7),
        _ => (a >> 1 | (f & C) << 7, a & 1),
    };
    (r, (f & (S | Z | P)) | (r & (Y | X)) | carry)
}

impl Z80 {
    /// B C D E H L (index 6 is (HL), which is a memory cycle, not a register) A.
    pub fn reg8(&self, i: u8) -> u8 {
        match i & 7 {
            0 => (self.bc >> 8) as u8,
            1 => self.bc as u8,
            2 => (self.de >> 8) as u8,
            3 => self.de as u8,
            4 => (self.hl >> 8) as u8,
            5 => self.hl as u8,
            7 => self.a(),
            _ => unreachable!("(HL) is not a register"),
        }
    }

    pub fn set_reg8(&mut self, i: u8, v: u8) {
        let hi = |r: u16| (r & 0x00FF) | (v as u16) << 8;
        let lo = |r: u16| (r & 0xFF00) | v as u16;
        match i & 7 {
            0 => self.bc = hi(self.bc),
            1 => self.bc = lo(self.bc),
            2 => self.de = hi(self.de),
            3 => self.de = lo(self.de),
            4 => self.hl = hi(self.hl),
            5 => self.hl = lo(self.hl),
            7 => self.set_a(v),
            _ => unreachable!("(HL) is not a register"),
        }
    }

    /// BC DE HL SP (`i` 0-3), or with `af` AF in place of SP.
    pub fn reg16(&self, i: u8, af: bool) -> u16 {
        match i & 3 {
            0 => self.bc,
            1 => self.de,
            2 => self.hl,
            _ if af => self.af,
            _ => self.sp,
        }
    }

    pub fn set_reg16(&mut self, i: u8, v: u16, af: bool) {
        match i & 3 {
            0 => self.bc = v,
            1 => self.de = v,
            2 => self.hl = v,
            _ if af => self.af = v,
            _ => self.sp = v,
        }
    }

    /// Condition `cc` (the opcode's bits 5-3): NZ Z NC C PO PE P M.
    pub fn cond(&self, cc: u8) -> bool {
        let f = self.f();
        match cc & 7 {
            0 => f & Z == 0,
            1 => f & Z != 0,
            2 => f & C == 0,
            3 => f & C != 0,
            4 => f & P == 0,
            5 => f & P != 0,
            6 => f & S == 0,
            _ => f & S != 0,
        }
    }

    /// The condition the opcode names (bits 5-3), or for JR's four conditions (`jr`) bits 4-3.
    pub fn opcode_cond(&self) -> bool {
        self.cond(self.t.opcode >> 3)
    }

    /// The program counter after a relative jump by the displacement byte in `t.data`.
    pub fn relative_target(&self) -> u16 {
        self.pc.wrapping_add(self.t.data as u8 as i8 as u16)
    }
}

// The steps the opcode programs share. Each reads the opcode from `t.opcode`.

pub fn load_reg_from_data(c: &mut Z80) {
    c.set_reg8(c.t.opcode >> 3, c.t.data as u8);
}
pub fn load_reg_from_reg(c: &mut Z80) {
    c.set_reg8(c.t.opcode >> 3, c.reg8(c.t.opcode));
}
pub fn hl_addr(c: &mut Z80) {
    c.t.addr = c.hl;
}
pub fn data_from_reg(c: &mut Z80) {
    c.t.data = c.reg8(c.t.opcode) as u16;
}
pub fn alu_reg(c: &mut Z80) {
    alu_with(c, c.reg8(c.t.opcode));
}
pub fn alu_data(c: &mut Z80) {
    alu_with(c, c.t.data as u8);
}
fn alu_with(c: &mut Z80, b: u8) {
    let (a, f) = alu(c.t.opcode >> 3, c.a(), b, c.f());
    c.af = (a as u16) << 8 | f as u16;
}
pub fn inc_reg(c: &mut Z80) {
    let i = c.t.opcode >> 3;
    let (r, f) = inc8(c.reg8(i), c.f());
    c.set_reg8(i, r);
    c.set_f(f);
}
pub fn dec_reg(c: &mut Z80) {
    let i = c.t.opcode >> 3;
    let (r, f) = dec8(c.reg8(i), c.f());
    c.set_reg8(i, r);
    c.set_f(f);
}
pub fn inc_data(c: &mut Z80) {
    let (r, f) = inc8(c.t.data as u8, c.f());
    c.t.data = r as u16;
    c.set_f(f);
}
pub fn dec_data(c: &mut Z80) {
    let (r, f) = dec8(c.t.data as u8, c.f());
    c.t.data = r as u16;
    c.set_f(f);
}
pub fn load_rr_from_data(c: &mut Z80) {
    c.set_reg16(c.t.opcode >> 4, c.t.data, false);
}
pub fn inc_rr(c: &mut Z80) {
    let i = c.t.opcode >> 4;
    c.set_reg16(i, c.reg16(i, false).wrapping_add(1), false);
}
pub fn dec_rr(c: &mut Z80) {
    let i = c.t.opcode >> 4;
    c.set_reg16(i, c.reg16(i, false).wrapping_sub(1), false);
}
pub fn add_hl_rr(c: &mut Z80) {
    let (hl, f) = add16(c.hl, c.reg16(c.t.opcode >> 4, false), c.f());
    c.memptr = c.hl.wrapping_add(1);
    c.hl = hl;
    c.set_f(f);
}
pub fn rot_a(c: &mut Z80) {
    let (a, f) = rot_acc(c.t.opcode >> 3, c.a(), c.f());
    c.af = (a as u16) << 8 | f as u16;
}
pub fn daa_a(c: &mut Z80) {
    let (a, f) = daa(c.a(), c.f());
    c.af = (a as u16) << 8 | f as u16;
}
pub fn cpl(c: &mut Z80) {
    let a = !c.a();
    c.set_a(a);
    c.set_f((c.f() & (S | Z | P | C)) | H | N | (a & (Y | X)));
}
pub fn scf(c: &mut Z80) {
    c.set_f((c.f() & (S | Z | P)) | C | (c.a() & (Y | X)));
}
pub fn ccf(c: &mut Z80) {
    let f = c.f();
    c.set_f((f & (S | Z | P)) | if f & C != 0 { H } else { C } | (c.a() & (Y | X)));
}
pub fn ex_af(c: &mut Z80) {
    std::mem::swap(&mut c.af, &mut c.af2);
}
pub fn exx(c: &mut Z80) {
    std::mem::swap(&mut c.bc, &mut c.bc2);
    std::mem::swap(&mut c.de, &mut c.de2);
    std::mem::swap(&mut c.hl, &mut c.hl2);
}
pub fn ex_de_hl(c: &mut Z80) {
    std::mem::swap(&mut c.de, &mut c.hl);
}
/// EX (SP),HL: HL gets the word read into `t.data`, which becomes the old HL to write back.
pub fn ex_sp_hl(c: &mut Z80) {
    std::mem::swap(&mut c.t.data, &mut c.hl);
    c.memptr = c.hl;
}
pub fn sp_addr(c: &mut Z80) {
    c.t.addr = c.sp;
}
pub fn load_sp_hl(c: &mut Z80) {
    c.sp = c.hl;
}
pub fn jp_hl(c: &mut Z80) {
    c.pc = c.hl;
}
pub fn di(c: &mut Z80) {
    c.iff1 = false;
    c.iff2 = false;
}
pub fn ei(c: &mut Z80) {
    c.iff1 = true;
    c.iff2 = true;
    c.ei = true;
}

// Absolute and relative jumps, calls, returns. The 16-bit operand is in `t.data`.

/// JP nn / JP cc,nn: MEMPTR = nn whether or not the jump is taken.
pub fn jp(c: &mut Z80) {
    c.memptr = c.t.data;
    if c.t.opcode == 0xC3 || c.opcode_cond() {
        c.pc = c.t.data;
    }
}
/// DJNZ: B counts down.
pub fn djnz_count(c: &mut Z80) {
    c.bc = c.bc.wrapping_sub(0x0100);
}
pub fn djnz_done(c: &Z80) -> bool {
    c.bc >> 8 == 0
}
/// JR's displacement byte is in `t.data`; the jump goes to the address after it plus d.
pub fn jr_go(c: &mut Z80) {
    c.pc = c.relative_target();
    c.memptr = c.pc;
}
/// JR cc (opcodes $20-$38): the condition is bits 4-3.
pub fn jr_not_taken(c: &Z80) -> bool {
    !c.cond(c.t.opcode >> 3 & 3)
}
pub fn not_taken(c: &Z80) -> bool {
    !c.opcode_cond()
}
/// CALL: MEMPTR = nn; the return address goes to `t.data` to be pushed and nn to `t.addr`.
pub fn call_prepare(c: &mut Z80) {
    c.memptr = c.t.data;
}
pub fn call_push(c: &mut Z80) {
    c.t.addr = c.t.data;
    c.t.data = c.pc;
}
pub fn call_go(c: &mut Z80) {
    c.pc = c.t.addr;
}
pub fn ret_go(c: &mut Z80) {
    c.pc = c.t.data;
    c.memptr = c.t.data;
}
pub fn rst_push(c: &mut Z80) {
    c.t.data = c.pc;
}
pub fn rst_go(c: &mut Z80) {
    c.pc = (c.t.opcode & 0x38) as u16;
    c.memptr = c.pc;
}
pub fn push_rr(c: &mut Z80) {
    c.t.data = c.reg16(c.t.opcode >> 4, true);
}
pub fn pop_rr(c: &mut Z80) {
    c.set_reg16(c.t.opcode >> 4, c.t.data, true);
}

// Memory operands that go through BC, DE or an absolute address.

/// LD (BC),A and LD (DE),A: MEMPTR = A << 8 | (rr + 1) & $FF.
pub fn st_a_indirect(c: &mut Z80) {
    let rr = c.reg16(c.t.opcode >> 4, false);
    c.t.addr = rr;
    c.t.data = c.a() as u16;
    c.memptr = (c.a() as u16) << 8 | (rr.wrapping_add(1) & 0xFF);
}
/// LD A,(BC) and LD A,(DE): MEMPTR = rr + 1.
pub fn ld_a_indirect(c: &mut Z80) {
    c.t.addr = c.reg16(c.t.opcode >> 4, false);
    c.memptr = c.t.addr.wrapping_add(1);
}
pub fn set_a_from_data(c: &mut Z80) {
    c.set_a(c.t.data as u8);
}
/// An absolute address read into `t.data` becomes the access address; MEMPTR = nn + 1.
pub fn abs_addr(c: &mut Z80) {
    c.t.addr = c.t.data;
    c.memptr = c.t.addr.wrapping_add(1);
}
pub fn st_hl_abs(c: &mut Z80) {
    abs_addr(c);
    c.t.data = c.hl;
}
pub fn ld_hl_abs(c: &mut Z80) {
    c.hl = c.t.data;
}
