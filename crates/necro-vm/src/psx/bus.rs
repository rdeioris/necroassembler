//! Everything outside the CPU, and the bus between them. Addresses are physical after masking
//! the segment (KUSEG, KSEG0 and KSEG1 all see the same 512 MB; KSEG2 only has the cache
//! control register at FFFE0130h). The map:
//!
//! - 00000000h main RAM, 2 MB, mirrored up to 8 MB
//! - 1F000000h expansion 1 (8 MB): nothing there, reads FFh
//! - 1F801000h I/O: memory control, pad (SIO0), interrupts, DMA, timers, CD-ROM, GPU, MDEC, SPU
//! - 1F802000h expansion 2: nothing, except the POST display at 1F802041h
//! - 1FC00000h BIOS ROM, 512 KB
//!
//! The scratchpad (1F800000h, 1 KB) is inside the CPU (see cpu). Unmapped reads give the last
//! value on the bus (open bus); unmapped writes are flagged (a breakpoint can stop on them).
//! Every cycle, `tick` runs the devices (video, timers, CD-ROM, pad) and DMA, which owns the bus
//! while it moves words; the CPU then ticks; `end_tick` gathers what happened for breakpoints.

use super::cdrom::Cdrom;
use super::dma::{Dma, Ports, NAMES as DMA_NAMES};
use super::gpu::Gpu;
use super::irq::{self, Irq};
use super::mdec::Mdec;
use super::memctrl::{self, MemCtrl};
use super::pad::Pad;
use super::spu::Spu;
use super::timers::Timers;
use super::timing;
use super::video::Video;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub fn physical(addr: u32) -> u32 {
    if addr >= 0xC000_0000 { addr } else { addr & 0x1FFF_FFFF }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Idle,
    Cpu,
    Dma(u8),
}

/// What happened this cycle, for breakpoints.
#[derive(Clone, Default, Debug)]
pub struct Happened {
    pub irq_raised: u16,
    pub dma_started: u8,
    pub gp0: Option<u8>,
    pub gp1: Option<u8>,
    /// A GP0 write was lost: the GPU's FIFO was full.
    pub gpufull: bool,
    pub unmapped: Option<u32>,
    pub sideload: bool,
}

pub struct System {
    pub cycle: u64,
    pub ram: PagedMem,
    pub bios: Vec<u8>,
    pub memctrl: MemCtrl,
    pub irq: Irq,
    pub timers: Timers,
    pub video: Video,
    pub dma: Dma,
    pub gpu: Gpu,
    pub spu: Spu,
    pub mdec: Mdec,
    pub cd: Cdrom,
    pub pad: Pad,
    pub cache_ctrl: u32,
    pub open_bus: u32,
    pub owner: Owner,
    pub happened: Happened,
    dma_wait: u32,
}

enum Region {
    Ram(usize),
    Exp1,
    Io(u32),
    Exp2(u32),
    Exp3,
    Bios(usize),
    CacheCtrl,
    Unmapped,
}

fn region(p: u32) -> Region {
    match p {
        0x0000_0000..=0x007F_FFFF => Region::Ram((p & 0x1F_FFFF) as usize),
        0x1F00_0000..=0x1F7F_FFFF => Region::Exp1,
        0x1F80_1000..=0x1F80_1FFF => Region::Io(p - 0x1F80_1000),
        0x1F80_2000..=0x1F80_3FFF => Region::Exp2(p - 0x1F80_2000),
        0x1FA0_0000..=0x1FBF_FFFF => Region::Exp3,
        0x1FC0_0000..=0x1FC7_FFFF => Region::Bios((p & 0x7_FFFF) as usize),
        0xFFFE_0130 => Region::CacheCtrl,
        _ => Region::Unmapped,
    }
}

fn ones(size: u32) -> u32 {
    if size >= 4 { 0xFFFF_FFFF } else { (1 << (8 * size)) - 1 }
}

impl System {
    pub fn new(bios: Vec<u8>) -> System {
        System {
            cycle: 0,
            ram: PagedMem::new(2 << 20),
            bios,
            memctrl: MemCtrl::default(),
            irq: Irq::default(),
            timers: Timers::default(),
            video: Video::default(),
            dma: Dma::default(),
            gpu: Gpu::new(),
            spu: Spu::new(),
            mdec: Mdec::default(),
            cd: Cdrom::default(),
            pad: Pad::default(),
            cache_ctrl: 0,
            open_bus: 0,
            owner: Owner::Idle,
            happened: Happened::default(),
            dma_wait: 0,
        }
    }

