//! The PlayStation: the CPU and the system, ticked once per CPU cycle. It starts either with
//! the EXE already in RAM (no BIOS: BIOS calls and unhandled exceptions stop the run with a
//! message), or at the reset vector of OpenBIOS, side-loading the EXE when the kernel jumps to
//! the shell at 80030000h, as MAME's and PCSX-Redux's fast boot do. With OpenBIOS, each call
//! through the A0h/B0h/C0h tables is recorded with its name, and a watchdog stops a kernel
//! stuck waiting for hardware the stubs don't model.

pub mod exe;
pub mod symbols;
pub mod timing;
pub mod irq;
pub mod timers;
pub mod video;
pub mod gpu;
pub mod spu;
pub mod mdec;
pub mod cdrom;
pub mod pad;
pub mod dma;
pub mod memctrl;
pub mod bus;
pub mod cpu;
pub mod breakpoint;
pub mod session;
mod state;

use self::bus::System;
use self::breakpoint::Breakpoint;
use self::cpu::cop0::Exc;
use self::cpu::icache::ICache;
use self::cpu::Cpu;
use self::exe::{parse_exe, Exe};
use self::symbols::Symbols;
use crate::{Component, Lane, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// The PlayStation's lanes, in display order.
pub fn lanes() -> Vec<Lane> {
    let mut v = vec![Lane::If, Lane::Rd, Lane::Alu, Lane::Mem, Lane::Wb, Lane::Gte, Lane::Stall, Lane::Bus];
    v.extend((0..7).map(Lane::Dma));
    v.push(Lane::Irq);
    v.extend((0..3).map(Lane::Timer));
    v.extend([Lane::Gpu, Lane::GpuFifo, Lane::Spu, Lane::Audio, Lane::Mdec, Lane::Cd, Lane::Pad, Lane::Bios]);
    v
}

pub const SHELL: u32 = 0x8003_0000;
const BIOS_SIZE: usize = 512 * 1024;
/// The kernel's function tables (A0h, B0h, C0h), in RAM.
const TABLES: [(u32, u32); 3] = [(0xA0, 0x200), (0xB0, 0x874), (0xC0, 0x674)];
/// A loop is "stuck" when its instructions stay within this many bytes (16 instructions).
const LOOP_BYTES: u32 = 64;
/// $sp without a BIOS, when the EXE's header gives no stack.
const DEFAULT_SP: u32 = 0x801F_FF00;

pub struct Bios {
    pub rom: Vec<u8>,
    pub symbols: Symbols,
}

pub struct Psx {
    pub cpu: Cpu,
    pub sys: System,
    pub symbols: Symbols,
    pub exe: Exe,
    pub bios_mode: bool,
    pub sideloaded: bool,
    /// Cycles a BIOS loop may last before the run stops.
    pub watchdog: u64,
    /// The retired PCs' range since `loop_since`.
    loop_lo: u32,
    loop_hi: u32,
    loop_since: u64,
    /// Settings, not machine state: neither saved nor restored.
    pub breakpoints: Vec<Breakpoint>,
    halted: Option<String>,
    stop: Option<Stop>,
    /// The sample the last tick made; taken in the same cycle, so not saved.
    sample: Option<(i16, i16)>,
}

fn phys(a: u32) -> u32 {
    a & 0x1FFF_FFFF
}

impl Psx {
    pub fn new(exe: &[u8], bios: Option<Bios>) -> Result<Psx, String> {
        let exe = parse_exe(exe)?;
        let (rom, symbols, bios_mode) = match bios {
            Some(b) if b.rom.len() != BIOS_SIZE => {
                return Err(format!("the BIOS must be {BIOS_SIZE} bytes, not {}", b.rom.len()))
            }
            Some(b) => (b.rom, b.symbols, true),
            None => (vec![], Symbols::default(), false),
        };
        let mut p = Psx {
            cpu: Cpu::new(),
            sys: System::new(rom),
            symbols,
            exe,
            bios_mode,
            sideloaded: false,
            watchdog: 5_000_000,
            loop_lo: 0,
            loop_hi: 0,
            loop_since: 0,
            breakpoints: vec![Breakpoint::Unmapped],
            halted: None,
            stop: None,
            sample: None,
        };
        if !bios_mode {
            // what the BIOS would leave: cache on, interrupts off, vectors in RAM
            p.sys.cache_ctrl = 0x0001_E988;
            p.cpu.cop0.sr = 0;
            p.load_exe();
            p.cpu.redirect(p.exe.pc);
        }
        Ok(p)
    }

    /// Copies the EXE's text into RAM and sets $gp, $sp and $fp. A header without a stack keeps
    /// the kernel's; without a BIOS there is none, so the stack starts near the top of RAM.
    fn load_exe(&mut self) {
        let at = (phys(self.exe.load) & 0x1F_FFFF) as usize;
        let n = self.exe.text.len().min(self.sys.ram.len() - at);
        self.sys.ram.write_slice(at, &self.exe.text[..n]);
        self.cpu.regs[28] = self.exe.gp;
        let sp = if self.exe.sp != 0 { self.exe.sp } else if self.bios_mode { 0 } else { DEFAULT_SP };
        if sp != 0 {
            self.cpu.regs[29] = sp;
            self.cpu.regs[30] = sp;
        }
    }

    fn sideload(&mut self, trace: &mut Trace) {
        self.load_exe();
        self.cpu.pc = self.exe.pc;
        self.cpu.icache = ICache::new();
        self.sideloaded = true;
        self.sys.happened.sideload = true;
        let (c, pc, n) = (self.sys.cycle, self.exe.pc, self.exe.text.len());
        trace.point(Lane::Bios, c, "sideload", || format!("EXE side-loaded at the shell: {n} bytes, entry {pc:08X}"));
    }

    fn halt(&mut self, why: String) {
        self.stop = Some(Stop::Error(why.clone()));
        self.halted = Some(why);
    }

    /// "B0:3D putchar" for a call through the kernel's tables, the function number in $t1.
    fn kernel_call(&self, at: u32) -> Option<String> {
        let &(entry, table) = TABLES.iter().find(|t| t.0 == phys(at))?;
        let n = self.cpu.regs[9] & 0xFF;
        let target = self.sys.ram.read32((table + 4 * n) as usize);
        let name = self.symbols.name_of(target).map(|s| format!(" {s}")).unwrap_or_default();
        Some(format!("{entry:02X}:{n:02X}{name}"))
    }

    fn checks(&mut self, trace: &mut Trace) {
        let c = self.sys.cycle;
        if let Some((e, pc)) = self.cpu.exception {
            let bev = self.cpu.cop0.sr & (1 << 22) != 0;
            if !self.bios_mode && (bev || self.sys.ram.read32(0x80) == 0) {
                return self.halt(format!(
                    "{} at {pc:08X} with no exception handler: there is no BIOS (enable \"Boot with OpenBIOS\") and nothing at 80000080h",
                    e.name()
                ));
            }
            if e == Exc::Int {
                trace.point(Lane::Irq, c, "interrupt", || format!("interrupt taken at {pc:08X}"));
            }
        }
        if let Some(pc) = self.cpu.retired {
            self.retire_checks(pc, trace);
        }
        if self.halted.is_none() {
            if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
                self.stop = Some(Stop::Breakpoint(why));
            }
        }
    }

    fn retire_checks(&mut self, pc: u32, trace: &mut Trace) {
        let c = self.sys.cycle;
        if let Some(call) = self.kernel_call(pc) {
            if !self.bios_mode {
                return self.halt(format!("BIOS call {call} at {pc:08X}: there is no BIOS; enable \"Boot with OpenBIOS\""));
            }
            trace.point(Lane::Bios, c, "kcall", || call);
        } else if !self.bios_mode && phys(pc) >= 0x1FC0_0000 && phys(pc) < 0x1FC8_0000 {
            return self.halt(format!("jump into the BIOS ROM ({pc:08X}): there is no BIOS; enable \"Boot with OpenBIOS\""));
        }
        if self.bios_mode && !self.sideloaded {
            let lo = self.loop_lo.min(pc);
            let hi = self.loop_hi.max(pc);
            if hi - lo >= LOOP_BYTES || self.loop_since == 0 {
                (self.loop_lo, self.loop_hi, self.loop_since) = (pc, pc, c.max(1));
            } else {
                (self.loop_lo, self.loop_hi) = (lo, hi);
                if c - self.loop_since >= self.watchdog {
                    let name = self.symbols.name_of(lo).map(|s| format!(" ({s})")).unwrap_or_default();
                    return self.halt(format!(
                        "the BIOS has looped between {lo:08X}{name} and {hi:08X} for {} cycles without reaching the shell: it is probably waiting for a device the stubs don't answer",
                        self.watchdog
                    ));
                }
            }
        }
    }
}

