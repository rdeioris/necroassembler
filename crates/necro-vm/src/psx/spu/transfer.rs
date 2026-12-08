//! Sound RAM transfers (psx-spx, "SPU Memory Access"): the transfer address (1A6h × 8) is
//! loaded into a current address that moves 2 bytes a halfword. Halfwords written to 1A8h wait
//! in a 32-halfword FIFO; SPUCNT's mode (bits 4-5: stop, manual write, DMA write, DMA read)
//! decides what the SPU does with it: in manual and DMA write mode it moves one halfword from
//! the FIFO to sound RAM every FIFO_HALFWORD cycles (SPUSTAT bit 10 busy meanwhile); in DMA read
//! mode it fills the FIFO from sound RAM at the same rate. The DMA request (SPUSTAT bits 7-9,
//! and DMA 4's request line) is a latch: DMA write asks until the FIFO is full and again once
//! it is empty; DMA read asks once it is full, until it is empty. So DMA 4 in mode 1 moves a
//! 16-word block at a time and lets the CPU run while the SPU drains it (ps1-tests'
//! memory-transfer timings). In DMA read mode the SPU keeps fetching ahead after the DMA stops;
//! that prefetch is dropped when the mode leaves DMA read or the transfer address is written in
//! it (psx-spx doesn't say what clears the FIFO; this is the least that keeps read data out of
//! later transfers).
//!
//! DMA write only asks for a word while two halfword slots are free, so DMA 4 in mode 1 never
//! overflows the FIFO. Known gap: DMA 4 in mode 0 (the whole transfer at once) ignores the
//! request line, pushes faster than the SPU drains and drops what doesn't fit; games use mode 1.

use crate::{PagedMem, Reader, Writer};
use std::collections::VecDeque;

/// Cycles per halfword between the FIFO and sound RAM. ESTIMATE: ps1-tests' memory-transfer
/// window (1024 bytes in more than 1 638 and less than 18 022 cycles) puts it between 2 and 34.
pub const FIFO_HALFWORD: u64 = 16;

/// The FIFO and the current address of the transfer in progress.
#[derive(Clone, Default, Debug)]
pub struct Transfer {
    /// The current sound RAM address (bytes).
    pub addr: u32,
    /// Halfwords waiting between the CPU or DMA and sound RAM.
    pub fifo: VecDeque<u16>,
    full: bool,
    next: u64,
}

impl Transfer {
    /// Queues a halfword; a full FIFO drops it.
    pub fn push(&mut self, v: u16) {
        if self.fifo.len() < 32 {
            self.fifo.push_back(v);
        }
        if self.fifo.len() == 32 {
            self.full = true;
        }
    }

    /// Takes the oldest halfword (0 if the FIFO is empty).
    pub fn pop(&mut self) -> u16 {
        let v = self.fifo.pop_front().unwrap_or(0);
        if self.fifo.is_empty() {
            self.full = false;
        }
        v
    }

    /// Empties the FIFO (the prefetch of a DMA read).
    pub fn flush(&mut self) {
        self.fifo.clear();
        self.full = false;
    }

    /// One cycle: moves a halfword between the FIFO and sound RAM if it is time, noting the
    /// address it touched in `touched`.
    pub fn tick(&mut self, mode: u16, c: u64, ram: &mut PagedMem, touched: &mut Vec<u32>) {
        if c < self.next {
            return;
        }
        match mode {
            1 | 2 if !self.fifo.is_empty() => {
                let v = self.pop();
                ram.write16((self.addr & 0x7_FFFE) as usize, v);
                touched.push(self.addr & 0x7_FFFE);
                self.addr = (self.addr + 2) & 0x7_FFFF;
                self.next = c + FIFO_HALFWORD;
            }
            3 if !self.full => {
                let v = ram.read16((self.addr & 0x7_FFFE) as usize);
                touched.push(self.addr & 0x7_FFFE);
                self.addr = (self.addr + 2) & 0x7_FFFF;
                self.push(v);
                self.next = c + FIFO_HALFWORD;
            }
            _ => {}
        }
    }

    /// Whether the SPU asks DMA 4 for data (write) or offers it (read). A write asks only while
    /// a whole word (two halfwords) still fits in the FIFO.
    pub fn dma_request(&self, mode: u16) -> bool {
        match mode {
            2 => !self.full && self.fifo.len() <= 30,
            3 => self.full,
            _ => false,
        }
    }

    /// SPUSTAT bit 10: the FIFO is still emptying into sound RAM.
    pub fn busy(&self, mode: u16) -> bool {
        matches!(mode, 1 | 2) && !self.fifo.is_empty()
    }

    /// Appends the transfer's state to a snapshot.
    pub fn save(&self, w: &mut Writer) {
        w.u32(self.addr);
        w.u8(self.fifo.len() as u8);
        self.fifo.iter().for_each(|&v| w.u16(v));
        w.bool(self.full);
        w.u64(self.next);
    }

    /// Reads back what `save` wrote.
    pub fn restore(&mut self, r: &mut Reader) {
        self.addr = r.u32();
        let n = r.u8();
        self.fifo = (0..n).map(|_| r.u16()).collect();
        self.full = r.bool();
        self.next = r.u64();
    }
}
