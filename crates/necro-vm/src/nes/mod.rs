//! The Nintendo Entertainment System (NTSC): a Ricoh 2A03 (a 6502 without decimal mode, with the
//! APU and the pads' ports) at 1.789773 MHz, the 2C02 PPU at three dots per CPU cycle, 2 KB of RAM
//! and a cartridge (`mapper.rs`). One timeline cycle is one CPU cycle.
//!
//! **A tick.** The CPU makes its cycle's bus access first (`Mos6502::tick` through `Bus`), then the
//! chips do their share of the cycle (`Bus::after_cpu`): the PPU's three dots, the APU's cycle.
//! On a cycle the CPU is halted (RDY low), the OAM and DMC DMAs do their cycle in the CPU's place
//! (`Bus::dma_cycle`); the stall lane names which. What the chips drive in cycle N (the PPU's NMI,
//! the APU's IRQ) is what the CPU samples at the top of cycle N + 1, as the core's timing model
//! wants (see `mos6502`'s module doc).
//!
//! **Power-on.** The CPU runs its RESET sequence (seven cycles, then the vector at $FFFC); the
//! PPU starts at a fixed dot (`timing::POWER_ON_DOT`), so every run is the same.
//!
//! **A JAM** halts the machine with an error naming the opcode and its address.
//!
//! **In the debugger**: the lanes (`lanes.rs`), the breakpoints (`breakpoint.rs`), the state
//! (`state.rs`) and the rest of `Debuggable` (`debuggable.rs`).

pub mod apu;
pub mod breakpoint;
pub mod bus;
pub mod debuggable;
pub mod lanes;
pub mod mapper;
pub mod pad;
pub mod palette;
pub mod ppu;
pub mod state;
pub mod timing;

pub use self::breakpoint::Breakpoint;
pub use self::bus::Bus;
pub use self::lanes::lanes;
pub use self::mapper::{Cartridge, Mapper, Mirroring};
use self::bus::DmaWork;
use self::lanes::{Before, Happened};
use crate::mos6502::debug::{trace_cycle, CommonBreak};
use crate::mos6502::{Mos6502, Tick, Variant};
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// The console with a cartridge in it.
pub struct Nes {
    pub cpu: Mos6502,
    pub bus: Bus,
    /// The breakpoints, settings rather than machine state (neither saved nor restored), split so
    /// that a tick with no chip breakpoint and no trace needn't work out what the chips did: the
    /// 6502's (`jam` always among them) and the chips' (`set_breakpoints` fills both).
    pub common: Vec<CommonBreak>,
    pub chips: Vec<Breakpoint>,
    /// What the last tick's CPU cycle did.
    pub last_tick: Tick,
    stop: Option<Stop>,
    halted: Option<String>,
}

impl Nes {
    /// A console at power-on with the iNES (or NES 2.0) file `rom` in its slot.
    pub fn new(rom: &[u8]) -> Result<Nes, String> {
        let cart = Cartridge::from_ines(rom)?;
        Ok(Nes {
            cpu: Mos6502::new(Variant::Ricoh2A03),
            bus: Bus::new(cart),
            common: vec![CommonBreak::Jam],
            chips: vec![],
            last_tick: Tick::Busy,
            stop: None,
            halted: None,
        })
    }

    /// The CPU's view of memory without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        use crate::mos6502::Mos6502Bus;
        self.bus.peek(addr)
    }
}

impl Machine for Nes {
    fn cycle(&self) -> u64 {
        self.bus.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        let cycle = self.bus.cycle;
        // what the chips did is only worked out for the trace or a chip breakpoint
        let watch = trace.enabled || !self.chips.is_empty();
        let before = watch.then(|| Before::of(&self.bus));
        let tick = self.cpu.tick(&mut self.bus);
        let mut dma = DmaWork::default();
        if let Tick::Stalled { addr } = tick {
            dma = self.bus.dma_cycle(addr);
        }
        self.last_tick = tick;
        self.bus.after_cpu();
        let bus = &self.bus;
        trace_cycle(trace, cycle, &self.cpu, tick, dma.cause(), &|a| {
            use crate::mos6502::Mos6502Bus;
            bus.peek(a)
        });
        let mut why = self.common.iter().find_map(|b| b.hit(&self.cpu, tick));
        if let Some(before) = before {
            let happened = Happened::of(&before, &self.cpu, &self.bus, dma);
            lanes::trace(trace, cycle, self, &before, &happened);
            why = why.or_else(|| self.chips.iter().find_map(|b| b.hit(self, tick, &happened)));
        }
        if let Some(why) = why {
            self.stop = Some(Stop::Breakpoint(why));
        }
        if let (Some(op), Tick::Jammed) = (self.cpu.jammed, tick) {
            let why = format!("JAM opcode {op:02X} at {:04X}", self.cpu.running.pc);
            self.halted = Some(why.clone());
            self.stop = Some(Stop::Error(why));
        }
    }