impl Machine for Psx {
    fn cycle(&self) -> u64 {
        self.sys.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        self.sys.tick(trace);
        let s = &mut self.sys;
        self.sample = s.spu.tick(s.cycle, &mut s.irq, trace);
        if self.bios_mode && !self.sideloaded && self.cpu.pc == SHELL {
            self.sideload(trace);
        }
        self.cpu.tick(&mut self.sys, trace);
        self.sys.end_tick(trace);
        self.checks(trace);
        self.sys.cycle += 1;
    }

    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.sample.take()
    }

    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / spu::SAMPLE_CYCLES) as usize
    }

    fn retired(&self) -> Option<u32> {
        self.cpu.retired
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        self.cpu.save(w);
        self.sys.save(w);
        w.bool(self.sideloaded);
        w.u32(self.loop_lo);
        w.u32(self.loop_hi);
        w.u64(self.loop_since);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cpu.restore(r);
        self.sys.restore(r);
        self.sideloaded = r.bool();
        self.loop_lo = r.u32();
        self.loop_hi = r.u32();
        self.loop_since = r.u64();
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
        self.sample = None;
    }

    /// RAM, scratchpad, VRAM, sound RAM.
    fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.sys.ram, &self.cpu.scratch, &self.sys.gpu.vram, &self.sys.spu.ram]
    }

    /// Input 0: port 1's pad, its buttons 1 = pressed (pad::BUTTONS).
    fn input(&mut self, port: u32, value: u32) {
        if port == 0 {
            self.sys.pad.set_buttons(value as u16);
        }
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.sys.ram, &mut self.cpu.scratch, &mut self.sys.gpu.vram, &mut self.sys.spu.ram]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::exe::tests::exe_bytes;
    use crate::Trace;

    fn i(op: u32, rs: u32, rt: u32, imm: u32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }
    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    const HANG: u32 = 0x1000_FFFF;
    const T0: u32 = 8;
    const T1: u32 = 9;
    const T2: u32 = 10;
    const RA: u32 = 31;

    fn run(p: &mut Psx, cycles: u64, t: &mut Trace) -> Option<Stop> {
        for _ in 0..cycles {
            p.tick(t);
            if let Some(s) = p.take_stop() {
                return Some(s);
            }
        }
        None
    }

    #[test]
    fn without_a_bios_the_exe_starts_at_once() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[i(9, 0, T0, 5), HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        assert_eq!(run(&mut p, 200, &mut Trace::default()), None);
        assert_eq!(p.cpu.regs[T0 as usize], 5);
        assert_eq!(p.cpu.regs[29], 0x801F_FFF0, "$sp from the header");
        assert_eq!(p.cpu.regs[28], 0x8001_8000, "$gp from the header");
    }

    #[test]
    fn without_a_bios_a_syscall_with_no_handler_halts() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[0x0000_000C, 0, HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        let Some(Stop::Error(e)) = run(&mut p, 200, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("syscall") && e.contains("80010000"), "{e}");
        assert!(p.halted().is_some());
    }

    #[test]
    fn without_a_bios_a_bios_call_halts() {
        // jal A0h: a BIOS function, which needs OpenBIOS
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[i(9, 0, T1, 0x3C), (3 << 26) | (0xA0 >> 2), 0, HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        let Some(Stop::Error(e)) = run(&mut p, 400, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("A0:3C") && e.contains("OpenBIOS"), "{e}");
    }

    #[test]
    fn gte_instructions_run() {
        let code = [
            i(15, 0, T0, 0x4000),            // lui $t0, 4000h: SR's CU2
            16 << 26 | 4 << 21 | T0 << 16 | 12 << 11, // mtc0 $t0, $12
            i(9, 0, T1, 7),                  // $t1 = 7
            18 << 26 | 4 << 21 | T1 << 16 | 9 << 11, // mtc2 $t1, $9: IR1
            0,
            0x4A00_0028,                     // sqr, sf=0
            18 << 26 | T2 << 16 | 25 << 11, // mfc2 $t2, $25: MAC1
            0,
            HANG,
            0,
        ];
        let mut p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap();
        assert_eq!(run(&mut p, 300, &mut Trace::default()), None);
        assert_eq!(p.cpu.regs[T2 as usize], 49, "7 squared");
        assert_eq!(p.cpu.gte.read(9), 49);
    }

    #[test]
    fn gte_instructions_without_cu2_stop_a_run_without_a_bios() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[0, 0x4A08_0001, HANG, 0]));
        let mut p = Psx::new(&exe, None).unwrap();
        let Some(Stop::Error(e)) = run(&mut p, 200, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("coprocessor unusable") && e.contains("80010004"), "{e}");
    }

    /// A 512 KB "BIOS" made of `code` at BFC00000h.
    fn rom(code: &[u32]) -> Vec<u8> {
        let mut r = words(code);
        r.resize(512 * 1024, 0);
        r
    }

    #[test]
    fn with_a_bios_the_exe_is_side_loaded_at_the_shell_and_kernel_calls_are_named() {
        let code = rom(&[
            i(9, 0, T1, 0x3D),        // $t1 = 3Dh
            i(9, 0, T0, 0xB0),        // $t0 = B0h
            T0 << 21 | RA << 11 | 9,  // jalr $ra, $t0
            0,
            i(15, 0, T0, 0x8003),     // lui $t0, 8003h
            T0 << 21 | 8,             // jr $t0
            0,
        ]);
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[i(9, 0, T2, 7), HANG, 0]));
        let mut p = Psx::new(&exe, Some(Bios { rom: code, symbols: Symbols::parse("00001000 T putchar\n") })).unwrap();
        p.sys.ram.write32(0x874 + 4 * 0x3D, 0x0000_1000);
        p.sys.ram.write32(0xB0, RA << 21 | 8); // jr $ra
        let mut t = Trace::on();
        assert_eq!(run(&mut p, 20_000, &mut t), None);
        assert!(p.sideloaded);
        assert_eq!(p.cpu.regs[T2 as usize], 7, "the EXE ran");
        assert!(t.points.iter().any(|e| e.kind == "kcall" && e.text == "B0:3D putchar"), "{:?}", t.points);
        assert!(t.points.iter().any(|e| e.kind == "sideload"));
    }

    #[test]
    fn the_watchdog_names_the_loop() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[HANG, 0]));
        let mut p = Psx::new(&exe, Some(Bios { rom: rom(&[HANG, 0]), symbols: Symbols::parse("1FC00000 T _reset\n") })).unwrap();
        p.watchdog = 50_000;
        let Some(Stop::Error(e)) = run(&mut p, 200_000, &mut Trace::default()) else { panic!("no stop") };
        assert!(e.contains("BFC00000") && e.contains("_reset"), "{e}");
    }

    #[test]
    fn a_bios_must_be_512_kb() {
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&[HANG, 0]));
        assert!(Psx::new(&exe, Some(Bios { rom: vec![0; 1000], symbols: Symbols::default() })).is_err());
        assert!(Psx::new(b"not an exe", None).is_err());
    }

    #[test]
    fn save_and_restore_continue_identically() {
        let code = [i(9, T0, T0, 1), 0x0108_0018, 0x0000_4812, i(0x2B, 0, T1, 0x100), i(4, 0, 0, 0xFFFB), 0];
        let exe = exe_bytes(0x8001_0000, 0x8001_0000, &words(&code));
        let mut a = Psx::new(&exe, None).unwrap();
        let mut t = Trace::default();
        run(&mut a, 3_333, &mut t);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Psx::new(&exe, None).unwrap();
        b.restore(&mut Reader::new(&w.buf));
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        run(&mut a, 5_000, &mut t);
        run(&mut b, 5_000, &mut t);
        assert_eq!(a.state_hash(), b.state_hash());
    }
}
