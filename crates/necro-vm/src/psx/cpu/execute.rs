//! The work of the RD, ALU and MEM stages.

use super::cop0::Exc;
use super::decode::Instr;
use super::wbuf::WriteEntry;
use super::{is_scratch, Cpu, MemKind, MemOp, Slot};
use crate::psx::bus::System;
use crate::psx::timing;
use crate::{Lane, Trace};

impl Cpu {
    /// RD: a branch or jump's target if it is taken (the fetch after its delay slot goes there).
    pub(super) fn resolve(&self, s: &Slot) -> Option<u32> {
        let i = Instr(s.word);
        let (rs, rt) = (self.regs[i.rs()], self.regs[i.rt()]);
        let b = s.pc.wrapping_add(4).wrapping_add(i.simm() << 2);
        match i.op() {
            0 => Some(rs), // JR, JALR
            1 => {
                let take = if i.rt() & 1 != 0 { (rs as i32) >= 0 } else { (rs as i32) < 0 };
                take.then_some(b)
            }
            2 | 3 => Some((s.pc.wrapping_add(4) & 0xF000_0000) | (i.target() << 2)),
            4 => (rs == rt).then_some(b),
            5 => (rs != rt).then_some(b),
            6 => ((rs as i32) <= 0).then_some(b),
            7 => ((rs as i32) > 0).then_some(b),
            _ => None,
        }
    }