    fn retired(&self) -> Option<u32> {
        match self.last_tick {
            Tick::Retired { pc } => Some(pc as u32),
            _ => None,
        }
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        self.cpu.save(w);
        self.bus.save(w);
        save_tick(w, self.last_tick);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cpu.restore(r);
        self.bus.restore(r);
        self.last_tick = restore_tick(r);
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
    }

    /// Work RAM, PRG RAM, CHR RAM (if the cartridge has some), VRAM, palette RAM, OAM and the frame.
    fn memories(&self) -> Vec<&PagedMem> {
        let mut m = vec![&self.bus.ram];
        m.extend(self.bus.cart.memories());
        m.extend(self.bus.ppu.memories());
        m
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let mut m = vec![&mut self.bus.ram];
        m.extend(self.bus.cart.memories_mut());
        m.extend(self.bus.ppu.memories_mut());
        m
    }

    /// The APU's sample, every `timing::SAMPLE_CYCLES` cycles.
    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.bus.apu.sample.take()
    }

    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / timing::SAMPLE_CYCLES) as usize
    }

    /// Ports 0 and 1 are pads 1 and 2: their buttons, 1 = pressed, bit 0 A, 1 B, 2 Select, 3 Start,
    /// 4 Up, 5 Down, 6 Left, 7 Right (`pad`'s constants).
    fn input(&mut self, port: u32, value: u32) {
        if port < 2 {
            self.bus.pads.set(port as usize, value as u8);
        }
    }
}

fn save_tick(w: &mut Writer, t: Tick) {
    let (kind, v) = match t {
        Tick::Busy => (0, 0),
        Tick::Retired { pc } => (1, pc),
        Tick::Interrupt { vector } => (2, vector),
        Tick::Stalled { addr } => (3, addr),
        Tick::Jammed => (4, 0),
    };
    w.u8(kind);
    w.u16(v);
}

