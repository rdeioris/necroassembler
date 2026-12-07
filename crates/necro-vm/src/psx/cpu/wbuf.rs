//! The 4-entry write buffer: stores go into it at once and it writes them out when the bus is
//! free (not owned by DMA), one at a time, each taking its access time. A store into a full
//! buffer waits; loads wait for it to empty (see cpu).

use crate::psx::bus::System;
use crate::{Component, Reader, Trace, Writer};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteEntry {
    pub addr: u32,
    pub size: u32,
    pub value: u32,
    /// The bytes written (SWL/SWR write part of a word).
    pub mask: u32,
}

#[derive(Default, Clone)]
pub struct WriteBuffer {
    q: VecDeque<WriteEntry>,
    busy: u32,
}

pub const SIZE: usize = 4;

impl WriteBuffer {
    pub fn full(&self) -> bool {
        self.q.len() >= SIZE
    }
    /// Nothing waiting and nothing being written.
    pub fn is_empty(&self) -> bool {
        self.q.is_empty() && self.busy == 0
    }
    pub fn push(&mut self, e: WriteEntry) {
        self.q.push_back(e);
    }
    pub fn entries(&self) -> impl Iterator<Item = &WriteEntry> {
        self.q.iter()
    }
    pub fn tick(&mut self, sys: &mut System, trace: &mut Trace) {
        if self.busy > 0 {
            self.busy -= 1;
            return;
        }
        if sys.dma_active() {
            return;
        }
        if let Some(e) = self.q.pop_front() {
            let cycles = sys.write(e.addr, e.size, e.value, e.mask, trace);
            sys.cpu_bus(trace, "write");
            self.busy = cycles.saturating_sub(1);
        }
    }
}

impl Component for WriteBuffer {
    fn save(&self, w: &mut Writer) {
        w.u32(self.busy);
        w.u32(self.q.len() as u32);
        for e in &self.q {
            for v in [e.addr, e.size, e.value, e.mask] {
                w.u32(v);
            }
        }
    }
    fn restore(&mut self, r: &mut Reader) {
        self.busy = r.u32();
        let n = r.u32();
        self.q = (0..n).map(|_| WriteEntry { addr: r.u32(), size: r.u32(), value: r.u32(), mask: r.u32() }).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(addr: u32, value: u32) -> WriteEntry {
        WriteEntry { addr, size: 4, value, mask: 0xFFFF_FFFF }
    }

    #[test]
    fn holds_four_and_drains_one_at_a_time() {
        let mut sys = System::new(vec![]);
        let mut t = Trace::default();
        let mut b = WriteBuffer::default();
        for k in 0..4 {
            b.push(entry(0x8000_0100 + 4 * k, k + 1));
        }
        assert!(b.full());
        b.tick(&mut sys, &mut t);
        assert!(!b.full());
        assert_eq!(sys.ram.read32(0x100), 1);
        assert_eq!(sys.ram.read32(0x104), 0, "one per drain");
        for _ in 0..3 {
            b.tick(&mut sys, &mut t);
        }
        assert!(b.is_empty());
        assert_eq!(sys.ram.read32(0x10C), 4);
    }

    #[test]
    fn a_slow_write_keeps_the_buffer_busy() {
        let mut sys = System::new(vec![]);
        let mut t = Trace::default();
        let mut b = WriteBuffer::default();
        b.push(entry(0x1F80_1074, 1)); // I_MASK: an I/O access, 2 cycles
        b.tick(&mut sys, &mut t);
        assert!(!b.is_empty(), "still writing");
        b.tick(&mut sys, &mut t);
        assert!(b.is_empty());
    }

    #[test]
    fn dma_holds_the_drain() {
        let mut sys = System::new(vec![]);
        let mut t = Trace::default();
        let mut b = WriteBuffer::default();
        b.push(entry(0x8000_0100, 7));
        sys.owner = crate::psx::bus::Owner::Dma(2);
        b.tick(&mut sys, &mut t);
        assert_eq!(sys.ram.read32(0x100), 0);
    }
}