    /// Reads `size` bytes (1, 2 or 4, aligned) at a CPU address: the value and the cycles taken.
    pub fn read(&mut self, addr: u32, size: u32, trace: &mut Trace) -> (u32, u32) {
        let (v, cycles) = match region(physical(addr)) {
            Region::Ram(a) => {
                let v = match size {
                    1 => self.ram.read8(a) as u32,
                    2 => self.ram.read16(a) as u32,
                    _ => self.ram.read32(a),
                };
                (v, timing::RAM_READ)
            }
            Region::Bios(a) => {
                let mut v = 0;
                for k in 0..size as usize {
                    v |= (self.bios.get(a + k).copied().unwrap_or(0) as u32) << (8 * k);
                }
                (v, self.device_read(memctrl::BIOS, size, false))
            }
            Region::Exp1 => (ones(size), self.device_read(memctrl::EXP1, size, false)),
            Region::Exp2(_) => (ones(size), self.device_read(memctrl::EXP2, size, false)),
            Region::Exp3 => (ones(size), self.device_read(memctrl::EXP3, size, false)),
            Region::Io(off) => self.io_read(off, size, trace),
            Region::CacheCtrl => (self.cache_ctrl, 1),
            Region::Unmapped => {
                self.flag_unmapped(addr, false, trace);
                (self.open_bus & ones(size), 1)
            }
        };
        self.open_bus = v;
        (v, cycles)
    }

    /// Writes `size` bytes (1, 2 or 4) at a CPU address; for RAM only the bytes in `mask` change
    /// (SWL/SWR). Returns the cycles taken.
    pub fn write(&mut self, addr: u32, size: u32, value: u32, mask: u32, trace: &mut Trace) -> u32 {
        self.open_bus = value;
        match region(physical(addr)) {
            Region::Ram(a) => {
                match size {
                    1 => self.ram.write8(a, value as u8),
                    2 => self.ram.write16(a, value as u16),
                    _ if mask == 0xFFFF_FFFF => self.ram.write32(a, value),
                    _ => {
                        for k in 0..4 {
                            if mask & (0xFF << (8 * k)) != 0 {
                                self.ram.write8(a + k, (value >> (8 * k)) as u8);
                            }
                        }
                    }
                }
                timing::RAM_WRITE
            }
            Region::Bios(_) => timing::device_write(self.memctrl.delay(memctrl::BIOS), size),
            Region::Exp1 => timing::device_write(self.memctrl.delay(memctrl::EXP1), size),
            Region::Exp3 => timing::device_write(self.memctrl.delay(memctrl::EXP3), size),
            Region::Exp2(off) => {
                if off == 0x41 {
                    let c = self.cycle;
                    trace.point(Lane::Bios, c, "post", || format!("POST display {:X}h", value & 0xF));
                }
                timing::device_write(self.memctrl.delay(memctrl::EXP2), size)
            }
            Region::Io(off) => self.io_write(off, size, value, trace),
            Region::CacheCtrl => {
                self.cache_ctrl = value;
                1
            }
            Region::Unmapped => {
                self.flag_unmapped(addr, true, trace);
                1
            }
        }
    }

    fn flag_unmapped(&mut self, addr: u32, write: bool, trace: &mut Trace) {
        self.happened.unmapped = Some(addr);
        let c = self.cycle;
        trace.point(Lane::Bus, c, "unmapped", || {
            format!("{} unmapped address {addr:08X}", if write { "write to" } else { "read from" })
        });
    }

    /// A load from the device whose memory-control delay register is `i`.
    fn device_read(&self, i: usize, size: u32, io: bool) -> u32 {
        timing::device_read(self.memctrl.delay(i), self.memctrl.delay(memctrl::COM), size, io)
    }

