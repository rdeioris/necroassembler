//! The Sega Mega Drive (Genesis): a 68000 at 7.67 MHz, a Z80, the VDP and the YM2612 and PSG.
//! One timeline cycle is one 68000 clock.
//!
//! The machine owns the 68000 and the system (`bus.rs`: the ROM, work RAM, I/O, TMSS and the
//! chips still to come) and ticks them once a cycle: the VDP first (Task 18), then the 68000,
//! whose bus cycles reach the system through `CpuBus`. After the tick the breakpoints look at what
//! the cycle did. It starts at reset: the 68000 reads its SSP and PC from the cartridge's vectors.
//!
//! All the memories are bytes in address order, as the 68000 sees them; `PagedMem` is
//! little-endian, so 68000 words go through `be16` and `set_be16`.

pub mod breakpoint;
pub mod bus;
pub mod io;
pub mod lanes;
pub mod m68k;
pub mod sound;
pub mod timing;
pub mod z80;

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
        };
        g.cpu.reset();
        Ok(g)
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
        // the VDP ticks here (Task 18)
        self.sys.io.trace_pad(trace, self.cycle);
        self.cpu.tick(&mut self.sys, trace, self.cycle);
        self.cycle += 1;
        if let Some(why) = &self.cpu.halted {
            self.halted = Some(why.clone());
            self.stop = Some(Stop::Error(why.clone()));
            return;
        }
        if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
            self.stop = Some(Stop::Breakpoint(why));
        }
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
    }

    /// Work RAM and the Z80's RAM; VRAM, CRAM, VSRAM (Task 18) and the frame buffer (Task 21) are
    /// added after them, so earlier snapshots stay valid.
    fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.sys.ram, &self.sys.z80.ram]
    }

    /// Port 0 is the pad in port 1: its buttons, 1 = pressed, bit 0 Up, 1 Down, 2 Left, 3 Right,
    /// 4 B, 5 C, 6 A, 7 Start.
    fn input(&mut self, port: u32, value: u32) {
        if port == 0 {
            self.sys.io.pad = value as u8;
        }
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.sys.ram, &mut self.sys.z80.ram]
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
}
