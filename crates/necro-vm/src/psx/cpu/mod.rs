//! The R3000A, cycle by cycle: a 5-stage pipeline (IF fetch, RD decode and branch, ALU, MEM,
//! WB) with full result bypassing, a branch delay slot and a load delay slot. The whole pipeline
//! moves one step a cycle, or waits; every waiting cycle records why: an instruction cache miss
//! (filling a line), a load waiting for memory or for the write buffer to empty, a store finding
//! the write buffer full, MFHI/MFLO waiting for the multiplier, a GTE command, MFC2, CFC2 or SWC2
//! waiting for the GTE, or DMA owning the bus. Results are exact; times come from timing.rs. See
//! the plan's Task 12 for the order of a cycle's work. The 1 KB scratchpad (1F800000h, KUSEG and
//! KSEG0) and the GTE (COP2) live here. MFC2/CFC2 load a register with a load delay, like LW;
//! MTC2/CTC2 and LWC2 write the GTE at write-back; a GTE command runs in the ALU stage, also when
//! an interrupt is taken there (EPC then points at it, and the handler skips it).

pub mod cop0;
pub mod decode;
mod execute;
pub mod gte;
pub mod icache;
pub mod wbuf;

use self::cop0::{Cop0, Exc};
use self::decode::{disasm, Instr};
use self::gte::{describe, Gte};
use self::icache::ICache;
use self::wbuf::WriteBuffer;
use super::bus::System;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};
use std::collections::VecDeque;

pub const IF: usize = 0;
pub const RD: usize = 1;
pub const ALU: usize = 2;
pub const MEM: usize = 3;
pub const WB: usize = 4;
pub const STAGES: [&str; 5] = ["IF", "RD", "ALU", "MEM", "WB"];
const LANES: [Lane; 5] = [Lane::If, Lane::Rd, Lane::Alu, Lane::Mem, Lane::Wb];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    ICacheMiss,
    Load,
    WaitWriteBuffer,
    WriteBufferFull,
    MulDiv,
    Dma,
    Gte,
}

const STALLS: [Stall; 7] = [
    Stall::ICacheMiss,
    Stall::Load,
    Stall::WaitWriteBuffer,
    Stall::WriteBufferFull,
    Stall::MulDiv,
    Stall::Dma,
    Stall::Gte,
];

impl Stall {
    pub fn text(self) -> &'static str {
        match self {
            Stall::ICacheMiss => "instruction cache miss: filling the line (time: ESTIMATE)",
            Stall::Load => "load: waiting for memory (time: ESTIMATE)",
            Stall::WaitWriteBuffer => "load: waiting for the write buffer to empty",
            Stall::WriteBufferFull => "store: the write buffer is full",
            Stall::MulDiv => "MFHI/MFLO: the multiply or divide is still running",
            Stall::Dma => "the bus is owned by DMA",
            Stall::Gte => "GTE busy: the last command is still running",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Stall::ICacheMiss => "line fill",
            _ => "load",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemKind {
    Lb,
    Lbu,
    Lh,
    Lhu,
    Lw,
    Lwl,
    Lwr,
    Sb,
    Sh,
    Sw,
    Swl,
    Swr,
    Mfc0,
    /// MFC2 and CFC2: `addr` is the GTE register (0-63), `reg` the CPU's.
    Mfc2,
    /// MTC2 and CTC2: `reg` is the GTE register (0-63), written at write-back.
    Mtc2,
    /// `reg` is the GTE register, written at write-back with the word read.
    Lwc2,
    /// `value` is the GTE register, read in the ALU stage.
    Swc2,
}

const KINDS: [MemKind; 17] = [
    MemKind::Lb,
    MemKind::Lbu,
    MemKind::Lh,
    MemKind::Lhu,
    MemKind::Lw,
    MemKind::Lwl,
    MemKind::Lwr,
    MemKind::Sb,
    MemKind::Sh,
    MemKind::Sw,
    MemKind::Swl,
    MemKind::Swr,
    MemKind::Mfc0,
    MemKind::Mfc2,
    MemKind::Mtc2,
    MemKind::Lwc2,
    MemKind::Swc2,
];

impl MemKind {
    pub fn is_store(self) -> bool {
        matches!(self, MemKind::Sb | MemKind::Sh | MemKind::Sw | MemKind::Swl | MemKind::Swr | MemKind::Swc2)
    }
    /// Goes to memory (not a coprocessor register move).
    pub fn is_memory(self) -> bool {
        !matches!(self, MemKind::Mfc0 | MemKind::Mfc2 | MemKind::Mtc2)
    }
}

/// A memory access decided in ALU and done in MEM (for MFC0, `addr` is the COP0 register; see
/// MemKind for the GTE's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemOp {
    pub kind: MemKind,
    pub addr: u32,
    pub reg: u8,
    pub value: u32,
}

/// An instruction in a pipeline stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub pc: u32,
    pub word: u32,
    /// In a branch delay slot.
    pub delay: bool,
    /// Fetched from a misaligned address: an address error when it reaches ALU.
    pub fetch_error: bool,
    pub mem: Option<MemOp>,
    /// The register its ALU stage wrote.
    pub wrote: Option<u8>,
}

