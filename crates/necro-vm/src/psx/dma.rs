//! The 7 DMA channels: 0 MDEC in, 1 MDEC out, 2 GPU, 3 CD-ROM, 4 SPU, 5 PIO, 6 OTC (ordering
//! table clear). Each has MADR (address), BCR (size) and CHCR (control) at 1F801080h + 10h*n;
//! DPCR (1F8010F0h) enables channels and sets priorities, DICR (1F8010F4h) their interrupts.
//! CHCR: bit 0 from RAM, bit 1 step backwards, bits 9-10 sync mode (0 all at once, 1 blocks as
//! the device asks, 2 linked list), bit 24 busy, bit 28 start (mode 0). A linked list (GPU) is
//! nodes of a header (word count in bits 24-31, next node in 0-23, end when bit 23 is set) and
//! that many words. OTC writes, from MADR down, the address of the word below; the last is
//! FFFFFFh. While a channel runs it owns the bus: one word per cycle (ESTIMATE), and the CPU waits
//! for any bus access it needs. In request and linked-list modes a channel moves a word only while
//! its device asks for one (the GPU's GPUSTAT bit 25); the others' devices always ask. Block mode
//! doesn't wait: in block mode (0) to the GPU there is no back-pressure, so the words past a full
//! FIFO are lost (the `gpufull` breakpoint fires).

use super::cdrom::Cdrom;
use super::gpu::Gpu;
use super::irq::{Irq, DMA};
use super::mdec::Mdec;
use super::spu::Spu;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const NAMES: [&str; 7] = ["MDEC in", "MDEC out", "GPU", "CD-ROM", "SPU", "PIO", "OTC"];

#[derive(Default, Clone, Copy)]
pub struct Channel {
    pub madr: u32,
    pub bcr: u32,
    pub chcr: u32,
    started: bool,
    remaining: u32,
    blocks: u32,
    in_node: bool,
    node_addr: u32,
    next: u32,
}

/// What DMA moves words to and from.
pub struct Ports<'a> {
    pub ram: &'a mut PagedMem,
    pub gpu: &'a mut Gpu,
    pub spu: &'a mut Spu,
    pub mdec: &'a mut Mdec,
    pub cd: &'a mut Cdrom,
}

impl Ports<'_> {
    fn to_device(&mut self, n: usize, w: u32, c: u64, trace: &mut Trace) {
        match n {
            0 => self.mdec.dma_write(w, c, trace),
            2 => self.gpu.gp0(w, c, trace),
            4 => self.spu.dma_write(w),
            _ => {}
        }
    }
    fn from_device(&mut self, n: usize) -> u32 {
        match n {
            1 => self.mdec.dma_read(),
            2 => self.gpu.gpuread(),
            3 => self.cd.dma_read(),
            4 => self.spu.dma_read(),
            _ => 0,
        }
    }
}

pub struct Dma {
    pub ch: [Channel; 7],
    pub dpcr: u32,
    pub dicr: u32,
}

impl Default for Dma {
    fn default() -> Self {
        Dma { ch: Default::default(), dpcr: 0x0765_4321, dicr: 0 }
    }
}