    fn io_read(&mut self, off: u32, size: u32, trace: &mut Trace) -> (u32, u32) {
        let shift = (off & 3) * 8;
        let reg = off & !3;
        let io = timing::IO_READ;
        match off {
            0x000..=0x023 | 0x060..=0x063 => (self.memctrl.read(reg) >> shift, io),
            0x040..=0x05F => (self.pad.read(off - 0x40), io),
            0x070..=0x077 => (self.irq.read(reg - 0x70) >> shift, io),
            0x080..=0x0FF => (self.dma.read(reg - 0x80) >> shift, io),
            0x100..=0x12F => (self.timers.read(reg - 0x100) >> shift, io),
            0x800..=0x803 => (self.cd.read(off - 0x800) as u32, self.device_read(memctrl::CDROM, size, true)),
            0x810..=0x817 => (self.gpu.read(reg - 0x810, &self.video) >> shift, io),
            0x820..=0x827 => (self.mdec.read(reg - 0x820) >> shift, io),
            0xC00..=0xFFF => {
                let o = off - 0xC00;
                let v = self.spu.read(o) as u32 | if size == 4 { (self.spu.read(o + 2) as u32) << 16 } else { 0 };
                (v, self.device_read(memctrl::SPU, size, true))
            }
            _ => {
                self.flag_unmapped(0x1F80_1000 + off, false, trace);
                (self.open_bus, io)
            }
        }
    }

    fn io_write(&mut self, off: u32, size: u32, value: u32, trace: &mut Trace) -> u32 {
        let c = self.cycle;
        let v = value << ((off & 3) * 8);
        let reg = off & !3;
        let io = timing::IO_WRITE;
        match off {
            0x000..=0x023 | 0x060..=0x063 => self.memctrl.write(reg, v),
            0x040..=0x05F => self.pad.write(off - 0x40, value, c, trace),
            0x070..=0x077 => self.irq.write(reg - 0x70, v),
            0x080..=0x0FF => self.dma.write(reg - 0x80, v, &mut self.irq, c, trace),
            0x100..=0x12F => self.timers.write(reg - 0x100, v),
            0x800..=0x803 => {
                self.cd.write(off - 0x800, value as u8, c, trace);
                return timing::device_write(self.memctrl.delay(memctrl::CDROM), size);
            }
            0x810..=0x817 => self.gpu.write(reg - 0x810, v, c, trace),
            0x820..=0x827 => self.mdec.write(reg - 0x820, v, c, trace),
            0xC00..=0xFFF => {
                let o = off - 0xC00;
                self.spu.write(o, value as u16, c, trace);
                if size == 4 {
                    self.spu.write(o + 2, (value >> 16) as u16, c, trace);
                }
                return timing::device_write(self.memctrl.delay(memctrl::SPU), size);
            }
            _ => self.flag_unmapped(0x1F80_1000 + off, true, trace),
        }
        io
    }

    /// True when DMA owns the bus this cycle.
    pub fn dma_active(&self) -> bool {
        matches!(self.owner, Owner::Dma(_))
    }

    /// The CPU used the bus this cycle.
    pub fn cpu_bus(&mut self, trace: &mut Trace, what: &'static str) {
        self.owner = Owner::Cpu;
        let c = self.cycle;
        trace.span(Lane::Bus, c, "cpu", 0, || format!("CPU {what}"));
    }

    /// The devices' part of the cycle, before the CPU's.
    pub fn tick(&mut self, trace: &mut Trace) {
        let c = self.cycle;
        self.happened = Happened::default();
        self.video.tick(self.gpu.dot_divider(), self.gpu.vrange(), c, trace);
        self.gpu.tick(c, trace);
        if self.video.vblank_start {
            self.irq.raise(irq::VBLANK, c, trace);
        }
        self.timers.tick(&self.video, &mut self.irq, c, trace);
        self.cd.tick(&mut self.irq, c, trace);
        self.pad.tick(&mut self.irq, c, trace);
        self.owner = Owner::Idle;
        let ready = 0x7F & !(((!self.gpu.dma_request()) as u8) << 2) & !(((!self.spu.dma_request()) as u8) << 4);
        if self.dma_wait > 0 {
            self.dma_wait -= 1;
            if let Some((n, _)) = self.dma.active(ready, c, trace) {
                self.owner = Owner::Dma(n as u8);
            }
        } else if let Some((n, started)) = self.dma.active(ready, c, trace) {
            if started {
                self.happened.dma_started |= 1 << n;
            }
            self.owner = Owner::Dma(n as u8);
            let mut ports = Ports { ram: &mut self.ram, gpu: &mut self.gpu, spu: &mut self.spu, mdec: &mut self.mdec, cd: &mut self.cd };
            if self.dma.step(n, &mut ports, c, trace) {
                self.dma.finish(n, &mut self.irq, c, trace);
            }
            self.dma_wait = timing::DMA_WORD - 1;
        }
        if let Owner::Dma(n) = self.owner {
            trace.span(Lane::Bus, c, "dma", n as u64 + 1, || format!("DMA{n} ({})", DMA_NAMES[n as usize]));
        }
    }