pub fn is_scratch(addr: u32) -> bool {
    matches!(addr & 0xFFFF_FC00, 0x1F80_0000 | 0x9F80_0000)
}

pub struct Cpu {
    pub regs: [u32; 32],
    pub hi: u32,
    pub lo: u32,
    pub cop0: Cop0,
    /// The next fetch.
    pub pc: u32,
    branch: Option<u32>,
    next_delay: bool,
    pub stages: [Option<Slot>; 5],
    pub icache: ICache,
    pub wbuf: WriteBuffer,
    pub scratch: PagedMem,
    muldiv_until: u64,
    stalls: VecDeque<(Stall, u32)>,
    pending: Option<(u8, u32)>,
    pub retired: Option<u32>,
    pub stall_now: Option<Stall>,
    pub mem_access: Option<(bool, u32)>,
    pub exception: Option<(Exc, u32)>,
    pub gte: Gte,
}

impl Cpu {
    pub fn new() -> Cpu {
        let mut cop0 = Cop0::default();
        cop0.sr = 1 << 22; // BEV after reset
        Cpu {
            regs: [0; 32],
            hi: 0,
            lo: 0,
            cop0,
            pc: 0xBFC0_0000,
            branch: None,
            next_delay: false,
            stages: [None; 5],
            icache: ICache::new(),
            wbuf: WriteBuffer::default(),
            scratch: PagedMem::new(1024),
            muldiv_until: 0,
            stalls: VecDeque::new(),
            pending: None,
            retired: None,
            stall_now: None,
            mem_access: None,
            exception: None,
            gte: Gte::default(),
        }
    }

    /// Empties the pipeline and the cache and goes on at `pc` (loading a program).
    pub fn redirect(&mut self, pc: u32) {
        self.stages = [None; 5];
        self.stalls.clear();
        self.pending = None;
        self.branch = None;
        self.next_delay = false;
        self.icache = ICache::new();
        self.pc = pc;
    }

    fn set(&mut self, r: usize, v: u32) {
        if r != 0 {
            self.regs[r] = v;
        }
    }

    pub fn tick(&mut self, sys: &mut System, trace: &mut Trace) {
        let c = sys.cycle;
        self.retired = None;
        self.stall_now = None;
        self.mem_access = None;
        self.exception = None;
        let gte_busy = self.gte.tick();
        if gte_busy {
            let op = self.gte.op();
            trace.span(Lane::Gte, c, "gte", op as u64, || describe(op));
        }
        self.wbuf.tick(sys, trace);
        let irq = self.cop0.irq(sys.irq.line());

        if let Some(f) = self.stalls.front_mut() {
            let cause = f.0;
            f.1 -= 1;
            if f.1 == 0 {
                self.stalls.pop_front();
            }
            return self.stalled(cause, sys, trace);
        }
        if let Some(s) = &self.stages[RD] {
            if gte_busy && !s.fetch_error && Instr(s.word).waits_for_gte() {
                return self.stalled(Stall::Gte, sys, trace);
            }
            if Instr(s.word).is_muldiv_read() && c < self.muldiv_until {
                return self.stalled(Stall::MulDiv, sys, trace);
            }
        }
        if let Some(op) = self.stages[ALU].and_then(|s| s.mem) {
            if op.kind.is_memory() && !is_scratch(op.addr) && !self.cop0.isolated() {
                if op.kind.is_store() {
                    if self.wbuf.full() {
                        return self.stalled(Stall::WriteBufferFull, sys, trace);
                    }
                } else if !self.wbuf.is_empty() {
                    return self.stalled(Stall::WaitWriteBuffer, sys, trace);
                } else if sys.dma_active() {
                    return self.stalled(Stall::Dma, sys, trace);
                }
            }
        }
        if sys.dma_active() && !(icache::cached(self.pc, sys.cache_ctrl) && self.icache.hit(self.pc)) {
            return self.stalled(Stall::Dma, sys, trace);
        }

        // 1. MEM -> WB: the instruction retires
        let wb = self.stages[MEM].take();
        self.retired = wb.map(|s| s.pc);
        if let Some(m) = wb.and_then(|s| s.mem).filter(|m| matches!(m.kind, MemKind::Mtc2 | MemKind::Lwc2)) {
            self.gte.write(m.reg as u32, m.value);
        }
        // 2. ALU -> MEM: the memory access
        let mut mem = self.stages[ALU].take();
        let mem_cycles = match mem.as_mut() {
            Some(s) => self.memory(s, sys, trace),
            None => 1,
        };
        // 3. RD -> ALU: interrupt, or execute
        let mut alu = self.stages[RD].take();
        let mut flushed = false;
        if let Some(s) = alu.as_mut() {
            let result = if irq {
                // psx-spx, "Interrupts vs GTE Commands": the command runs, EPC still points at it
                if !s.fetch_error && Instr(s.word).is_gte_command() && self.cop0.sr & (1 << 30) != 0 {
                    self.gte.command(s.word);
                }
                Err((Exc::Int, 0))
            } else {
                self.execute(s, c)
            };
            if let Err((e, info)) = result {
                self.take_exception(e, s, info, c, trace);
                alu = None;
                flushed = true;
            }
        }
        // 4. the load's value reaches its register, unless its delay slot wrote it
        if let Some((reg, v)) = self.pending.take() {
            if alu.is_none_or(|s| s.wrote != Some(reg)) {
                self.set(reg as usize, v);
            }
        }
        // 5. IF -> RD: branches decide
        let mut rd = None;
        if flushed {
            self.stages[IF] = None;
            self.branch = None;
            self.next_delay = false;
        } else if let Some(s) = self.stages[IF].take() {
            if !s.fetch_error && Instr(s.word).is_branch() {
                self.next_delay = true;
                self.branch = self.resolve(&s);
            }
            rd = Some(s);
        }
        // 6. fetch
        let pc = self.pc;
        let delay = std::mem::take(&mut self.next_delay);
        let (fetched, fetch_cycles) = if pc & 3 != 0 {
            (Slot { pc, delay, fetch_error: true, ..Default::default() }, 1)
        } else {
            let (word, n) = self.fetch(pc, sys, trace);
            (Slot { pc, word, delay, ..Default::default() }, n)
        };
        self.pc = self.branch.take().unwrap_or(pc.wrapping_add(4));
        self.stages = [Some(fetched), rd, alu, mem, wb];
        if mem_cycles > 1 {
            self.stalls.push_back((Stall::Load, mem_cycles - 1));
        }
        if fetch_cycles > 1 {
            self.stalls.push_back((Stall::ICacheMiss, fetch_cycles - 1));
        }
        self.trace_stages(c, trace);
    }