impl Dma {
    pub fn read(&self, off: u32) -> u32 {
        match off {
            0x70 => self.dpcr,
            0x74 => self.dicr,
            o if o < 0x70 => {
                let ch = &self.ch[(o >> 4) as usize];
                match o & 0xF {
                    0 => ch.madr,
                    4 => ch.bcr,
                    8 => ch.chcr,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32, irq: &mut Irq, c: u64, trace: &mut Trace) {
        match off {
            0x70 => self.dpcr = v,
            0x74 => {
                let flags = self.dicr & 0x7F00_0000 & !(v & 0x7F00_0000);
                self.dicr = (v & 0x00FF_803F) | flags;
                self.update(irq, c, trace);
            }
            o if o < 0x70 => {
                let n = (o >> 4) as usize;
                let ch = &mut self.ch[n];
                match o & 0xF {
                    0 => ch.madr = v & 0xFF_FFFF,
                    4 => ch.bcr = v,
                    8 => ch.chcr = if n == 6 { (v & 0x5100_0000) | 2 } else { v },
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Whether channel `n` is enabled, started and busy, and whether its device asks for a word.
    fn wants(&self, n: usize, ready: u8) -> bool {
        let ch = &self.ch[n];
        let mode = (ch.chcr >> 9) & 3;
        let go = mode != 0 || ch.chcr & (1 << 28) != 0 || ch.started;
        let asked = mode == 0 || ready & (1 << n) != 0;
        self.dpcr & (8 << (n * 4)) != 0 && ch.chcr & (1 << 24) != 0 && go && asked
    }

    /// The channel that owns the bus this cycle, the highest priority one (lowest DPCR value; on
    /// a tie, the higher channel), and whether it starts now.
    /// Bit n of `ready` is set when channel n's device asks for a word.
    pub fn active(&mut self, ready: u8, c: u64, trace: &mut Trace) -> Option<(usize, bool)> {
        let mut best: Option<(u32, usize)> = None;
        for (n, name) in NAMES.iter().enumerate() {
            if !self.wants(n, ready) && self.wants(n, 0x7F) {
                trace.span(Lane::Dma(n as u8), c, "wait", 2, || format!("DMA{n} {name} waiting for the device"));
            }
            if self.wants(n, ready) {
                let p = (self.dpcr >> (n * 4)) & 7;
                if best.is_none_or(|(bp, _)| p <= bp) {
                    best = Some((p, n));
                }
            }
        }
        let (_, n) = best?;
        let new = !self.ch[n].started;
        if new {
            self.start(n, c, trace);
        }
        Some((n, new))
    }

    fn start(&mut self, n: usize, c: u64, trace: &mut Trace) {
        let ch = &mut self.ch[n];
        ch.started = true;
        ch.chcr &= !(1 << 28);
        let mode = (ch.chcr >> 9) & 3;
        let size = if ch.bcr & 0xFFFF == 0 { 0x1_0000 } else { ch.bcr & 0xFFFF };
        match mode {
            0 => {
                ch.remaining = size;
                ch.blocks = 1;
            }
            1 => {
                ch.remaining = ch.bcr & 0xFFFF;
                ch.blocks = ch.bcr >> 16;
            }
            _ => ch.in_node = false,
        }
        let (madr, bcr, dir) = (ch.madr, ch.bcr, if ch.chcr & 1 != 0 { "from RAM" } else { "to RAM" });
        trace.point(Lane::Dma(n as u8), c, "start", || match mode {
            0 => format!("DMA{n} {} start: {size} words {dir} at {madr:06X}", NAMES[n]),
            1 => format!("DMA{n} {} start: {} blocks of {} words {dir} at {madr:06X}", NAMES[n], bcr >> 16, bcr & 0xFFFF),
            _ => format!("DMA{n} {} start: linked list at {madr:06X}", NAMES[n]),
        });
    }

    /// Moves one word of channel `n` (or reads one linked-list header); true when it is done.
    pub fn step(&mut self, n: usize, p: &mut Ports, c: u64, trace: &mut Trace) -> bool {
        let ch = &mut self.ch[n];
        let from_ram = ch.chcr & 1 != 0;
        trace.span(Lane::Dma(n as u8), c, "transfer", 1, || {
            format!("DMA{n} {} {}", NAMES[n], if from_ram { "from RAM" } else { "to RAM" })
        });
        if (ch.chcr >> 9) & 3 == 2 {
            if !ch.in_node {
                let h = p.ram.read32((ch.madr & 0x1F_FFFC) as usize);
                ch.remaining = h >> 24;
                ch.next = h & 0xFF_FFFF;
                ch.node_addr = ch.madr.wrapping_add(4) & 0xFF_FFFF;
                ch.in_node = true;
                let (madr, words) = (ch.madr, ch.remaining);
                trace.point(Lane::Dma(n as u8), c, "node", || format!("DMA{n} linked list node {madr:06X}: {words} words"));
                if ch.remaining > 0 {
                    return false;
                }
            } else {
                let w = p.ram.read32((ch.node_addr & 0x1F_FFFC) as usize);
                ch.node_addr = ch.node_addr.wrapping_add(4) & 0xFF_FFFF;
                ch.remaining -= 1;
                let more = ch.remaining > 0;
                p.to_device(n, w, c, trace);
                if more {
                    return false;
                }
            }
            let ch = &mut self.ch[n];
            ch.in_node = false;
            ch.madr = ch.next;
            return ch.next & 0x80_0000 != 0;
        }
        if ch.remaining == 0 {
            return true;
        }
        let a = (ch.madr & 0x1F_FFFC) as usize;
        if from_ram {
            let w = p.ram.read32(a);
            p.to_device(n, w, c, trace);
        } else {
            let w = if n == 6 {
                if ch.remaining == 1 { 0xFF_FFFF } else { ch.madr.wrapping_sub(4) & 0x1F_FFFF }
            } else {
                p.from_device(n)
            };
            p.ram.write32(a, w);
        }
        let ch = &mut self.ch[n];
        ch.madr = if ch.chcr & 2 != 0 { ch.madr.wrapping_sub(4) } else { ch.madr.wrapping_add(4) } & 0xFF_FFFF;
        ch.remaining -= 1;
        if ch.remaining == 0 {
            ch.blocks = ch.blocks.saturating_sub(1);
            if (ch.chcr >> 9) & 3 == 1 {
                ch.bcr = (ch.bcr & 0xFFFF) | (ch.blocks << 16);
            }
            if ch.blocks == 0 {
                return true;
            }
            ch.remaining = ch.bcr & 0xFFFF;
        }
        false
    }

    pub fn finish(&mut self, n: usize, irq: &mut Irq, c: u64, trace: &mut Trace) {
        let ch = &mut self.ch[n];
        ch.chcr &= !(1 << 24);
        ch.started = false;
        trace.point(Lane::Dma(n as u8), c, "done", || format!("DMA{n} {} done", NAMES[n]));
        if self.dicr & (1 << (16 + n)) != 0 {
            self.dicr |= 1 << (24 + n);
        }
        self.update(irq, c, trace);
    }

    /// DICR bit 31: forced (bit 15), or enabled (bit 23) with a flagged channel whose interrupt is
    /// enabled. Raises IRQ 3 when it goes on.
    fn update(&mut self, irq: &mut Irq, c: u64, trace: &mut Trace) {
        let d = self.dicr;
        let on = d & (1 << 15) != 0 || (d & (1 << 23) != 0 && (d >> 16) & (d >> 24) & 0x7F != 0);
        let was = d & (1 << 31) != 0;
        if on {
            self.dicr |= 1 << 31;
        } else {
            self.dicr &= !(1 << 31);
        }
        if on && !was {
            irq.raise(DMA, c, trace);
        }
    }
}

impl Component for Dma {
    fn save(&self, w: &mut Writer) {
        for ch in &self.ch {
            for v in [ch.madr, ch.bcr, ch.chcr, ch.remaining, ch.blocks, ch.node_addr, ch.next] {
                w.u32(v);
            }
            w.bool(ch.started);
            w.bool(ch.in_node);
        }
        w.u32(self.dpcr);
        w.u32(self.dicr);
    }
    fn restore(&mut self, r: &mut Reader) {
        for ch in &mut self.ch {
            ch.madr = r.u32();
            ch.bcr = r.u32();
            ch.chcr = r.u32();
            ch.remaining = r.u32();
            ch.blocks = r.u32();
            ch.node_addr = r.u32();
            ch.next = r.u32();
            ch.started = r.bool();
            ch.in_node = r.bool();
        }
        self.dpcr = r.u32();
        self.dicr = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::irq::DMA as IRQ_DMA;

    struct Rig {
        dma: Dma,
        ram: PagedMem,
        gpu: Gpu,
        spu: Spu,
        mdec: Mdec,
        cd: Cdrom,
        irq: Irq,
        t: Trace,
        ready: u8,
    }

    impl Rig {
        fn new() -> Rig {
            Rig {
                dma: Dma::default(),
                ram: PagedMem::new(2 << 20),
                gpu: Gpu::new(),
                spu: Spu::new(),
                mdec: Mdec::default(),
                cd: Cdrom::default(),
                irq: Irq::default(),
                t: Trace::on(),
                ready: 0x7F,
            }
        }
        fn w(&mut self, off: u32, v: u32) {
            self.dma.write(off, v, &mut self.irq, 0, &mut self.t);
        }
        /// Runs until no channel wants the bus; returns the cycles used.
        fn run(&mut self) -> u64 {
            let mut c = 0;
            while let Some((n, _)) = self.dma.active(self.ready, c, &mut self.t) {
                let mut p = Ports { ram: &mut self.ram, gpu: &mut self.gpu, spu: &mut self.spu, mdec: &mut self.mdec, cd: &mut self.cd };
                if self.dma.step(n, &mut p, c, &mut self.t) {
                    self.dma.finish(n, &mut self.irq, c, &mut self.t);
                }
                c += 1;
                assert!(c < 100_000, "DMA never finished");
            }
            c
        }
    }

    #[test]
    fn otc_clears_an_ordering_table_backwards() {
        let mut r = Rig::new();
        r.w(0x70, 0x0765_4321 | (8 << 24));
        r.w(0x60, 0x100 + 7 * 4);
        r.w(0x64, 8);
        r.w(0x68, 0x1100_0000);
        assert_eq!(r.run(), 8);
        assert_eq!(r.ram.read32(0x100), 0x00FF_FFFF);
        assert_eq!(r.ram.read32(0x104), 0x100);
        assert_eq!(r.ram.read32(0x11C), 0x118);
        assert_eq!(r.dma.read(0x68) & (1 << 24), 0, "done");
        assert_eq!(r.dma.read(0x68) & 2, 2, "OTC always steps backwards");
    }

    #[test]
    fn a_gpu_linked_list_sends_its_nodes_words() {
        let mut r = Rig::new();
        r.ram.write32(0x1000, (1 << 24) | 0x2000);
        r.ram.write32(0x1004, 0xE300_0000);
        r.ram.write32(0x2000, 0x00FF_FFFF);
        r.w(0x70, 0x0765_4321 | (8 << 8));
        r.w(0x74, (1 << 23) | (1 << 18)); // DMA2 interrupt enabled, master enabled
        r.w(0x20, 0x1000);
        r.w(0x24, 0);
        r.w(0x28, 0x0100_0401);
        assert_eq!(r.run(), 3, "header, one word, last header");
        r.gpu.tick(10, &mut r.t); // the word waits in the GPU's FIFO until it starts the command
        assert!(r.t.points.iter().any(|p| p.text == "Drawing area top left (0,0)"));
        assert_ne!(r.dma.read(0x74) & (1 << 26), 0, "DMA2 flag");
        assert_ne!(r.dma.read(0x74) & (1 << 31), 0, "master flag");
        assert_eq!(r.irq.stat, 1 << IRQ_DMA);
        r.w(0x74, (1 << 23) | (1 << 18) | (1 << 26)); // writing 1 clears the flag
        assert_eq!(r.dma.read(0x74) & ((1 << 26) | (1 << 31)), 0);
    }

    #[test]
    fn request_mode_moves_blocks_and_counts_them_down() {
        let mut r = Rig::new();
        for k in 0..8 {
            r.ram.write32(0x3000 + 4 * k, 0x1111_1111 * k as u32);
        }
        r.w(0x70, 0x0765_4321 | (8 << 16)); // DMA4, SPU
        r.w(0x40, 0x3000);
        r.w(0x44, (2 << 16) | 4);
        r.w(0x48, 0x0100_0201);
        r.spu.write(0x1AA, 0x0020, 0, &mut r.t); // DMA write: the FIFO drains into sound RAM
        assert_eq!(r.run(), 8);
        assert_eq!(r.dma.read(0x44) >> 16, 0, "blocks counted down");
        for c in 0..16 * crate::psx::spu::transfer::FIFO_HALFWORD {
            r.spu.tick(c, &mut r.irq, &mut r.t);
        }
        assert_eq!(r.spu.ram.read32(4), 0x1111_1111);
    }

    #[test]
    fn the_higher_priority_channel_goes_first() {
        let mut r = Rig::new();
        r.w(0x70, (8 | 3) << 8 | (8 | 1) << 24); // DMA2 priority 3, DMA6 priority 1
        r.w(0x20, 0x100);
        r.w(0x24, 4);
        r.w(0x28, 0x1100_0001); // DMA2 manual, from RAM
        r.w(0x60, 0x200);
        r.w(0x64, 4);
        r.w(0x68, 0x1100_0000);
        assert_eq!(r.dma.active(r.ready, 0, &mut r.t), Some((6, true)));
    }

    #[test]
    fn a_request_mode_channel_waits_while_its_device_does_not_ask() {
        let mut r = Rig::new();
        r.ram.write32(0x1000, 0xE100_0000);
        r.w(0x70, 0x0765_4321 | (8 << 8));
        r.w(0x20, 0x1000);
        r.w(0x24, 0x0001_0001); // 1 block of 1 word
        r.w(0x28, 0x0100_0201); // request mode, from RAM
        assert_eq!(r.dma.active(0x7F & !4, 0, &mut r.t), None, "waits");
        assert!(r.dma.active(0x7F, 1, &mut r.t).is_some(), "goes on when asked");
    }

    #[test]
    fn block_mode_does_not_wait_for_the_device() {
        let mut r = Rig::new();
        r.w(0x70, 0x0765_4321 | (8 << 8));
        r.w(0x24, 1);
        r.w(0x28, 0x1100_0001); // manual mode, start
        assert!(r.dma.active(0, 0, &mut r.t).is_some());
    }
}