    /// After the CPU's part: what happened this cycle, for breakpoints.
    pub fn end_tick(&mut self, trace: &mut Trace) {
        let c = self.cycle;
        if self.gpu.take_irq() {
            self.irq.raise(irq::GPU, c, trace);
        }
        self.happened.gp0 = self.gpu.started0.take();
        self.happened.gp1 = self.gpu.started1.take();
        self.happened.gpufull = std::mem::take(&mut self.gpu.lost);
        self.happened.irq_raised = self.irq.take_raised();
    }
}

impl Component for System {
    fn save(&self, w: &mut Writer) {
        w.u64(self.cycle);
        self.memctrl.save(w);
        self.irq.save(w);
        self.timers.save(w);
        self.video.save(w);
        self.dma.save(w);
        self.gpu.save(w);
        self.spu.save(w);
        self.mdec.save(w);
        self.cd.save(w);
        self.pad.save(w);
        w.u32(self.cache_ctrl);
        w.u32(self.open_bus);
        w.u8(match self.owner {
            Owner::Idle => 0,
            Owner::Cpu => 1,
            Owner::Dma(n) => 2 + n,
        });
        w.u32(self.dma_wait);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.cycle = r.u64();
        self.memctrl.restore(r);
        self.irq.restore(r);
        self.timers.restore(r);
        self.video.restore(r);
        self.dma.restore(r);
        self.gpu.restore(r);
        self.spu.restore(r);
        self.mdec.restore(r);
        self.cd.restore(r);
        self.pad.restore(r);
        self.cache_ctrl = r.u32();
        self.open_bus = r.u32();
        self.owner = match r.u8() {
            0 => Owner::Idle,
            1 => Owner::Cpu,
            n => Owner::Dma(n - 2),
        };
        self.dma_wait = r.u32();
        self.happened = Happened::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys() -> System {
        System::new(vec![])
    }

    #[test]
    fn ram_is_mirrored_in_every_segment() {
        let mut s = sys();
        let mut t = Trace::default();
        s.write(0x8000_0010, 4, 0xCAFE_F00D, 0xFFFF_FFFF, &mut t);
        assert_eq!(s.read(0xA000_0010, 4, &mut t).0, 0xCAFE_F00D);
        assert_eq!(s.read(0x0020_0010, 4, &mut t).0, 0xCAFE_F00D, "2 MB mirrors up to 8 MB");
        assert_eq!(s.read(0x8000_0011, 1, &mut t).0, 0xF0);
        assert_eq!(s.read(0x8000_0010, 4, &mut t).1, timing::RAM_READ);
    }

    #[test]
    fn masked_writes_change_only_their_bytes() {
        let mut s = sys();
        let mut t = Trace::default();
        s.write(0x100, 4, 0x1122_3344, 0xFFFF_FFFF, &mut t);
        s.write(0x100, 4, 0xAABB_0000, 0xFFFF_0000, &mut t);
        assert_eq!(s.read(0x100, 4, &mut t).0, 0xAABB_3344);
    }

    #[test]
    fn bios_and_expansion() {
        let mut s = System::new(vec![0x78, 0x56, 0x34, 0x12]);
        let mut t = Trace::default();
        assert_eq!(s.read(0xBFC0_0000, 4, &mut t).0, 0x1234_5678);
        assert_eq!(s.read(0x1F00_0084, 1, &mut t).0, 0xFF, "no expansion ROM");
        s.write(0xBFC0_0000, 4, 0, 0xFFFF_FFFF, &mut t); // ROM: ignored
        assert_eq!(s.read(0xBFC0_0000, 4, &mut t).0, 0x1234_5678);
    }

    #[test]
    fn unmapped_accesses_are_flagged_and_read_the_open_bus() {
        let mut s = sys();
        let mut t = Trace::on();
        s.write(0x8000_0000, 4, 0x5A5A_5A5A, 0xFFFF_FFFF, &mut t);
        s.read(0x8000_0000, 4, &mut t);
        assert_eq!(s.read(0x1F90_0000, 4, &mut t).0, 0x5A5A_5A5A);
        s.write(0x1F90_0004, 4, 1, 0xFFFF_FFFF, &mut t);
        assert_eq!(s.happened.unmapped, Some(0x1F90_0004));
        assert_eq!(t.points.last().unwrap().text, "write to unmapped address 1F900004");
    }

    #[test]
    fn io_registers_reach_their_devices() {
        let mut s = sys();
        let mut t = Trace::default();
        s.write(0x1F80_1074, 4, 0x7FF, 0xFFFF_FFFF, &mut t);
        assert_eq!(s.read(0x1F80_1074, 4, &mut t).0, 0x7FF);
        assert_ne!(s.read(0x1F80_1814, 4, &mut t).0 & (1 << 26), 0, "GPUSTAT");
        s.write(0x1F80_1C00 + 0x1AA, 2, 0x20, 0xFFFF, &mut t);
        assert_eq!(s.read(0x1F80_1C00 + 0x1AE, 2, &mut t).0 & 0x3F, 0x20, "SPUSTAT");
        s.write(0x1F80_1110, 2, 0x1234, 0xFFFF, &mut t); // T1_COUNT
        assert_eq!(s.read(0x1F80_1110, 4, &mut t).0, 0x1234);
        assert_eq!(s.read(0x1F80_1060, 4, &mut t).0, 0xB88, "RAM_SIZE");
    }

    #[test]
    fn dma_owns_the_bus_while_it_runs() {
        let mut s = sys();
        let mut t = Trace::on();
        s.write(0x1F80_10F0, 4, 0x0765_4321 | (8 << 24), 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10E0, 4, 0x100 + 3 * 4, 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10E4, 4, 4, 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10E8, 4, 0x1100_0000, 0xFFFF_FFFF, &mut t);
        s.tick(&mut t);
        assert_eq!(s.owner, Owner::Dma(6));
        assert_eq!(s.happened.dma_started, 1 << 6);
        assert!(s.dma_active());
        for _ in 0..3 {
            s.end_tick(&mut t);
            s.cycle += 1;
            s.tick(&mut t);
        }
        s.end_tick(&mut t);
        s.cycle += 1;
        s.tick(&mut t);
        assert_eq!(s.owner, Owner::Idle);
        assert_eq!(s.ram.read32(0x100), 0xFF_FFFF);
    }

    #[test]
    fn vblank_raises_its_interrupt() {
        let mut s = sys();
        let mut t = Trace::default();
        let mut raised = false;
        for _ in 0..571_213 {
            s.tick(&mut t);
            s.end_tick(&mut t);
            raised |= s.happened.irq_raised & 1 != 0;
            s.cycle += 1;
        }
        assert!(raised);
    }

    #[test]
    fn a_linked_list_longer_than_the_fifo_waits_for_the_gpu() {
        let mut s = sys();
        let mut t = Trace::on();
        s.ram.write32(0x1000, (39 << 24) | 0xFF_FFFF);
        for k in 0..13u32 {
            let a = 0x1004 + 12 * k as usize;
            s.ram.write32(a, 0x0200_00FF); // fill, red
            s.ram.write32(a + 4, k * 16); // at (16k, 0)
            s.ram.write32(a + 8, 0x0010_0010); // 16x16
        }
        s.write(0x1F80_1814, 4, 0x0400_0002, 0xFFFF_FFFF, &mut t); // GP1(04h): DMA CPU to GPU
        s.write(0x1F80_10F0, 4, 0x0765_4B21, 0xFFFF_FFFF, &mut t); // DPCR: channel 2 on
        s.write(0x1F80_10A0, 4, 0x1000, 0xFFFF_FFFF, &mut t);
        s.write(0x1F80_10A8, 4, 0x0100_0401, 0xFFFF_FFFF, &mut t); // linked list, from RAM
        for _ in 0..20_000 {
            s.tick(&mut t);
            s.end_tick(&mut t);
            s.cycle += 1;
        }
        assert_eq!(s.read(0x1F80_10A8, 4, &mut t).0 & (1 << 24), 0, "done");
        assert!(t.runs.iter().any(|r| r.lane == Lane::Dma(2) && r.kind == "wait"), "it waited");
        assert!(!t.points.iter().any(|p| p.kind == "lost"), "no word lost");
        assert_eq!(s.gpu.vram.read16(12 * 16 * 2), 0x1F, "the last fill was drawn");
    }
}