    /// ALU: results are written at once; memory accesses are prepared for MEM. Errors are
    /// exceptions, with BadVaddr (address errors) or the coprocessor number (CpU).
    pub(super) fn execute(&mut self, s: &mut Slot, c: u64) -> Result<(), (Exc, u32)> {
        if s.fetch_error {
            return Err((Exc::AdEL, s.pc));
        }
        let i = Instr(s.word);
        let (rs, rt) = (self.regs[i.rs()], self.regs[i.rt()]);
        let mut out: Option<(usize, u32)> = None;
        match i.op() {
            0 => match i.funct() {
                0 => out = Some((i.rd(), rt << i.shamt())),
                2 => out = Some((i.rd(), rt >> i.shamt())),
                3 => out = Some((i.rd(), ((rt as i32) >> i.shamt()) as u32)),
                4 => out = Some((i.rd(), rt << (rs & 31))),
                6 => out = Some((i.rd(), rt >> (rs & 31))),
                7 => out = Some((i.rd(), ((rt as i32) >> (rs & 31)) as u32)),
                8 => {}
                9 => out = Some((i.rd(), s.pc.wrapping_add(8))),
                12 => return Err((Exc::Sys, 0)),
                13 => return Err((Exc::Bp, 0)),
                16 => out = Some((i.rd(), self.hi)),
                17 => self.hi = rs,
                18 => out = Some((i.rd(), self.lo)),
                19 => self.lo = rs,
                24 => {
                    let p = (rs as i32 as i64) * (rt as i32 as i64);
                    (self.hi, self.lo) = ((p >> 32) as u32, p as u32);
                    self.muldiv_until = c + timing::mult(rs, true) as u64;
                }
                25 => {
                    let p = rs as u64 * rt as u64;
                    (self.hi, self.lo) = ((p >> 32) as u32, p as u32);
                    self.muldiv_until = c + timing::mult(rs, false) as u64;
                }
                26 => {
                    let (n, d) = (rs as i32, rt as i32);
                    (self.hi, self.lo) = if d == 0 {
                        (rs, if n >= 0 { 0xFFFF_FFFF } else { 1 })
                    } else if n == i32::MIN && d == -1 {
                        (0, 0x8000_0000)
                    } else {
                        ((n % d) as u32, (n / d) as u32)
                    };
                    self.muldiv_until = c + timing::DIVIDE as u64;
                }
                27 => {
                    (self.hi, self.lo) = if rt == 0 { (rs, 0xFFFF_FFFF) } else { (rs % rt, rs / rt) };
                    self.muldiv_until = c + timing::DIVIDE as u64;
                }
                32 => out = Some((i.rd(), (rs as i32).checked_add(rt as i32).ok_or((Exc::Ov, 0))? as u32)),
                33 => out = Some((i.rd(), rs.wrapping_add(rt))),
                34 => out = Some((i.rd(), (rs as i32).checked_sub(rt as i32).ok_or((Exc::Ov, 0))? as u32)),
                35 => out = Some((i.rd(), rs.wrapping_sub(rt))),
                36 => out = Some((i.rd(), rs & rt)),
                37 => out = Some((i.rd(), rs | rt)),
                38 => out = Some((i.rd(), rs ^ rt)),
                39 => out = Some((i.rd(), !(rs | rt))),
                42 => out = Some((i.rd(), ((rs as i32) < (rt as i32)) as u32)),
                43 => out = Some((i.rd(), (rs < rt) as u32)),
                _ => return Err((Exc::Ri, 0)),
            },
            1 => {
                if i.rt() & 0x1E == 0x10 {
                    out = Some((31, s.pc.wrapping_add(8)));
                }
            }
            2 | 4..=7 => {}
            3 => out = Some((31, s.pc.wrapping_add(8))),
            8 => out = Some((i.rt(), (rs as i32).checked_add(i.simm() as i32).ok_or((Exc::Ov, 0))? as u32)),
            9 => out = Some((i.rt(), rs.wrapping_add(i.simm()))),
            10 => out = Some((i.rt(), ((rs as i32) < (i.simm() as i32)) as u32)),
            11 => out = Some((i.rt(), (rs < i.simm()) as u32)),
            12 => out = Some((i.rt(), rs & i.imm())),
            13 => out = Some((i.rt(), rs | i.imm())),
            14 => out = Some((i.rt(), rs ^ i.imm())),
            15 => out = Some((i.rt(), i.imm() << 16)),
            16 => match i.rs() {
                0 => s.mem = Some(MemOp { kind: MemKind::Mfc0, addr: i.rd() as u32, reg: i.rt() as u8, value: 0 }),
                4 => self.cop0.write(i.rd(), rt),
                16..=31 if i.funct() == 16 => self.cop0.rfe(),
                _ => return Err((Exc::Ri, 0)),
            },
            18 | 0x32 | 0x3A if self.cop0.sr & (1 << 30) == 0 => return Err((Exc::CpU, 2)),
            18 if i.is_gte_command() => {
                self.gte.command(s.word);
            }
            18 => {
                let (kind, gte, reg) = match i.rs() {
                    0 => (MemKind::Mfc2, i.rd() as u32, i.rt() as u8),
                    2 => (MemKind::Mfc2, i.rd() as u32 + 32, i.rt() as u8),
                    4 => (MemKind::Mtc2, 0, i.rd() as u8),
                    6 => (MemKind::Mtc2, 0, i.rd() as u8 + 32),
                    _ => return Err((Exc::Ri, 0)),
                };
                s.mem = Some(MemOp { kind, addr: gte, reg, value: rt });
            }
            op @ (0x32 | 0x3A) => {
                let addr = rs.wrapping_add(i.simm());
                if addr & 3 != 0 {
                    return Err((if op == 0x3A { Exc::AdES } else { Exc::AdEL }, addr));
                }
                let (kind, value) = match op {
                    0x32 => (MemKind::Lwc2, 0),
                    _ => (MemKind::Swc2, self.gte.read(i.rt() as u32)),
                };
                s.mem = Some(MemOp { kind, addr, reg: i.rt() as u8, value });
            }
            op @ (17 | 19 | 0x30 | 0x31 | 0x33 | 0x38 | 0x39 | 0x3B) => return Err((Exc::CpU, op & 3)),
            op @ (0x20..=0x26 | 0x28..=0x2B | 0x2E) => {
                let addr = rs.wrapping_add(i.simm());
                let kind = match op {
                    0x20 => MemKind::Lb,
                    0x21 => MemKind::Lh,
                    0x22 => MemKind::Lwl,
                    0x23 => MemKind::Lw,
                    0x24 => MemKind::Lbu,
                    0x25 => MemKind::Lhu,
                    0x26 => MemKind::Lwr,
                    0x28 => MemKind::Sb,
                    0x29 => MemKind::Sh,
                    0x2A => MemKind::Swl,
                    0x2B => MemKind::Sw,
                    _ => MemKind::Swr,
                };
                let misaligned = match kind {
                    MemKind::Lh | MemKind::Lhu | MemKind::Sh => addr & 1 != 0,
                    MemKind::Lw | MemKind::Sw => addr & 3 != 0,
                    _ => false,
                };
                if misaligned {
                    return Err((if kind.is_store() { Exc::AdES } else { Exc::AdEL }, addr));
                }
                s.mem = Some(MemOp { kind, addr, reg: i.rt() as u8, value: rt });
            }
            _ => return Err((Exc::Ri, 0)),
        }
        if let Some((reg, v)) = out {
            self.set(reg, v);
            if reg != 0 {
                s.wrote = Some(reg as u8);
            }
        }
        Ok(())
    }