    fn stalled(&mut self, cause: Stall, sys: &mut System, trace: &mut Trace) {
        let c = sys.cycle;
        self.stall_now = Some(cause);
        if matches!(cause, Stall::Load | Stall::ICacheMiss) {
            sys.cpu_bus(trace, cause.short());
        }
        trace.span(Lane::Stall, c, "stall", cause as u64, || cause.text().to_string());
        self.trace_stages(c, trace);
    }

    fn trace_stages(&self, c: u64, trace: &mut Trace) {
        if !trace.enabled {
            return;
        }
        for (k, s) in self.stages.iter().enumerate() {
            if let Some(s) = s {
                trace.span(LANES[k], c, "instr", s.pc as u64, || disasm(s.pc, s.word));
            }
        }
    }

    fn take_exception(&mut self, e: Exc, s: &Slot, info: u32, c: u64, trace: &mut Trace) {
        if matches!(e, Exc::AdEL | Exc::AdES) {
            self.cop0.badvaddr = info;
        }
        let ce = if e == Exc::CpU { info } else { 0 };
        self.pc = self.cop0.enter(e, s.pc, s.delay, ce);
        self.exception = Some((e, s.pc));
        let (pc, delay) = (s.pc, s.delay);
        trace.point(Lane::Alu, c, "exception", || {
            format!("{} at {pc:08X}{}", e.name(), if delay { " (in a delay slot)" } else { "" })
        });
    }

    /// IF: the word at `pc` and the cycles it took.
    fn fetch(&mut self, pc: u32, sys: &mut System, trace: &mut Trace) -> (u32, u32) {
        if icache::cached(pc, sys.cache_ctrl) {
            if self.icache.hit(pc) {
                return (self.icache.word(pc), 1);
            }
            let n = 4 - ((pc >> 2) & 3);
            let mut words = Vec::with_capacity(n as usize);
            let mut cycles = 0;
            for k in 0..n {
                let (v, t) = sys.read(pc + 4 * k, 4, trace);
                words.push(v);
                cycles += if k == 0 { t } else { super::timing::LINE_FILL_NEXT };
            }
            self.icache.fill(pc, &words);
            sys.cpu_bus(trace, "line fill");
            (words[0], cycles)
        } else {
            let (v, t) = sys.read(pc, 4, trace);
            sys.cpu_bus(trace, "fetch");
            (v, t)
        }
    }
}

