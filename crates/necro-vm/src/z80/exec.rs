//! What the instructions compute: the 8-bit and 16-bit ALU, the shifts, BIT and the block
//! instructions' flags as pure functions from operands and flags to a result and flags, and the
//! register and condition helpers the opcode programs in `decode.rs` share. The `Do` steps find
//! their registers from `t.opcode`, the opcode the last M1 fetched (for DDCB and FDCB, the opcode
//! byte after the displacement).
//!
//! In the DD and FD tables IX or IY takes HL's place: `hl_reg` picks the one the running table
//! names, and `reg8`/`reg16` go through it (H and L become IXH and IXL), so the unprefixed steps
//! serve the DD and FD forms unchanged. The forms with (IX+d) keep the real H and L as their
//! register operand (`reg8_real`); EX DE,HL and EXX are not affected by a prefix.
//!
//! Flags follow *The Undocumented Z80 Documented*: S Z Y H X P/V N C, with Y (bit 5) and X (bit 3)
//! copied from the result (from the operand for CP; for SCF and CCF from A, ORed with F's unless
//! the instruction before set the flags (Q, Patrik Rak's finding); from the tested value
//! for BIT r, from MEMPTR's high byte for BIT n,(HL) and (IX+d); as that document gives them for
//! the block instructions, but from PC's high byte on a repeating pass).

use super::{Program, Table, Z80};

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

/// ADC HL,rr: a + b + carry over 16 bits. S and Z from the result, H the carry out of bit 11, P/V
/// the overflow, N clear, C out of bit 15, Y and X from the result's high byte.
pub fn adc16(a: u16, b: u16, carry: u8) -> (u16, u8) {
    let r = a as u32 + b as u32 + carry as u32;
    let res = r as u16;
    let mut f = flags16(res) | (((a ^ b ^ res) >> 8) as u8 & H);
    if (a ^ res) & (b ^ res) & 0x8000 != 0 {
        f |= P;
    }
    if r > 0xFFFF {
        f |= C;
    }
    (res, f)
}

/// SBC HL,rr: a - b - carry over 16 bits, flags as ADC's with N set and the borrows.
pub fn sbc16(a: u16, b: u16, carry: u8) -> (u16, u8) {
    let r = a as i32 - b as i32 - carry as i32;
    let res = r as u16;
    let mut f = flags16(res) | (((a ^ b ^ res) >> 8) as u8 & H) | N;
    if (a ^ b) & (a ^ res) & 0x8000 != 0 {
        f |= P;
    }
    if r < 0 {
        f |= C;
    }
    (res, f)
}

/// S, Z and Y X of a 16-bit result (S Y X from its high byte).
fn flags16(v: u16) -> u8 {
    ((v >> 8) as u8 & (S | Y | X)) | if v == 0 { Z } else { 0 }
}

/// The CB rotates and shifts (`kind` 0-7, the opcode's bits 5-3): RLC RRC RL RR SLA SRA SLL SRL.
/// SLL (undocumented) shifts a 1 in. S Z Y X P from the result, H and N clear, C the bit out.
pub fn shift(kind: u8, v: u8, f: u8) -> (u8, u8) {
    let cin = f & C;
    let (r, carry) = match kind & 7 {
        0 => (v.rotate_left(1), v >> 7),
        1 => (v.rotate_right(1), v & 1),
        2 => (v << 1 | cin, v >> 7),
        3 => (v >> 1 | cin << 7, v & 1),
        4 => (v << 1, v >> 7),
        5 => (v >> 1 | (v & 0x80), v & 1),
        6 => (v << 1 | 1, v >> 7),
        _ => (v >> 1, v & 1),
    };
    (r, szyx(r) | parity(r) | carry)
}

/// BIT n of `v`: Z and P/V set when the bit is clear, S when it is bit 7 and set, H set, N clear,
/// C kept; Y and X from `yx` (the value for BIT n,r; MEMPTR's high byte for the memory forms).
pub fn bit(n: u8, v: u8, yx: u8, f: u8) -> u8 {
    let b = v & (1 << (n & 7));
    let mut fl = (f & C) | H | (yx & (Y | X));
    if b == 0 {
        fl |= Z | P;
    }
    if b & 0x80 != 0 {
        fl |= S;
    }
    fl
}

/// A CB operation other than BIT on `v` (`op` the CB opcode): the new value and the new F.
pub fn cb_op(op: u8, v: u8, f: u8) -> (u8, u8) {
    let mask = 1 << (op >> 3 & 7);
    match op >> 6 {
        0 => shift(op >> 3, v, f),
        2 => (v & !mask, f),
        _ => (v | mask, f),
    }
}