fn restore_tick(r: &mut Reader) -> Tick {
    let (kind, v) = (r.u8(), r.u16());
    match kind {
        0 => Tick::Busy,
        1 => Tick::Retired { pc: v },
        2 => Tick::Interrupt { vector: v },
        3 => Tick::Stalled { addr: v },
        _ => Tick::Jammed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An NROM file: 16 KB of PRG at $C000 holding `code` at $C000, the vectors pointing there
    /// (NMI and IRQ at an RTI at $C100), 8 KB of CHR.
    pub(crate) fn rom(code: &[u8]) -> Vec<u8> {
        let mut f = b"NES\x1A\x01\x01\x00\x00".to_vec();
        f.resize(16, 0);
        let mut prg = vec![0xEA; 0x4000];
        prg[..code.len()].copy_from_slice(code);
        prg[0x100] = 0x40;
        prg[0x3FFA..].copy_from_slice(&[0x00, 0xC1, 0x00, 0xC0, 0x00, 0xC1]);
        f.extend(prg);
        f.resize(16 + 0x4000 + 0x2000, 0);
        f
    }

    fn run(n: &mut Nes, cycles: u64) {
        let mut t = Trace::default();
        for _ in 0..cycles {
            n.tick(&mut t);
        }
    }

    #[test]
    fn a_program_at_c000_writes_ram() {
        // LDX #0; loop: TXA; STA $0300,X; INX; BNE loop; JMP *
        let code = [0xA2, 0x00, 0x8A, 0x9D, 0x00, 0x03, 0xE8, 0xD0, 0xF9, 0x4C, 0x09, 0xC0];
        let mut n = Nes::new(&rom(&code)).unwrap();
        run(&mut n, 7 + 2 + 256 * 13 + 10);
        for i in 0..256 {
            assert_eq!(n.bus.ram.read8(0x300 + i), i as u8);
        }
        assert_eq!(n.cpu.pc & 0xFFF0, 0xC000);
        assert_eq!(n.peek(0x0B05), 5, "RAM's mirror");
    }

    #[test]
    fn a_jam_halts_the_machine() {
        let mut n = Nes::new(&rom(&[0xEA, 0x02])).unwrap();
        run(&mut n, 30);
        assert_eq!(n.halted().as_deref(), Some("JAM opcode 02 at C001"));
        assert!(matches!(n.take_stop(), Some(Stop::Error(_))));
        let c = n.cycle();
        run(&mut n, 5);
        assert_eq!(n.cycle(), c, "halted for good");
    }

    #[test]
    fn save_and_restore_continue_identically() {
        // a loop that counts in RAM: INC $10; JMP $C000
        let r = rom(&[0xE6, 0x10, 0x4C, 0x00, 0xC0]);
        let mut a = Nes::new(&r).unwrap();
        run(&mut a, 3_333);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Nes::new(&r).unwrap();
        let mut rd = Reader::new(&w.buf);
        b.restore(&mut rd);
        assert!(rd.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        run(&mut a, 50_000);
        run(&mut b, 50_000);
        assert_eq!(a.state_hash(), b.state_hash());
        assert_ne!(a.bus.ram.read8(0x10), 0);
    }

    /// Runs `prefix` then LDA #$02; STA $4014; NOPs, with RAM $0200-$02FF holding 255 - i; the
    /// cycles the CPU was halted, and the CPU cycle of the STA's write.
    fn oam_dma(prefix: &[u8]) -> (Nes, u64, u64) {
        let mut code = prefix.to_vec();
        code.extend([0xA9, 0x02, 0x8D, 0x14, 0x40]);
        let mut n = Nes::new(&rom(&code)).unwrap();
        for i in 0..256 {
            n.bus.ram.write8(0x200 + i, 255 - i as u8);
        }
        let mut t = Trace::on();
        let (mut stalled, mut write) = (0, 0);
        for _ in 0..700 {
            n.tick(&mut t);
            if matches!(n.last_tick, Tick::Stalled { .. }) {
                stalled += 1;
            }
            if n.cpu.last.addr == 0x4014 && n.cpu.last.kind.is_write() && !n.cpu.stalled {
                write = n.cycle() - 1;
            }
        }
        let stall_runs: Vec<String> =
            t.runs.iter().filter(|r| r.lane == crate::Lane::Stall).map(|r| r.text.clone()).collect();
        assert_eq!(stall_runs.len(), 1);
        assert!(stall_runs[0].starts_with("OAM DMA: read at C0"), "{stall_runs:?}");
        (n, stalled, write)
    }

    #[test]
    fn oam_dma_halts_the_cpu_513_or_514_cycles_and_copies_the_page() {
        // NOP (2 cycles) or LDA $00 (3) first: the write lands on cycles of both parities
        let (a, stalled_a, write_a) = oam_dma(&[0xEA]);
        let (b, stalled_b, write_b) = oam_dma(&[0xA5, 0x00]);
        assert_ne!(write_a % 2, write_b % 2);
        // the halt is the cycle after the write; with gets on even cycles, a halt on an odd cycle
        // is followed by a get, one on an even cycle needs an alignment cycle
        for (stalled, write) in [(stalled_a, write_a), (stalled_b, write_b)] {
            let halt = write + 1;
            assert_eq!(stalled, if halt % 2 == 1 { 513 } else { 514 }, "write in cycle {write}");
        }
        for n in [a, b] {
            assert!(!n.bus.oam_dma.active);
            for i in 0..256 {
                // an attribute byte loses bits 2-4
                let mask = if i % 4 == 2 { 0xE3 } else { 0xFF };
                assert_eq!(n.bus.ppu.oam.read8(i), (255 - i as u8) & mask);
            }
        }
    }

    /// Runs `prefix`, then a DMC sample of `len` bytes (`$4013` = len / 16) at rate 15 (54 cycles a
    /// bit) started by a $4015 write, then a JMP to itself, for `cycles`: the lengths of the runs of halted
    /// cycles, and the stall lane's texts.
    fn dmc_dma(prefix: &[u8], len16: u8, cycles: u64) -> (Vec<u64>, Vec<String>) {
        let mut code = prefix.to_vec();
        // LDA #$0F; STA $4010; LDA #0; STA $4012; LDA #len16; STA $4013; LDA #$10; STA $4015
        code.extend([0xA9, 0x0F, 0x8D, 0x10, 0x40, 0xA9, 0x00, 0x8D, 0x12, 0x40]);
        code.extend([0xA9, len16, 0x8D, 0x13, 0x40, 0xA9, 0x10, 0x8D, 0x15, 0x40]);
        // JMP *: reads only, so no write delays a halt
        let at = 0xC000 + code.len() as u16;
        code.extend([0x4C, at as u8, (at >> 8) as u8]);
        let mut n = Nes::new(&rom(&code)).unwrap();
        let mut t = Trace::on();
        let (mut runs, mut run) = (vec![], 0);
        for _ in 0..cycles {
            n.tick(&mut t);
            if matches!(n.last_tick, Tick::Stalled { .. }) {
                run += 1;
            } else if run > 0 {
                runs.push(run);
                run = 0;
            }
        }
        let texts = t.runs.iter().filter(|r| r.lane == crate::Lane::Stall).map(|r| r.text.clone()).collect();
        (runs, texts)
    }

    #[test]
    fn a_dmc_load_dma_stalls_3_cycles_and_a_reload_4() {
        // 17 bytes: the load fills the buffer, then each byte the output unit takes is reloaded
        let (runs, texts) = dmc_dma(&[], 1, 54 * 8 * 20);
        assert_eq!(runs.len(), 17, "{runs:?}");
        assert_eq!(runs[0], 3, "the load");
        assert!(runs[1..].iter().all(|&r| r == 4), "the reloads: {runs:?}");
        assert!(texts.iter().all(|t| t.starts_with("DMC DMA")), "{texts:?}");
        // a load is the same with the write on the other parity
        let (runs, _) = dmc_dma(&[0xA5, 0x00], 0, 100);
        assert_eq!(runs, [3]);
    }

    #[test]
    fn a_dmc_fetch_during_oam_dma_costs_2_cycles() {
        // the sample plays from the start; OAM DMA in a loop: LDA #2; STA $4014; JMP back
        let mut stalls = vec![];
        for nops in 0..4u8 {
            let mut code = vec![0xEA; nops as usize];
            code.extend([0xA9, 0x0F, 0x8D, 0x10, 0x40, 0xA9, 0x00, 0x8D, 0x12, 0x40, 0xA9, 0xFF, 0x8D, 0x13, 0x40]);
            code.extend([0xA9, 0x10, 0x8D, 0x15, 0x40]);
            let at = 0xC000 + code.len() as u16;
            code.extend([0xA9, 0x02, 0x8D, 0x14, 0x40, 0x4C, at as u8, (at >> 8) as u8]);
            let mut n = Nes::new(&rom(&code)).unwrap();
            let mut t = Trace::on();
            let (mut run, mut runs) = (0u64, vec![]);
            for _ in 0..20_000 {
                n.tick(&mut t);
                if matches!(n.last_tick, Tick::Stalled { .. }) {
                    run += 1;
                } else if run > 0 {
                    runs.push(run);
                    run = 0;
                }
            }
            stalls.extend(runs);
            let both =
                t.runs.iter().filter(|r| r.lane == crate::Lane::Stall).any(|r| r.text.contains("DMC DMA and OAM"));
            assert!(both, "a cycle both DMAs worked on");
        }
        // each OAM DMA is 513 or 514 cycles, plus usually 2 for a DMC fetch inside it (1 or 3 near
        // its end); a fetch every 432 cycles lands in most of the 522-cycle loops
        let oam: Vec<u64> = stalls.iter().copied().filter(|&r| r > 500).collect();
        assert!(oam.iter().all(|&r| (513..=517).contains(&r)), "{oam:?}");
        let count = |n| oam.iter().filter(|&&r| r == n).count();
        assert!(count(515) > oam.len() / 2, "{oam:?}");
        assert!(count(517) > 0, "a fetch at the end: 514 + 3");
    }

    #[test]
    fn the_pads_are_ports_0_and_1() {
        // LDA #1; STA $4016; LDA #0; STA $4016; LDA $4017; STA $00; JMP *
        let code = [0xA9, 0x01, 0x8D, 0x16, 0x40, 0xA9, 0x00, 0x8D, 0x16, 0x40, 0xAD, 0x17, 0x40, 0x85, 0x00];
        let mut code = code.to_vec();
        code.extend([0x4C, 0x0F, 0xC0]);
        let mut n = Nes::new(&rom(&code)).unwrap();
        n.input(1, pad::A as u32);
        run(&mut n, 40);
        assert_eq!(n.bus.ram.read8(0) & 0x1F, 1);
    }
}