fn put_slot(w: &mut Writer, s: &Option<Slot>) {
    w.bool(s.is_some());
    let s = s.unwrap_or_default();
    w.u32(s.pc);
    w.u32(s.word);
    w.bool(s.delay);
    w.bool(s.fetch_error);
    w.bool(s.mem.is_some());
    if let Some(m) = s.mem {
        w.u8(KINDS.iter().position(|k| *k == m.kind).unwrap() as u8);
        w.u32(m.addr);
        w.u8(m.reg);
        w.u32(m.value);
    }
    w.opt_u32(s.wrote.map(u32::from));
}

fn get_slot(r: &mut Reader) -> Option<Slot> {
    let some = r.bool();
    let mut s = Slot { pc: r.u32(), word: r.u32(), delay: r.bool(), fetch_error: r.bool(), ..Default::default() };
    if r.bool() {
        s.mem = Some(MemOp { kind: KINDS[r.u8() as usize], addr: r.u32(), reg: r.u8(), value: r.u32() });
    }
    s.wrote = r.opt_u32().map(|v| v as u8);
    some.then_some(s)
}

impl Component for Cpu {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u32(v));
        w.u32(self.hi);
        w.u32(self.lo);
        self.cop0.save(w);
        w.u32(self.pc);
        w.opt_u32(self.branch);
        w.bool(self.next_delay);
        self.stages.iter().for_each(|s| put_slot(w, s));
        self.icache.save(w);
        self.wbuf.save(w);
        w.u64(self.muldiv_until);
        w.u32(self.stalls.len() as u32);
        for (s, n) in &self.stalls {
            w.u8(STALLS.iter().position(|x| x == s).unwrap() as u8);
            w.u32(*n);
        }
        w.opt_u32(self.pending.map(|(r, _)| r as u32));
        w.u32(self.pending.map_or(0, |(_, v)| v));
        w.opt_u32(self.retired);
        self.gte.save(w);
        // what the last cycle stalled on, for the state shown at a snapshot's cycle
        w.opt_u32(self.stall_now.map(|s| STALLS.iter().position(|x| *x == s).unwrap() as u32));
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u32();
        }
        self.hi = r.u32();
        self.lo = r.u32();
        self.cop0.restore(r);
        self.pc = r.u32();
        self.branch = r.opt_u32();
        self.next_delay = r.bool();
        for s in &mut self.stages {
            *s = get_slot(r);
        }
        self.icache.restore(r);
        self.wbuf.restore(r);
        self.muldiv_until = r.u64();
        let n = r.u32();
        self.stalls = (0..n).map(|_| (STALLS[r.u8() as usize], r.u32())).collect();
        let reg = r.opt_u32();
        let v = r.u32();
        self.pending = reg.map(|reg| (reg as u8, v));
        self.retired = r.opt_u32();
        self.gte.restore(r);
        self.stall_now = r.opt_u32().map(|k| STALLS[k as usize]);
        self.mem_access = None;
        self.exception = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // encoders for the tests
    fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }
    fn r(funct: u32, rs: u32, rt: u32, rd: u32) -> u32 {
        (rs << 21) | (rt << 16) | (rd << 11) | funct
    }
    const NOP: u32 = 0;
    const HANG: u32 = 0x1000_FFFF; // b . (with a nop after it)
    const T0: u32 = 8;
    const T1: u32 = 9;
    const T2: u32 = 10;
    const T3: u32 = 11;
    const T4: u32 = 12;
    const S0: u32 = 16;
    const K0: u32 = 26;

    /// Code at 80010000h (cached), more code at `extra` (address, words); no BIOS.
    fn machine(code: &[u32], extra: &[(usize, &[u32])]) -> (Cpu, System) {
        let mut sys = System::new(vec![]);
        for (k, w) in code.iter().enumerate() {
            sys.ram.write32(0x1_0000 + 4 * k, *w);
        }
        for (at, words) in extra {
            for (k, w) in words.iter().enumerate() {
                sys.ram.write32(at + 4 * k, *w);
            }
        }
        sys.cache_ctrl = 0x0001_E988;
        let mut cpu = Cpu::new();
        cpu.cop0.sr = 0;
        cpu.redirect(0x8001_0000);
        (cpu, sys)
    }

    /// Runs `cycles` cycles; returns the stall causes seen.
    fn run(cpu: &mut Cpu, sys: &mut System, cycles: u64) -> Vec<Stall> {
        let mut t = Trace::default();
        let mut stalls = vec![];
        for _ in 0..cycles {
            sys.tick(&mut t);
            cpu.tick(sys, &mut t);
            sys.end_tick(&mut t);
            sys.cycle += 1;
            stalls.extend(cpu.stall_now);
        }
        stalls
    }

    #[test]
    fn results_are_bypassed_and_the_branch_delay_slot_runs() {
        let (mut cpu, mut sys) = machine(
            &[
                i(9, 0, T0, 5),  // addiu $t0, $zero, 5
                i(9, T0, T1, 3), // addiu $t1, $t0, 3: sees 5
                i(4, 0, 0, 2),   // beq $zero, $zero, +2
                i(9, 0, T2, 1),  // delay slot: runs
                i(9, 0, T2, 99), // skipped
                i(9, 0, T3, 7),
                HANG,
                NOP,
            ],
            &[],
        );
        run(&mut cpu, &mut sys, 300);
        assert_eq!((cpu.regs[T1 as usize], cpu.regs[T2 as usize], cpu.regs[T3 as usize]), (8, 1, 7));
    }

    #[test]
    fn the_load_delay_slot_sees_the_old_value() {
        let (mut cpu, mut sys) = machine(
            &[
                i(15, 0, S0, 0x8000),     // lui $s0, 8000h
                i(13, S0, S0, 0x2000),    // ori $s0, $s0, 2000h
                i(9, 0, T0, 1),           // $t0 = 1
                i(0x23, S0, T0, 0),       // lw $t0, 0($s0)
                r(33, T0, 0, T1),         // addu $t1, $t0, $zero: old value
                r(33, T0, 0, T2),         // addu $t2, $t0, $zero: loaded value
                i(0x23, S0, T3, 0),       // lw $t3, 0($s0)
                i(9, 0, T3, 7),           // delay slot writes $t3: the load is lost
                r(33, T3, 0, T4),         // $t4 = 7
                HANG,
                NOP,
            ],
            &[(0x2000, &[0x1234])],
        );
        run(&mut cpu, &mut sys, 400);
        assert_eq!(cpu.regs[T1 as usize], 1);
        assert_eq!(cpu.regs[T2 as usize], 0x1234);
        assert_eq!((cpu.regs[T3 as usize], cpu.regs[T4 as usize]), (7, 7));
    }

    #[test]
    fn mflo_waits_for_the_multiplier() {
        let (mut cpu, mut sys) =
            // the NOP puts MFLO's line fill before the MULT, not under it
            machine(&[i(9, 0, T0, 3), i(9, 0, T1, 7), NOP, r(24, T0, T1, 0), r(18, 0, 0, T2), HANG, NOP], &[]);
        let stalls = run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T2 as usize], 21);
        assert_eq!(stalls.iter().filter(|s| **s == Stall::MulDiv).count(), 5, "6 cycles, one overlapped");
    }

    #[test]
    fn syscall_goes_to_the_vector_with_epc_and_cause() {
        let (mut cpu, mut sys) = machine(&[0x0000_000C, NOP, HANG, NOP], &[(0x80, &[i(9, 0, K0, 0x55), HANG, NOP])]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[K0 as usize], 0x55);
        assert_eq!(cpu.cop0.epc, 0x8001_0000);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 8);
    }

    #[test]
    fn an_exception_in_a_delay_slot_points_epc_at_the_branch() {
        let (mut cpu, mut sys) = machine(&[i(4, 0, 0, 2), 0x0000_000C, NOP, HANG, NOP], &[(0x80, &[HANG, NOP])]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.cop0.epc, 0x8001_0000);
        assert_ne!(cpu.cop0.cause & (1 << 31), 0);
    }

    #[test]
    fn overflow_traps_and_leaves_the_register() {
        let (mut cpu, mut sys) = machine(
            &[i(15, 0, T0, 0x7FFF), i(13, T0, T0, 0xFFFF), i(9, 0, T1, 5), i(8, T0, T1, 1), NOP, HANG, NOP],
            &[(0x80, &[HANG, NOP])],
        );
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T1 as usize], 5);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 12);
        assert_eq!(cpu.cop0.epc, 0x8001_000C);
    }

    #[test]
    fn an_enabled_interrupt_is_taken_before_the_next_instruction() {
        let (mut cpu, mut sys) = machine(&[HANG, NOP], &[(0x80, &[i(9, 0, K0, 1), HANG, NOP])]);
        run(&mut cpu, &mut sys, 50);
        cpu.cop0.sr = 0x401; // IEc, IM2
        sys.irq.mask = 1;
        sys.irq.stat = 1;
        run(&mut cpu, &mut sys, 100);
        assert_eq!(cpu.regs[K0 as usize], 1);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 0);
        assert!(cpu.cop0.epc == 0x8001_0000 || cpu.cop0.epc == 0x8001_0004);
    }

    #[test]
    fn uncached_code_is_slower_and_cached_code_misses_once() {
        let loop_code = [i(9, T0, T0, 1), i(4, 0, 0, 0xFFFE), NOP]; // $t0++, b back
        let (mut cpu, mut sys) = machine(&loop_code, &[]);
        let stalls = run(&mut cpu, &mut sys, 2000);
        let cached = cpu.regs[T0 as usize];
        let misses = stalls.iter().filter(|s| **s == Stall::ICacheMiss).count();
        assert!(misses > 0 && misses < 20, "{misses} miss stalls");
        let (mut cpu, mut sys) = machine(&loop_code, &[]);
        cpu.redirect(0xA001_0000);
        run(&mut cpu, &mut sys, 2000);
        assert!(cpu.regs[T0 as usize] * 2 < cached, "uncached {} vs cached {cached}", cpu.regs[T0 as usize]);
    }

    #[test]
    fn slow_stores_fill_the_write_buffer_and_loads_wait_for_it() {
        let sw_mask = i(0x2B, S0, 0, 0xC00); // sw $zero, C00h($s0): an SPU register, 32 cycles
        let (mut cpu, mut sys) = machine(
            &[i(15, 0, S0, 0x1F80), i(13, S0, S0, 0x1000), sw_mask, sw_mask, sw_mask, sw_mask, sw_mask, sw_mask, i(0x23, S0, T0, 0x70), HANG, NOP],
            &[],
        );
        let stalls = run(&mut cpu, &mut sys, 300);
        assert!(stalls.contains(&Stall::WriteBufferFull));
        assert!(stalls.contains(&Stall::WaitWriteBuffer));
    }

    #[test]
    fn isolated_stores_invalidate_the_cache_and_skip_memory() {
        let mtc0_sr = |rt: u32| (16 << 26) | (4 << 21) | (rt << 16) | (12 << 11);
        let first = i(15, 0, T0, 1); // lui $t0, 1: Status.IsC
        let (mut cpu, mut sys) = machine(
            &[
                first,
                i(15, 0, S0, 0x8001), // lui $s0, 8001h
                mtc0_sr(T0),
                i(9, 0, T1, 7),
                i(0x2B, S0, T1, 0),      // sw $t1, 0($s0): invalidates the line of 80010000h
                i(0x2B, 0, T1, 0x2000),  // sw $t1, 2000h($zero)
                mtc0_sr(0),
                NOP,
                HANG,
                NOP,
            ],
            &[],
        );
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T1 as usize], 7);
        assert_eq!(sys.ram.read32(0x2000), 0, "isolated: memory untouched");
        assert_eq!(sys.ram.read32(0x1_0000), first);
        assert!(!cpu.icache.hit(0x8001_0000), "the line was invalidated");
    }

    #[test]
    fn dma_owning_the_bus_stalls_fetches_and_loads_wait_for_memory() {
        let (mut cpu, mut sys) = machine(&[i(0x23, 0, T0, 0x100), NOP, HANG, NOP], &[(0x100, &[0x55])]);
        let mut t = Trace::default();
        // DMA6 (OT clear) of 64 words: enable it in DPCR, then start it
        sys.write(0x1F80_10F0, 4, 0x0765_4321 | (1 << 27), 0xFFFF_FFFF, &mut t);
        sys.write(0x1F80_10E0, 4, 0x8000_1000 + 63 * 4, 0xFFFF_FFFF, &mut t);
        sys.write(0x1F80_10E4, 4, 64, 0xFFFF_FFFF, &mut t);
        sys.write(0x1F80_10E8, 4, 0x1100_0002, 0xFFFF_FFFF, &mut t);
        let stalls = run(&mut cpu, &mut sys, 300);
        assert!(stalls.iter().filter(|s| **s == Stall::Dma).count() >= 32, "the first fetch waits for the transfer");
        assert!(stalls.contains(&Stall::Load));
        assert_eq!(cpu.regs[T0 as usize], 0x55);
    }

    // GTE encoders: a command (sf=1), MFC2/MTC2/CTC2 (rt, rd), LWC2/SWC2 (rt, offset(rs))
    const SF: u32 = 1 << 19;
    fn cop2(f: u32) -> u32 {
        0x4A00_0000 | SF | f
    }
    fn c2(sub: u32, rt: u32, rd: u32) -> u32 {
        (18 << 26) | (sub << 21) | (rt << 16) | (rd << 11)
    }
    const RTPS: u32 = 0x01;
    const SQR: u32 = 0x28;
    const RTPT: u32 = 0x30;

    /// `machine` with COP2 usable, RT = identity, H = 1000 and V0 = (100, -50, 1000).
    fn gte_machine(code: &[u32]) -> (Cpu, System) {
        let (mut cpu, sys) = machine(code, &[(0x80, &[HANG, NOP])]);
        cpu.cop0.sr = 1 << 30;
        for (reg, v) in [(32, 0x1000), (34, 0x1000), (36, 0x1000), (58, 1000), (0, 0xFFCE_0064), (1, 1000)] {
            cpu.gte.write(reg, v);
        }
        (cpu, sys)
    }

    #[test]
    fn mfc2_right_after_rtpt_waits_for_the_gte() {
        // the NOPs put MFC2's line fill before RTPT, not under it
        let (mut cpu, mut sys) = gte_machine(&[NOP, NOP, NOP, cop2(RTPT), c2(0, T0, 12), HANG, NOP]);
        let mut t = Trace::on();
        let mut stalls = vec![];
        for _ in 0..300 {
            sys.tick(&mut t);
            cpu.tick(&mut sys, &mut t);
            sys.end_tick(&mut t);
            sys.cycle += 1;
            stalls.extend(cpu.stall_now);
        }
        assert_eq!(stalls.iter().filter(|s| **s == Stall::Gte).count(), 23, "RTPT's 23 cycles");
        assert_eq!(cpu.regs[T0 as usize], 0xFFCE_0064, "SXY0: V0 projected, (100, -50)");
        let runs: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::Gte).collect();
        assert_eq!(runs.len(), 1);
        let run = (runs[0].kind, runs[0].text.as_str(), runs[0].to - runs[0].from + 1);
        assert_eq!(run, ("gte", "RTPT sf=1 lm=0", 23));
    }

    #[test]
    fn transfers_into_the_gte_do_not_wait_for_it() {
        let (mut cpu, mut sys) = gte_machine(&[
            i(9, 0, T1, 0x1234),
            NOP,
            NOP,
            cop2(RTPT),
            c2(4, T1, 20),        // mtc2 $t1, RGB0: RTPT leaves it alone
            c2(6, T1, 59),        // ctc2 $t1, DQA
            i(0x32, 0, 21, 0x100), // lwc2 $21, 100h($zero): RGB1
            HANG,
            NOP,
        ]);
        sys.ram.write_slice(0x100, &0xCAFE_F00Du32.to_le_bytes());
        let stalls = run(&mut cpu, &mut sys, 300);
        assert!(!stalls.contains(&Stall::Gte), "{stalls:?}");
        assert_eq!(cpu.gte.read(20), 0x1234, "RGB0, from MTC2");
        assert_eq!(cpu.gte.read(21), 0xCAFE_F00D, "RGB1, from LWC2");
        assert_eq!(cpu.gte.read(59), 0x1234, "DQA, from CTC2");
    }

    #[test]
    fn mtc2_reaches_the_gte_at_write_back() {
        // SQR right after MTC2 still squares the old IR1 (0); one instruction later it sees 3
        let sqr = 0x4A00_0000 | SQR; // sf=0
        let (mut cpu, mut sys) = gte_machine(&[i(9, 0, T1, 3), c2(4, T1, 9), sqr, NOP, c2(0, T2, 25), NOP, HANG, NOP]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T2 as usize], 0);
        let (mut cpu, mut sys) = gte_machine(&[i(9, 0, T1, 3), c2(4, T1, 9), NOP, sqr, c2(0, T2, 25), NOP, HANG, NOP]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.regs[T2 as usize], 9);
    }

    #[test]
    fn mfc2_and_cfc2_have_a_load_delay() {
        let (mut cpu, mut sys) = gte_machine(&[
            i(9, 0, T0, 1),
            c2(0, T0, 1),     // mfc2 $t0, VZ0
            r(33, T0, 0, T1), // the old $t0
            r(33, T0, 0, T2), // VZ0
            c2(2, T3, 26),    // cfc2 $t3, H
            NOP,
            HANG,
            NOP,
        ]);
        run(&mut cpu, &mut sys, 300);
        assert_eq!((cpu.regs[T1 as usize], cpu.regs[T2 as usize], cpu.regs[T3 as usize]), (1, 1000, 1000));
    }

    #[test]
    fn lwc2_and_swc2_go_through_memory() {
        let (mut cpu, mut sys) = gte_machine(&[
            i(15, 0, S0, 0x8000),  // lui $s0, 8000h
            i(13, S0, S0, 0x2000), // ori $s0, $s0, 2000h
            i(0x32, S0, 9, 0),     // lwc2 $9, 0($s0): IR1
            NOP,
            i(0x3A, S0, 9, 4),     // swc2 $9, 4($s0)
            i(0x3A, S0, 1, 8),     // swc2 $1, 8($s0): VZ0
            HANG,
            NOP,
        ]);
        sys.ram.write32(0x2000, 0x0000_8001);
        run(&mut cpu, &mut sys, 300);
        assert_eq!(cpu.gte.read(9), 0xFFFF_8001, "IR1, sign-extended");
        assert_eq!((sys.ram.read32(0x2004), sys.ram.read32(0x2008)), (0xFFFF_8001, 1000));
    }

    #[test]
    fn cop2_without_cu2_is_coprocessor_unusable() {
        let (mut cpu, mut sys) = machine(&[NOP, cop2(RTPS), HANG, NOP], &[(0x80, &[HANG, NOP])]);
        run(&mut cpu, &mut sys, 100);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 11);
        assert_eq!((cpu.cop0.cause >> 28) & 3, 2, "CE: coprocessor 2");
        assert_eq!(cpu.cop0.epc, 0x8001_0004);
        assert_eq!(cpu.gte.op(), 0, "no command ran");
    }

    #[test]
    fn a_command_hit_by_an_interrupt_still_runs() {
        let (mut cpu, mut sys) = gte_machine(&[cop2(RTPS), NOP, HANG, NOP]);
        cpu.cop0.sr |= 0x401; // IEc, IM2
        sys.irq.mask = 1;
        sys.irq.stat = 1;
        run(&mut cpu, &mut sys, 100);
        assert_eq!((cpu.cop0.cause >> 2) & 0x1F, 0, "interrupt");
        assert_eq!(cpu.cop0.epc, 0x8001_0000, "EPC at the command");
        assert_eq!(cpu.gte.op(), SF | RTPS, "which ran anyway");
        assert_eq!(cpu.gte.read(14), 0xFFCE_0064);
    }

    #[test]
    fn instructions_retire_in_order() {
        let (mut cpu, mut sys) = machine(&[NOP, NOP, NOP, HANG, NOP], &[]);
        let mut t = Trace::default();
        let mut seen = vec![];
        for _ in 0..100 {
            sys.tick(&mut t);
            cpu.tick(&mut sys, &mut t);
            sys.end_tick(&mut t);
            sys.cycle += 1;
            seen.extend(cpu.retired);
        }
        assert_eq!(&seen[..4], &[0x8001_0000, 0x8001_0004, 0x8001_0008, 0x8001_000C]);
    }

    #[test]
    fn save_and_restore_continue_identically() {
        let code = [i(9, T0, T0, 1), r(24, T0, T0, 0), r(18, 0, 0, T1), i(0x2B, 0, T1, 0x100), i(4, 0, 0, 0xFFFB), NOP];
        let (mut a, mut sa) = machine(&code, &[]);
        run(&mut a, &mut sa, 777);
        let mut w = Writer::new();
        a.save(&mut w);
        sa.save(&mut w);
        let (mut b, mut sb) = machine(&[], &[]);
        let mut rd = Reader::new(&w.buf);
        b.restore(&mut rd);
        sb.restore(&mut rd);
        sb.ram.write_slice(0, sa.ram.bytes());
        b.scratch.write_slice(0, a.scratch.bytes());
        run(&mut a, &mut sa, 500);
        run(&mut b, &mut sb, 500);
        assert_eq!(a.regs, b.regs);
        assert_eq!(sa.ram.bytes(), sb.ram.bytes());
    }

    #[test]
    fn save_and_restore_in_the_middle_of_a_gte_command() {
        let (mut a, mut sa) = gte_machine(&[
            NOP,
            NOP,
            NOP,
            cop2(RTPT),
            i(0x32, 0, 21, 0x100), // lwc2 $21, 100h($zero): RGB1
            c2(0, T0, 12),         // mfc2 $t0, SXY2: waits for the GTE
            HANG,
            NOP,
        ]);
        sa.ram.write_slice(0x100, &0xCAFE_F00Du32.to_le_bytes());
        // stop with RTPT still running and the LWC2 value on its way to the GTE
        let in_flight = |cpu: &Cpu| {
            let lwc2 = cpu.stages.iter().flatten().any(|s| matches!(s.mem, Some(m) if m.kind == MemKind::Lwc2));
            cpu.gte.busy() > 0 && lwc2
        };
        let mut cycles = 0;
        while !in_flight(&a) {
            run(&mut a, &mut sa, 1);
            cycles += 1;
            assert!(cycles < 300, "never caught LWC2 in flight while the GTE was busy");
        }
        let mut w = Writer::new();
        a.save(&mut w);
        sa.save(&mut w);
        let (mut b, mut sb) = gte_machine(&[]);
        let mut rd = Reader::new(&w.buf);
        b.restore(&mut rd);
        sb.restore(&mut rd);
        sb.ram.write_slice(0, sa.ram.bytes());
        b.scratch.write_slice(0, a.scratch.bytes());
        let stalls_a = run(&mut a, &mut sa, 300);
        let stalls_b = run(&mut b, &mut sb, 300);
        assert!(stalls_a.contains(&Stall::Gte), "MFC2 waited for the GTE after the snapshot");
        assert_eq!(stalls_a, stalls_b);
        for reg in 0..64 {
            assert_eq!(a.gte.read(reg), b.gte.read(reg), "GTE register {reg}");
        }
        assert_eq!(a.gte.read(21), 0xCAFE_F00D);
        assert_eq!(a.regs, b.regs);
        assert_eq!(sa.cycle, sb.cycle);
    }
}