/// LDI and LDD: S Z C stay, H and N clear, P/V set while BC is not 0; with n = the byte moved + A,
/// Y is n's bit 1 and X its bit 3.
pub fn block_ld_flags(f: u8, a: u8, v: u8, bc: u16) -> u8 {
    let n = a.wrapping_add(v);
    (f & (S | Z | C)) | (n & X) | (n << 4 & Y) | if bc != 0 { P } else { 0 }
}

/// CPI and CPD: S Z H from A - (HL), N set, C stays, P/V set while BC is not 0; with
/// n = A - (HL) - H, Y is n's bit 1 and X its bit 3.
pub fn block_cp_flags(f: u8, a: u8, v: u8, bc: u16) -> u8 {
    let (r, fl) = sub8(a, v, 0);
    let n = r.wrapping_sub(if fl & H != 0 { 1 } else { 0 });
    (fl & (S | Z | H)) | N | (f & C) | (n & X) | (n << 4 & Y) | if bc != 0 { P } else { 0 }
}

/// INI IND OUTI OUTD: S Z Y X from B (after its decrement), N the byte's bit 7, H and C set when
/// k (the byte plus C + 1 or C - 1 for the inputs, plus L after its step for the outputs) passes
/// 255, P/V the parity of (k & 7) ^ B.
pub fn block_io_flags(b: u8, v: u8, k: u16) -> u8 {
    let mut f = szyx(b) | parity((k as u8 & 7) ^ b);
    if v & 0x80 != 0 {
        f |= N;
    }
    if k > 0xFF {
        f |= H | C;
    }
    f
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
    /// HL, or IX in the DD table and IY in the FD table.
    pub fn hl_reg(&self) -> u16 {
        match self.prog {
            Program::Instr(Table::Dd, _) => self.ix,
            Program::Instr(Table::Fd, _) => self.iy,
            _ => self.hl,
        }
    }

    pub fn set_hl_reg(&mut self, v: u16) {
        match self.prog {
            Program::Instr(Table::Dd, _) => self.ix = v,
            Program::Instr(Table::Fd, _) => self.iy = v,
            _ => self.hl = v,
        }
    }

    /// B C D E H L (index 6 is (HL), which is a memory cycle, not a register) A; in the DD and FD
    /// tables IXH IXL or IYH IYL in place of H L.
    pub fn reg8(&self, i: u8) -> u8 {
        match i & 7 {
            4 => (self.hl_reg() >> 8) as u8,
            5 => self.hl_reg() as u8,
            _ => self.reg8_real(i),
        }
    }

    pub fn set_reg8(&mut self, i: u8, v: u8) {
        match i & 7 {
            4 => self.set_hl_reg((self.hl_reg() & 0x00FF) | (v as u16) << 8),
            5 => self.set_hl_reg((self.hl_reg() & 0xFF00) | v as u16),
            _ => self.set_reg8_real(i, v),
        }
    }

    /// B C D E H L A whatever the table (the register beside an (IX+d) operand).
    pub fn reg8_real(&self, i: u8) -> u8 {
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

    pub fn set_reg8_real(&mut self, i: u8, v: u8) {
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

    /// BC DE HL SP (`i` 0-3), or with `af` AF in place of SP; IX or IY for HL in DD and FD.
    pub fn reg16(&self, i: u8, af: bool) -> u16 {
        match i & 3 {
            0 => self.bc,
            1 => self.de,
            2 => self.hl_reg(),
            _ if af => self.af,
            _ => self.sp,
        }
    }

    pub fn set_reg16(&mut self, i: u8, v: u16, af: bool) {
        match i & 3 {
            0 => self.bc = v,
            1 => self.de = v,
            2 => self.set_hl_reg(v),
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
    c.set_af(a, f);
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
/// ADD HL,rr (ADD IX,rr, ADD IY,rr): MEMPTR = the old HL + 1.
pub fn add_hl_rr(c: &mut Z80) {
    let hl = c.hl_reg();
    let (r, f) = add16(hl, c.reg16(c.t.opcode >> 4, false), c.f());
    c.memptr = hl.wrapping_add(1);
    c.set_hl_reg(r);
    c.set_f(f);
}
pub fn rot_a(c: &mut Z80) {
    let (a, f) = rot_acc(c.t.opcode >> 3, c.a(), c.f());
    c.set_af(a, f);
}
pub fn daa_a(c: &mut Z80) {
    let (a, f) = daa(c.a(), c.f());
    c.set_af(a, f);
}
pub fn cpl(c: &mut Z80) {
    let a = !c.a();
    c.set_a(a);
    c.set_f((c.f() & (S | Z | P | C)) | H | N | (a & (Y | X)));
}
/// SCF and CCF's Y and X: A's bits ORed with F's where the last instruction did not set the flags
/// (Q, the flags it set, is 0 then; where it set them, F ^ Q is 0 and only A's bits count).
fn scf_ccf_yx(c: &Z80) -> u8 {
    ((c.q ^ c.f()) | c.a()) & (Y | X)
}
pub fn scf(c: &mut Z80) {
    c.set_f((c.f() & (S | Z | P)) | C | scf_ccf_yx(c));
}
pub fn ccf(c: &mut Z80) {
    let f = c.f();
    c.set_f((f & (S | Z | P)) | if f & C != 0 { H } else { C } | scf_ccf_yx(c));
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
    let old = c.hl_reg();
    c.set_hl_reg(c.t.data);
    c.t.data = old;
    c.memptr = c.hl_reg();
}
pub fn sp_addr(c: &mut Z80) {
    c.t.addr = c.sp;
}
pub fn load_sp_hl(c: &mut Z80) {
    c.sp = c.hl_reg();
}
pub fn jp_hl(c: &mut Z80) {
    c.pc = c.hl_reg();
}
pub fn di(c: &mut Z80) {
    c.iff1 = false;
    c.iff2 = false;
}
pub fn ei(c: &mut Z80) {
    c.iff1 = true;
    c.iff2 = true;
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
/// LD (nn),HL and ED's LD (nn),rr (the register pair in the opcode's bits 5-4).
pub fn st_rr_abs(c: &mut Z80) {
    abs_addr(c);
    c.t.data = c.reg16(c.t.opcode >> 4, false);
}
/// LD HL,(nn) and ED's LD rr,(nn).
pub fn ld_rr_abs(c: &mut Z80) {
    c.set_reg16(c.t.opcode >> 4, c.t.data, false);
}

// CB: the register forms, the memory forms on `t.data`, and DDCB/FDCB's copy to a register.

pub fn cb_reg(c: &mut Z80) {
    let op = c.t.opcode;
    let v = c.reg8(op);
    if op >> 6 == 1 {
        c.set_f(bit(op >> 3, v, v, c.f()));
    } else {
        let (r, f) = cb_op(op, v, c.f());
        c.set_reg8(op, r);
        set_shift_flags(c, op, f);
    }
}
/// The flags of a CB operation: the shifts set them; RES and SET leave them, and Q sees no flags set.
fn set_shift_flags(c: &mut Z80, op: u8, f: u8) {
    if op >> 6 == 0 {
        c.set_f(f);
    }
}
/// BIT n,(HL) and BIT n,(IX+d): Y and X from MEMPTR's high byte.
pub fn cb_bit_data(c: &mut Z80) {
    c.set_f(bit(c.t.opcode >> 3, c.t.data as u8, (c.memptr >> 8) as u8, c.f()));
}
pub fn cb_data(c: &mut Z80) {
    let (r, f) = cb_op(c.t.opcode, c.t.data as u8, c.f());
    c.t.data = r as u16;
    set_shift_flags(c, c.t.opcode, f);
}
/// DDCB/FDCB other than BIT: the result also goes to the register the opcode's bits 2-0 name
/// (undocumented), unless they name (HL).
pub fn index_cb_data(c: &mut Z80) {
    cb_data(c);
    if c.t.opcode & 7 != 6 {
        c.set_reg8_real(c.t.opcode, c.t.data as u8);
    }
}

// DD and FD: the (IX+d) operand.

/// The displacement read into `t.data` gives the address IX+d (IY+d), which MEMPTR takes.
pub fn index_disp(c: &mut Z80) {
    c.t.addr = c.hl_reg().wrapping_add(c.t.data as u8 as i8 as u16);
    c.memptr = c.t.addr;
}
/// DDCB/FDCB: the opcode byte, read after the displacement, becomes `t.opcode`.
pub fn opcode_from_data(c: &mut Z80) {
    c.t.opcode = c.t.data as u8;
}
pub fn load_real_from_data(c: &mut Z80) {
    c.set_reg8_real(c.t.opcode >> 3, c.t.data as u8);
}
pub fn data_from_real(c: &mut Z80) {
    c.t.data = c.reg8_real(c.t.opcode) as u16;
}

// ED.

/// IN r,(C) and OUT (C),r: the port is BC, MEMPTR = BC + 1.
pub fn bc_port(c: &mut Z80) {
    c.t.addr = c.bc;
    c.memptr = c.bc.wrapping_add(1);
}
/// IN r,(C): S Z Y X P from the byte, H N clear, C stays; IN (C) (r = 6) sets only the flags.
pub fn in_r_c(c: &mut Z80) {
    let v = c.t.data as u8;
    let y = c.t.opcode >> 3 & 7;
    if y != 6 {
        c.set_reg8(y, v);
    }
    c.set_f(szyx(v) | parity(v) | (c.f() & C));
}
/// OUT (C),r; OUT (C),0 (r = 6) puts 0 out on the NMOS Z80.
pub fn out_r_c(c: &mut Z80) {
    bc_port(c);
    let y = c.t.opcode >> 3 & 7;
    c.t.data = if y == 6 { 0 } else { c.reg8(y) as u16 };
}
/// SBC HL,rr and ADC HL,rr (bit 3): MEMPTR = the old HL + 1.
pub fn adc_sbc_hl(c: &mut Z80) {
    let rr = c.reg16(c.t.opcode >> 4, false);
    let (r, f) = if c.t.opcode & 0x08 != 0 { adc16(c.hl, rr, c.f() & C) } else { sbc16(c.hl, rr, c.f() & C) };
    c.memptr = c.hl.wrapping_add(1);
    c.hl = r;
    c.set_f(f);
}
pub fn neg(c: &mut Z80) {
    let (a, f) = sub8(0, c.a(), 0);
    c.set_af(a, f);
}
/// RETN and RETI (and their mirrors): IFF1 gets IFF2 back.
pub fn retn(c: &mut Z80) {
    ret_go(c);
    c.iff1 = c.iff2;
}
/// IM 0, IM 0/1 (which acts as 0), IM 1, IM 2 from the opcode's bits 4-3, mirrors included.
pub fn im(c: &mut Z80) {
    c.im = [0, 0, 1, 2][(c.t.opcode >> 3 & 3) as usize];
}
pub fn ld_i_a(c: &mut Z80) {
    c.i = c.a();
}
pub fn ld_r_a(c: &mut Z80) {
    c.r = c.a();
}
/// LD A,I and LD A,R: S Z Y X from the value, H N clear, P/V = IFF2, C stays.
pub fn ld_a_ir(c: &mut Z80) {
    let v = if c.t.opcode == 0x57 { c.i } else { c.r };
    c.set_a(v);
    c.set_f(szyx(v) | (c.f() & C) | if c.iff2 { P } else { 0 });
}
/// RRD and RLD read (HL); MEMPTR = HL + 1.
pub fn rxd_addr(c: &mut Z80) {
    c.t.addr = c.hl;
    c.memptr = c.hl.wrapping_add(1);
}
/// RRD (opcode $67) and RLD ($6F): the digits turn through A's low nibble and (HL)'s two; S Z Y X
/// P from A, H N clear, C stays.
pub fn rxd(c: &mut Z80) {
    let (a, m) = (c.a(), c.t.data as u8);
    let (na, nm) = if c.t.opcode == 0x67 {
        (a & 0xF0 | m & 0x0F, a << 4 | m >> 4)
    } else {
        (a & 0xF0 | m >> 4, m << 4 | a & 0x0F)
    };
    c.t.data = nm as u16;
    c.set_a(na);
    c.set_f(szyx(na) | parity(na) | (c.f() & C));
}

// The block instructions. The opcode's bit 3 is the direction (set: decrement), bit 4 the repeat.

fn step_dir(c: &Z80, v: u16) -> u16 {
    if c.t.opcode & 0x08 != 0 {
        v.wrapping_sub(1)
    } else {
        v.wrapping_add(1)
    }
}
/// LDI: after the read from (HL), the write goes to (DE).
pub fn ld_block_dest(c: &mut Z80) {
    c.t.addr = c.de;
}
pub fn ld_block(c: &mut Z80) {
    c.hl = step_dir(c, c.hl);
    c.de = step_dir(c, c.de);
    c.bc = c.bc.wrapping_sub(1);
    c.set_f(block_ld_flags(c.f(), c.a(), c.t.data as u8, c.bc));
}
/// CPI: MEMPTR + 1, CPD: MEMPTR - 1.
pub fn cp_block(c: &mut Z80) {
    c.hl = step_dir(c, c.hl);
    c.bc = c.bc.wrapping_sub(1);
    c.memptr = step_dir(c, c.memptr);
    c.set_f(block_cp_flags(c.f(), c.a(), c.t.data as u8, c.bc));
}
/// INI: the port is BC, MEMPTR = BC + 1 (IND: BC - 1) with B before its decrement.
pub fn in_block_port(c: &mut Z80) {
    c.t.addr = c.bc;
    c.memptr = step_dir(c, c.bc);
}
/// INI: the byte read goes to (HL).
pub fn in_block_dest(c: &mut Z80) {
    c.t.addr = c.hl;
}
pub fn in_block(c: &mut Z80) {
    let v = c.t.data as u8;
    let k = v as u16 + (step_dir(c, c.bc) & 0xFF);
    c.bc = c.bc.wrapping_sub(0x0100);
    c.hl = step_dir(c, c.hl);
    c.set_f(block_io_flags((c.bc >> 8) as u8, v, k));
}
/// OUTI: B counts down first, then (HL) is read.
pub fn out_block_src(c: &mut Z80) {
    c.bc = c.bc.wrapping_sub(0x0100);
    c.t.addr = c.hl;
}
/// OUTI: the port is BC with B decremented, MEMPTR = BC + 1 (OUTD: BC - 1).
pub fn out_block_port(c: &mut Z80) {
    c.hl = step_dir(c, c.hl);
    c.t.addr = c.bc;
    c.memptr = step_dir(c, c.bc);
}
pub fn out_block(c: &mut Z80) {
    let v = c.t.data as u8;
    c.set_f(block_io_flags((c.bc >> 8) as u8, v, v as u16 + (c.hl & 0xFF)));
}
pub fn ld_block_done(c: &Z80) -> bool {
    c.bc == 0
}
pub fn cp_block_done(c: &Z80) -> bool {
    c.bc == 0 || c.f() & Z != 0
}
pub fn io_block_done(c: &Z80) -> bool {
    c.bc >> 8 == 0
}
/// The flags of a repeating pass (found in 2018, after *The Undocumented Z80 Documented*; checked
/// against SingleStepTests' vectors): in its 5 extra T-states the Z80 moves PC back, and Y and X
/// come from PC's high byte (`pch`, PC then the instruction's address). For INIR INDR OTIR OTDR
/// (`io`: B after its decrement, and the byte moved) H and P/V change too. With C set (k > 255):
/// if the byte's bit 7 is set, P/V is flipped by (B - 1) & 7 and H = B's low nibble is 0; if it is
/// clear, P/V is flipped by (B + 1) & 7 and H = B's low nibble is $F. With C clear (H is clear),
/// P/V is flipped by B & 7. A value flips P/V when its bit count is odd.
pub fn block_repeat_flags(f: u8, pch: u8, io: Option<(u8, u8)>) -> u8 {
    let mut f = (f & !(Y | X)) | (pch & (Y | X));
    if let Some((b, v)) = io {
        let flip = |f: &mut u8, n: u8| *f ^= parity(n & 7) ^ P;
        if f & C != 0 {
            f &= !H;
            if v & 0x80 != 0 {
                flip(&mut f, b.wrapping_sub(1));
                if b & 0x0F == 0x00 {
                    f |= H;
                }
            } else {
                flip(&mut f, b.wrapping_add(1));
                if b & 0x0F == 0x0F {
                    f |= H;
                }
            }
        } else {
            flip(&mut f, b);
        }
    }
    f
}
/// A repeat of LDIR, LDDR, CPIR, CPDR: PC goes back to the instruction, MEMPTR = its address + 1.
pub fn block_repeat_memptr(c: &mut Z80) {
    c.pc = c.pc.wrapping_sub(2);
    c.memptr = c.pc.wrapping_add(1);
    c.set_f(block_repeat_flags(c.f(), (c.pc >> 8) as u8, None));
}
/// A repeat of INIR, INDR, OTIR, OTDR: PC goes back to the instruction, MEMPTR = its address + 1.
pub fn block_repeat(c: &mut Z80) {
    c.pc = c.pc.wrapping_sub(2);
    c.memptr = c.pc.wrapping_add(1);
    c.set_f(block_repeat_flags(c.f(), (c.pc >> 8) as u8, Some(((c.bc >> 8) as u8, c.t.data as u8))));
}

// Interrupts.

/// The interrupt's push: the address the interrupted program goes on at.
pub fn int_push(c: &mut Z80) {
    c.t.data = c.pc;
}
/// Mode 1, and the NMI's call: PC and MEMPTR = the handler.
pub fn im1_go(c: &mut Z80) {
    c.pc = 0x38;
    c.memptr = 0x38;
}
pub fn nmi_go(c: &mut Z80) {
    c.pc = 0x66;
    c.memptr = 0x66;
}
/// Mode 2: the vector is at I << 8 | the byte the acknowledge read.
pub fn im2_addr(c: &mut Z80) {
    c.t.addr = (c.i as u16) << 8 | c.t.opcode as u16;
}
pub fn im2_go(c: &mut Z80) {
    c.pc = c.t.data;
    c.memptr = c.t.data;
}