    /// MEM: loads read (the value is pending until after the next instruction's ALU stage; LWC2
    /// keeps it in its slot for write-back) and stores go to the write buffer. Returns the cycles
    /// the access took.
    pub(super) fn memory(&mut self, s: &mut Slot, sys: &mut System, trace: &mut Trace) -> u32 {
        let Some(op) = s.mem else { return 1 };
        match op.kind {
            MemKind::Mfc0 => {
                self.pending = Some((op.reg, self.cop0.read(op.addr as usize)));
                return 1;
            }
            MemKind::Mfc2 => {
                self.pending = Some((op.reg, self.gte.read(op.addr)));
                return 1;
            }
            MemKind::Mtc2 => return 1,
            _ => {}
        }
        self.mem_access = Some((op.kind.is_store(), op.addr));
        let shift = op.addr & 3;
        if op.kind.is_store() {
            let v = op.value;
            let (addr, size, value, mask) = match op.kind {
                MemKind::Sb => (op.addr, 1, v & 0xFF, 0xFF),
                MemKind::Sh => (op.addr, 2, v & 0xFFFF, 0xFFFF),
                MemKind::Sw | MemKind::Swc2 => (op.addr, 4, v, 0xFFFF_FFFF),
                MemKind::Swl => (op.addr & !3, 4, v >> (24 - 8 * shift), 0xFFFF_FFFF >> (24 - 8 * shift)),
                _ => (op.addr & !3, 4, v << (8 * shift), 0xFFFF_FFFF << (8 * shift)),
            };
            if self.cop0.isolated() {
                self.icache.invalidate(addr);
                let c = sys.cycle;
                trace.point(Lane::Mem, c, "isolated", || format!("cache isolated: store to {addr:08X} invalidates its line"));
            } else if is_scratch(addr) {
                let a = (addr & 0x3FF) as usize;
                for k in 0..4 {
                    if mask & (0xFF << (8 * k)) != 0 && a + k < 1024 {
                        self.scratch.write8(a + k, (value >> (8 * k)) as u8);
                    }
                }
            } else {
                self.wbuf.push(WriteEntry { addr, size, value, mask });
            }
            return 1;
        }
        let size = match op.kind {
            MemKind::Lb | MemKind::Lbu => 1,
            MemKind::Lh | MemKind::Lhu => 2,
            _ => 4,
        };
        let at = if matches!(op.kind, MemKind::Lwl | MemKind::Lwr) { op.addr & !3 } else { op.addr };
        let (raw, cycles) = if self.cop0.isolated() {
            (0, 1)
        } else if is_scratch(at) {
            let a = (at & 0x3FF) as usize;
            let v = match size {
                1 => self.scratch.read8(a) as u32,
                2 => self.scratch.read16(a) as u32,
                _ => self.scratch.read32(a),
            };
            (v, 1)
        } else {
            let r = sys.read(at, size, trace);
            sys.cpu_bus(trace, "load");
            r
        };
        let cur = self.regs[op.reg as usize];
        let v = match op.kind {
            MemKind::Lb => raw as u8 as i8 as i32 as u32,
            MemKind::Lbu => raw & 0xFF,
            MemKind::Lh => raw as u16 as i16 as i32 as u32,
            MemKind::Lhu => raw & 0xFFFF,
            MemKind::Lwl => (cur & (0x00FF_FFFF >> (8 * shift))) | (raw << (24 - 8 * shift)),
            MemKind::Lwr => (cur & (0xFFFF_FF00u32.checked_shl(8 * (3 - shift)).unwrap_or(0))) | (raw >> (8 * shift)),
            _ => raw,
        };
        if op.kind == MemKind::Lwc2 {
            s.mem = Some(MemOp { value: v, ..op });
        } else {
            self.pending = Some((op.reg, v));
        }
        cycles
    }
}
