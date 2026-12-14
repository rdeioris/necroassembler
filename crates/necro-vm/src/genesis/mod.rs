//! The Sega Mega Drive (Genesis): a 68000 at 7.67 MHz, a Z80, the VDP and the YM2612 and PSG.
//! One timeline cycle is one 68000 clock.
//!
//! The machine owns the 68000 and the system (`bus.rs`: the ROM, work RAM, I/O, TMSS, the Z80 and
//! the chips still to come) and ticks them once a cycle: the VDP first, 7 master clocks; a VDP DMA
//! reads its word from the 68000's bus while the 68000 has granted it; then the Z80, a T-state
//! every 15 master clocks (`z80.rs`, its bus `z80bus.rs`); then the 68000, whose bus cycles reach
//! the system through `CpuBus`. After the tick the breakpoints look at what the cycle did. It
//! starts at reset: the 68000 reads its SSP and PC from the cartridge's vectors; the Z80 starts
//! held in reset.
//!
//! All the memories are bytes in address order, as the 68000 sees them; `PagedMem` is
//! little-endian, so 68000 words go through `be16` and `set_be16`.

pub mod breakpoint;
pub mod bus;
mod debuggable;
pub mod io;
pub mod lanes;
pub mod m68k;
pub mod sound;
mod state;
pub mod timing;
pub mod vdp;
pub mod z80;
pub mod z80bus;

pub use self::breakpoint::Breakpoint;
pub use self::bus::{Happened, System};
pub use self::lanes::lanes;
use self::m68k::M68k;
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// Big-endian word access to a memory kept in address order.
pub fn be16(m: &PagedMem, a: usize) -> u16 {
    u16::from_be_bytes([m.read8(a), m.read8(a + 1)])
}

pub fn set_be16(m: &mut PagedMem, a: usize, v: u16) {
    m.write_slice(a, &v.to_be_bytes());
}

pub struct Genesis {
    pub cpu: M68k,
    pub sys: System,
    /// Settings, not machine state: neither saved nor restored. `unmapped` and `tmss` are on from
    /// the start.
    pub breakpoints: Vec<Breakpoint>,
    cycle: u64,
    stop: Option<Stop>,
    halted: Option<String>,
    /// The audio sample the last tick made, if it ended one (taken right after the tick, so not
    /// saved).
    sample: Option<(i16, i16)>,
}

impl Genesis {
    /// A machine with `rom` in the cartridge slot, reset.
    pub fn new(rom: &[u8]) -> Result<Genesis, String> {
        if rom.len() < 8 {
            return Err(format!(
                "a Mega Drive ROM starts with the 68000's stack pointer and PC (8 bytes); this one has {}",
                rom.len()
            ));
        }
        let mut g = Genesis {
            cpu: M68k::new(),
            sys: System::new(rom),
            breakpoints: vec![Breakpoint::Unmapped, Breakpoint::Tmss],
            cycle: 0,
            stop: None,
            halted: None,
            sample: None,
        };
        g.reset();
        Ok(g)
    }

    /// Resets the 68000 (the console's reset line; the VDP and the rest keep their state), and
    /// abandons a bus cycle it had in progress.
    pub fn reset(&mut self) {
        self.cpu.reset();
        self.sys.cpu_reset();
    }

    /// The 68000's view of memory without side effects (VDP ports and I/O read as 0).
    pub fn peek(&self, addr: u32) -> u8 {
        self.sys.peek8(addr)
    }
}

impl Machine for Genesis {
    fn cycle(&self) -> u64 {
        self.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        self.sys.happened = Happened::default();
        // the VDP first: a data port write waiting on a full FIFO is taken on the clock of the slot
        // that drains it. ESTIMATE: no extra clock of latency; BlastEm 1.0 didn't settle it
        // (timing.rs)
        self.sys.vdp.tick(timing::MCLK_PER_CPU, trace, self.cycle);
        // a DMA from the 68000's bus reads its word while the 68000 has given up the bus (and the
        // Z80's bank window doesn't hold it)
        let granted = self.cpu.bus_granted();
        self.sys.dma_cycle(granted && !self.sys.z80.holds_68k_bus(), trace, self.cycle);
        // the Z80's bank window takes the 68000's bus between its bus cycles, if no DMA has it
        let m68k_free = granted && !self.sys.vdp.wants_bus();
        self.sys.z80_tick(m68k_free, trace, self.cycle);
        // the YM2612 after the Z80 and before the 68000 (the PSG steps inside `z80_tick`, on the
        // Z80's clock); at a sample's end, the mixed sample and what the sample did
        self.sample = self.sys.sound.ym_tick(trace, self.cycle);
        if self.sample.is_some() {
            let ym = &self.sys.sound.ym;
            self.sys.happened.ym_key_on = ym.key_edges().0;
            self.sys.happened.ym_overflow = ym.overflows();
        }
        self.sys.io.trace_pad(trace, self.cycle);
        self.cpu.tick(&mut self.sys, trace, self.cycle);
        self.sys.z80.stall_tick();
        self.cycle += 1;
        if let Some(why) = &self.cpu.halted {
            self.halted = Some(why.clone());
            self.stop = Some(Stop::Error(why.clone()));
            return;
        }
        if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
            self.stop = Some(Stop::Breakpoint(why));
            // `z80step` is one-shot: gone once a Z80 instruction has retired
            if self.sys.happened.z80_pc.is_some() {
                self.breakpoints.retain(|b| *b != Breakpoint::Z80Step);
            }
        }
    }

    fn retired(&self) -> Option<u32> {
        self.cpu.retired
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.sample.take()
    }

    /// A sample ends every 144 ticks from power-on: the YM2612's prescaler and slot are never
    /// reset.
    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / sound::ym::SAMPLE_TICKS as u64) as usize
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        self.cpu.save(w);
        self.sys.save(w);
        w.u64(self.cycle);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cpu.restore(r);
        self.sys.restore(r);
        self.cycle = r.u64();
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
        self.sample = None;
    }

    /// Work RAM, the Z80's RAM, VRAM, CRAM, VSRAM and the frame buffer, in the order they were
    /// added.
    fn memories(&self) -> Vec<&PagedMem> {
        let v = &self.sys.vdp;
        vec![&self.sys.ram, &self.sys.z80.ram, &v.vram, &v.cram, &v.vsram, &v.frame_buffer]
    }

    /// Port 0 is the pad in port 1: its buttons, 1 = pressed, bit 0 Up, 1 Down, 2 Left, 3 Right,
    /// 4 B, 5 C, 6 A, 7 Start.
    fn input(&mut self, port: u32, value: u32) {
        if port == 0 {
            self.sys.io.pad = value as u8;
        }
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let v = &mut self.sys.vdp;
        vec![&mut self.sys.ram, &mut self.sys.z80.ram, &mut v.vram, &mut v.cram, &mut v.vsram, &mut v.frame_buffer]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lane;

    #[test]
    fn a_rom_boots_from_its_vectors() {
        // vectors: SSP FFFE00h, PC 200h; at 200h: moveq #5,d0; bra.s *
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x204].copy_from_slice(&[0x70, 0x05, 0x60, 0xFE]);
        let mut g = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..200 {
            g.tick(&mut t);
        }
        assert_eq!(g.cpu.d[0], 5);
        assert_eq!(g.cpu.a[7], 0x00FF_FE00);
    }

    #[test]
    fn a_rom_too_small_for_its_vectors_is_refused() {
        assert!(Genesis::new(&[0; 4]).is_err());
    }

    #[test]
    fn be16_is_big_endian_in_address_order() {
        let mut m = PagedMem::new(16);
        set_be16(&mut m, 2, 0x1234);
        assert_eq!(m.read8(2), 0x12);
        assert_eq!(m.read8(3), 0x34);
        assert_eq!(be16(&m, 2), 0x1234);
    }

    /// Vectors SSP FFFE00h, PC 200h; at 200h: a loop that counts in RAM.
    fn counting_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        // addq.l #1,d0 ; move.l d0,$FF0000 ; mulu d0,d1 ; bra.s 200h
        let code = [0x52, 0x80, 0x23, 0xC0, 0x00, 0xFF, 0x00, 0x00, 0xC2, 0xC0, 0x60, 0xF4];
        rom[0x200..0x200 + code.len()].copy_from_slice(&code);
        rom
    }

    #[test]
    fn the_68k_lane_shows_the_disassembly() {
        let mut g = Genesis::new(&counting_rom()).unwrap();
        let mut t = Trace::on();
        for _ in 0..200 {
            g.tick(&mut t);
        }
        let texts: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::M68k).map(|r| r.text.as_str()).collect();
        assert!(texts.contains(&"addq.l #1,d0"), "{texts:?}");
        assert!(texts.iter().any(|s| s.starts_with("move.l d0,$")), "{texts:?}");
    }

    #[test]
    fn save_and_restore_continue_identically() {
        let rom = counting_rom();
        let mut a = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..3_333 {
            a.tick(&mut t);
        }
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Genesis::new(&rom).unwrap();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        for _ in 0..5_000 {
            a.tick(&mut t);
            b.tick(&mut t);
        }
        assert_eq!(a.cycle(), b.cycle());
        assert_eq!(a.state_hash(), b.state_hash());
    }

    /// Vectors SSP FFFE00h, PC 200h, level 6 autovector 300h. At 200h: unlock TMSS, turn VINT on,
    /// unmask interrupts and loop; at 300h the handler counts VINTs at FF0000h.
    fn vint_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x78..0x7C].copy_from_slice(&[0x00, 0x00, 0x03, 0x00]);
        let code = [
            0x23, 0xFC, 0x53, 0x45, 0x47, 0x41, 0x00, 0xA1, 0x40, 0x00, // move.l #'SEGA',$A14000
            0x33, 0xFC, 0x81, 0x64, 0x00, 0xC0, 0x00, 0x04, // move.w #$8164,$C00004
            0x46, 0xFC, 0x20, 0x00, // move.w #$2000,sr
            0x60, 0xFE, // bra.s *
        ];
        rom[0x200..0x200 + code.len()].copy_from_slice(&code);
        // addq.w #1,$FF0000 ; rte
        rom[0x300..0x308].copy_from_slice(&[0x52, 0x79, 0x00, 0xFF, 0x00, 0x00, 0x4E, 0x73]);
        rom
    }

    #[test]
    fn vint_reaches_the_68000_and_is_acknowledged() {
        let mut g = Genesis::new(&vint_rom()).unwrap();
        let mut t = Trace::on();
        for _ in 0..3 * timing::CPU_PER_FRAME {
            g.tick(&mut t);
            assert!(g.take_stop().is_none());
        }
        assert_eq!(be16(&g.sys.ram, 0), 3, "one VINT a frame");
        assert!(!g.sys.vdp.vint_pending);
        let irq: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Irq).map(|p| p.text.as_str()).collect();
        assert_eq!(irq[..2], ["VINT raised (level 6)", "level 6 acknowledged"]);
    }

    #[test]
    fn a_snapshot_in_the_middle_of_an_iack_continues_identically() {
        let rom = vint_rom();
        let mut a = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        // into the IACK's VPA wait, a few clocks in
        let mut waits = 0;
        while waits < 3 {
            a.tick(&mut t);
            assert!(a.cycle() < 2 * timing::CPU_PER_FRAME, "no IACK");
            waits = if a.cpu.waiting == Some(m68k::VPA) { waits + 1 } else { 0 };
        }
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Genesis::new(&rom).unwrap();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        let (mut ta, mut tb) = (Trace::on(), Trace::on());
        for _ in 0..2_000 {
            a.tick(&mut ta);
            b.tick(&mut tb);
        }
        assert_eq!(a.cycle(), b.cycle());
        assert_eq!(a.state_hash(), b.state_hash());
        let log = |t: &Trace| -> Vec<(u64, u64, String)> {
            t.runs.iter().filter(|r| r.lane == Lane::Bus).map(|r| (r.from, r.to, r.text.clone())).collect()
        };
        assert!(log(&ta).iter().any(|(_, _, s)| s.contains("FF0000")), "the handler ran: {:?}", log(&ta));
        assert_eq!(log(&ta), log(&tb));
        assert_eq!(be16(&b.sys.ram, 0), 1);
    }

    #[test]
    fn a_reset_abandons_an_iack_in_progress() {
        let mut g = Genesis::new(&vint_rom()).unwrap();
        let mut t = Trace::default();
        while g.cpu.waiting != Some(m68k::VPA) {
            g.tick(&mut t);
        }
        g.reset();
        // VINT is still pending: the next IACK waits its full count again
        let mut waits = 0;
        while g.cpu.waiting != Some(m68k::VPA) {
            g.tick(&mut t);
            assert!(g.cycle() < timing::CPU_PER_FRAME, "no IACK after the reset");
        }
        while g.cpu.waiting == Some(m68k::VPA) {
            waits += 1;
            g.tick(&mut t);
        }
        assert_eq!(waits, timing::IACK_VPA_WAIT);
        for _ in 0..200 {
            g.tick(&mut t);
        }
        assert_eq!(be16(&g.sys.ram, 0), 1, "the handler ran once");
    }

    #[test]
    fn a_double_bus_fault_halts_the_machine() {
        // vectors: SSP at an odd address, PC 200h; at 200h: move.w d0,-(sp): an address error,
        // whose frame then faults again
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x01, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x204].copy_from_slice(&[0x3F, 0x00, 0x60, 0xFE]);
        let mut g = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        let mut stop = None;
        for _ in 0..1000 {
            g.tick(&mut t);
            if let Some(s) = g.take_stop() {
                stop = Some(s);
                break;
            }
        }
        let Some(Stop::Error(why)) = stop else { panic!("no stop: {stop:?}") };
        assert!(why.contains("double bus fault"), "{why}");
        assert!(g.halted().is_some());
        let c = g.cycle();
        g.tick(&mut t);
        assert_eq!(g.cycle(), c, "a halted machine stays put");
    }

    /// Vectors SSP FFFE00h, PC 200h; at 200h: unlock TMSS, display on, H40, a VRAM write command,
    /// then write the data port forever.
    fn fifo_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        let code = [
            0x23, 0xFC, 0x53, 0x45, 0x47, 0x41, 0x00, 0xA1, 0x40, 0x00, // move.l #'SEGA',$A14000
            0x33, 0xFC, 0x81, 0x44, 0x00, 0xC0, 0x00, 0x04, // move.w #$8144,$C00004
            0x33, 0xFC, 0x8C, 0x81, 0x00, 0xC0, 0x00, 0x04, // move.w #$8C81,$C00004
            0x33, 0xFC, 0x8F, 0x02, 0x00, 0xC0, 0x00, 0x04, // move.w #$8F02,$C00004
            0x23, 0xFC, 0x40, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x04, // move.l #$40000000,$C00004
            0x41, 0xF9, 0x00, 0xC0, 0x00, 0x00, // lea $C00000,a0
            0x52, 0x40, // addq.w #1,d0
            0x30, 0x80, // move.w d0,(a0)
            0x60, 0xFA, // bra.s back to the addq
        ];
        rom[0x200..0x200 + code.len()].copy_from_slice(&code);
        rom
    }

    #[test]
    fn a_snapshot_while_the_68000_waits_on_the_vdp_fifo_continues_identically() {
        let rom = fifo_rom();
        let mut a = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        let mut waits = 0;
        while waits < 3 {
            a.tick(&mut t);
            assert!(a.cycle() < timing::CPU_PER_FRAME, "no FIFO wait");
            waits = if a.cpu.waiting == Some(m68k::VDP_FIFO_FULL) { waits + 1 } else { 0 };
        }
        assert!(a.sys.vdp.fifo.is_full());
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Genesis::new(&rom).unwrap();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        let (mut ta, mut tb) = (Trace::on(), Trace::on());
        for _ in 0..5_000 {
            a.tick(&mut ta);
            b.tick(&mut tb);
        }
        assert_eq!(a.state_hash(), b.state_hash());
        let log = |t: &Trace| -> Vec<(u64, u64, String)> {
            t.runs.iter().filter(|r| r.lane == Lane::Wait).map(|r| (r.from, r.to, r.text.clone())).collect()
        };
        assert!(log(&ta).iter().any(|(_, _, s)| s == "VDP FIFO full"), "{:?}", log(&ta));
        assert_eq!(log(&ta), log(&tb));
        assert_eq!(a.sys.vdp.vram.bytes()[..0x100], b.sys.vdp.vram.bytes()[..0x100]);
    }

    #[test]
    fn the_state_shows_a_write_waiting_on_a_full_fifo_and_the_fifos_entries() {
        let mut g = Genesis::new(&fifo_rom()).unwrap();
        let mut t = Trace::default();
        let mut waits = 0;
        while waits < 3 {
            g.tick(&mut t);
            assert!(g.cycle() < timing::CPU_PER_FRAME, "no FIFO wait");
            waits = if g.cpu.waiting == Some(m68k::VDP_FIFO_FULL) { waits + 1 } else { 0 };
        }
        let s = g.state_json(&|_| None);
        assert!(s.contains("\"wait\":\"VDP FIFO full\""), "{s}");
        // the write to the data port, held past its third clock
        assert!(s.contains("\"bus\":\"write.w C00000 (clock "), "{s}");
        assert!(s.contains(", waiting)\""), "{s}");
        // four entries, each a VRAM write (code 01h) with its address and value
        let fifo = &s[s.find("\"fifo\":[").expect("fifo")..];
        let fifo = &fifo[..fifo.find(']').unwrap()];
        assert_eq!(fifo.matches("{\"code\":\"01\",\"addr\":\"").count(), 4, "{fifo}");
        assert!(s.contains("\"dma\":null"), "{s}");
        assert!(s.contains("\"busowner\":\"68000\""), "{s}");
    }

    #[test]
    fn the_state_shows_a_dma_holding_the_68000s_bus() {
        let mut g = Genesis::new(&dma_rom()).unwrap();
        let mut t = Trace::default();
        while g.cpu.waiting != Some(m68k::BUS_GRANTED) {
            g.tick(&mut t);
            assert!(g.cycle() < timing::CPU_PER_FRAME, "no DMA");
        }
        let s = g.state_json(&|_| None);
        assert!(s.contains("\"wait\":\"bus granted to DMA\""), "{s}");
        assert!(s.contains("\"busowner\":\"VDP DMA\""), "{s}");
        let d = g.sys.vdp.dma.as_ref().expect("a DMA");
        let want =
            format!("\"dma\":{{\"kind\":\"{}\",\"source\":\"{:06X}\",\"left\":{}}}", d.kind_text(), d.source, d.left);
        assert!(s.contains(&want), "{want} in {s}");
        assert!(d.kind_text().contains("VRAM"), "{}", d.kind_text());
    }

    /// Vectors SSP FFFE00h, PC 200h; at 200h: unlock TMSS, display and DMA on, H40, then a DMA of
    /// 800h words from the ROM's start to VRAM 0000h, and a loop that counts in RAM.
    fn dma_rom() -> Vec<u8> {
        let mut rom: Vec<u8> = (0..0x2000u32).map(|k| (k * 7 + 3) as u8).collect();
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        // move.l #'SEGA',$A14000
        let mut code = vec![0x23, 0xFC, 0x53, 0x45, 0x47, 0x41, 0x00, 0xA1, 0x40, 0x00];
        // display on, DMA on; H40; auto-increment 2; length 0800h; source 000000h
        for reg in [0x8154u16, 0x8C81, 0x8F02, 0x9300, 0x9408, 0x9500, 0x9600, 0x9700] {
            let [h, l] = reg.to_be_bytes();
            code.extend([0x33, 0xFC, h, l, 0x00, 0xC0, 0x00, 0x04]); // move.w #reg,$C00004
        }
        code.extend([0x23, 0xFC, 0x40, 0x00, 0x00, 0x80, 0x00, 0xC0, 0x00, 0x04]); // move.l #$40000080,$C00004
        code.extend([0x52, 0x79, 0x00, 0xFF, 0x00, 0x00, 0x60, 0xF8]); // addq.w #1,$FF0000 ; bra.s back
        rom[0x200..0x200 + code.len()].copy_from_slice(&code);
        rom
    }

    #[test]
    fn a_dma_from_the_68000s_bus_holds_it_and_stops_at_the_dma_breakpoint() {
        let rom = dma_rom();
        let mut g = Genesis::new(&rom).unwrap();
        g.breakpoints.push(Breakpoint::Dma);
        let mut t = Trace::on();
        let stop = loop {
            g.tick(&mut t);
            if let Some(s) = g.take_stop() {
                break s;
            }
            assert!(g.cycle() < 1000, "no DMA");
        };
        assert_eq!(stop, Stop::Breakpoint("VDP DMA started".to_string()));
        assert!(g.sys.vdp.wants_bus());
        let counted = be16(&g.sys.ram, 0);
        while g.sys.vdp.dma.is_some() {
            g.tick(&mut t);
            assert!(g.take_stop().is_none());
            assert!(g.cycle() < 3 * timing::CPU_PER_FRAME, "the DMA never ended");
        }
        assert!(be16(&g.sys.ram, 0) <= counted + 1, "the 68000 did nothing while the bus was granted");
        assert_eq!(g.sys.vdp.vram.bytes()[..0x1000], rom[..0x1000]);
        assert!(t.runs.iter().any(|r| r.lane == Lane::Wait && r.text == "bus granted to DMA"));
        assert!(t.runs.iter().any(|r| r.lane == Lane::Bus && r.text == "VDP DMA read.w 000200 = 23FC"));
        let dma: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::VdpDma).map(|r| r.text.as_str()).collect();
        assert_eq!(dma, ["68000→VRAM 000000h→0000h, 2048 words"]);
        for _ in 0..1000 {
            g.tick(&mut t);
        }
        assert!(be16(&g.sys.ram, 0) > counted + 10, "the 68000 runs again");
    }

    #[test]
    fn a_division_runs_on_while_a_dma_has_the_68000s_bus() {
        // vectors SSP FFFE00h, PC 200h; at 200h: unlock TMSS, display off and DMA on, H40, a DMA
        // of 100h words from the ROM's start to VRAM; its second control word goes out from
        // `move.w d2,-(a1)`, which prefetches before it writes, so the DIVS after it is already
        // in IRD and starts with the DMA running
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        // move.l #'SEGA',$A14000
        let mut code = vec![0x23, 0xFC, 0x53, 0x45, 0x47, 0x41, 0x00, 0xA1, 0x40, 0x00];
        for reg in [0x8114u16, 0x8C81, 0x8F02, 0x9300, 0x9401, 0x9500, 0x9600, 0x9700, 0x4000] {
            let [h, l] = reg.to_be_bytes();
            code.extend([0x33, 0xFC, h, l, 0x00, 0xC0, 0x00, 0x04]); // move.w #reg,$C00004
        }
        code.extend([
            0x43, 0xF9, 0x00, 0xC0, 0x00, 0x06, // lea $C00006,a1
            0x34, 0x3C, 0x00, 0x80, // move.w #$0080,d2
            0x20, 0x3C, 0xEC, 0x55, 0x13, 0xDD, // move.l #$EC5513DD,d0
            0x32, 0x3C, 0x9B, 0xB9, // move.w #$9BB9,d1
            0x33, 0x02, // move.w d2,-(a1): the DMA starts
            0x81, 0xC1, // divs.w d1,d0
            0x60, 0xFE, // bra.s *
        ]);
        let divs = 0x200 + code.len() as u32 - 4;
        rom[0x200..0x200 + code.len()].copy_from_slice(&code);
        let mut g = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        let (mut clocks, mut waited, mut refreshed, mut words_meanwhile) = (0, 0, 0, 0);
        loop {
            let in_divs = g.cpu.opcode() == Some(0x81C1);
            let left = g.sys.vdp.dma.as_ref().map_or(0, |d| d.left);
            g.tick(&mut t);
            if in_divs {
                clocks += 1;
                if g.cpu.waiting == Some(m68k::BUS_GRANTED) {
                    waited += 1;
                } else if g.cpu.waiting == Some(m68k::REFRESH) {
                    refreshed += 1;
                } else if g.sys.vdp.dma.as_ref().map_or(0, |d| d.left) < left {
                    words_meanwhile += 1;
                }
            }
            if g.cpu.retired == Some(divs) {
                break;
            }
            assert!(g.cycle() < timing::CPU_PER_FRAME, "the DIVS never ended");
        }
        assert!(words_meanwhile > 20, "the DMA ran during the division: {words_meanwhile} words");
        assert!(waited > 0, "its closing prefetch waited for the DMA");
        assert_eq!(
            clocks - waited - refreshed,
            m68k::exec::muldiv::divs_clocks(0xEC55_13DD, 0x9BB9) as u64,
            "its own clocks"
        );
        assert_eq!(g.cpu.d[0] & 0xFFFF, (0xEC55_13DDu32 as i32 / 0x9BB9u16 as i16 as i32) as u32 & 0xFFFF);
    }

    #[test]
    fn a_snapshot_during_a_dma_from_the_68000s_bus_continues_identically() {
        let rom = dma_rom();
        let mut a = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        // well into the transfer, the bus granted for a while
        let mut granted = 0;
        while granted < 500 {
            a.tick(&mut t);
            assert!(a.cycle() < timing::CPU_PER_FRAME, "no DMA");
            granted = if a.cpu.waiting == Some(m68k::BUS_GRANTED) { granted + 1 } else { 0 };
        }
        assert!(a.sys.vdp.wants_bus() && !a.sys.vdp.fifo.is_empty());
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Genesis::new(&rom).unwrap();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        assert_eq!(a.sys.vdp.dma, b.sys.vdp.dma);
        let (mut ta, mut tb) = (Trace::on(), Trace::on());
        while a.sys.vdp.dma.is_some() {
            a.tick(&mut ta);
            b.tick(&mut tb);
        }
        for _ in 0..1000 {
            a.tick(&mut ta);
            b.tick(&mut tb);
        }
        assert!(b.sys.vdp.dma.is_none());
        assert_eq!(a.state_hash(), b.state_hash());
        let log = |t: &Trace| -> Vec<(u64, u64, String)> {
            t.runs.iter().filter(|r| r.lane == Lane::Bus).map(|r| (r.from, r.to, r.text.clone())).collect()
        };
        assert!(log(&ta).iter().any(|(_, _, s)| s.starts_with("VDP DMA read.w")));
        assert_eq!(log(&ta), log(&tb));
        assert_eq!(a.sys.vdp.vram.bytes()[..0x1000], rom[..0x1000]);
        assert_eq!(a.sys.vdp.vram.bytes(), b.sys.vdp.vram.bytes());
    }
}
