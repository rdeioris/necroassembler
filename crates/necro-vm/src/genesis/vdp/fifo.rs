//! The VDP's write FIFO: 4 entries between the data port and the VDP's memories.
//!
//! A word written to the data port goes into the FIFO with the access code and the address it was
//! written at (the address then moves on by the auto-increment at once). The FIFO is drained
//! only in external access slots (`slots.rs`), oldest entry first: a VRAM entry takes two of them,
//! a byte each, a CRAM or VSRAM entry one (Sega's manual, genvdp). While all 4 entries are taken
//! a fifth write can't be taken: the bus holds the 68000's write cycle (`Reply::Wait`) until a
//! slot frees one. The status register's bits 9 (empty) and 8 (full) follow it.
//!
//! VRAM is written a byte at a time: the word's high byte at the address, its low byte at the
//! address with A0 flipped, which puts a word written at an odd address on its even word with its
//! bytes swapped (genvdp). An entry written with a code that writes nothing (a read code) takes
//! one slot and is dropped. UNVERIFIED: what the hardware does with it.

use super::{CRAM_SIZE, VSRAM_SIZE};
use crate::genesis::set_be16;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

/// Entries the FIFO holds.
pub const FIFO_ENTRIES: usize = 4;

/// The VDP's memories a drain writes.
pub struct Mems<'a> {
    pub vram: &'a mut PagedMem,
    pub cram: &'a mut PagedMem,
    pub vsram: &'a mut PagedMem,
}

impl Mems<'_> {
    /// A CRAM or VSRAM word (access code 3 or 5) written at `addr`: CRAM wraps at 128 bytes and
    /// keeps 9 bits of colour, VSRAM keeps 10 bits and has nothing past its 40 words. Returns the
    /// byte address and the value written, or None when nothing was (past VSRAM's 40 words, or
    /// another code).
    pub fn write_word(&mut self, code: u8, addr: u16, v: u16) -> Option<(usize, u16)> {
        match code & 0xF {
            3 => {
                let (a, v) = (addr as usize & (CRAM_SIZE - 2), v & 0x0EEE);
                set_be16(self.cram, a, v);
                Some((a, v))
            }
            5 if (addr as usize & 0x7E) < VSRAM_SIZE => {
                let (a, v) = (addr as usize & 0x7E, v & 0x03FF);
                set_be16(self.vsram, a, v);
                Some((a, v))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Entry {
    code: u8,
    addr: u16,
    value: u16,
}

/// The 4-entry write FIFO: data port writes waiting for an external slot, oldest first.
#[derive(Default)]
pub struct Fifo {
    /// The entries, oldest first; `len` of them are taken.
    entries: [Entry; FIFO_ENTRIES],
    len: u8,
    /// The oldest entry is a VRAM word whose high byte is already written.
    second_byte: bool,
}

impl Fifo {
    /// Takes a data port write; false when the FIFO is full (the write is not taken).
    pub fn push(&mut self, code: u8, addr: u16, value: u16) -> bool {
        if self.is_full() {
            return false;
        }
        self.entries[self.len as usize] = Entry { code, addr, value };
        self.len += 1;
        true
    }

    /// All 4 entries are taken: a data port write waits.
    pub fn is_full(&self) -> bool {
        self.len as usize == FIFO_ENTRIES
    }

    /// Nothing waits to be written: status bit 9, and a data port read may go ahead.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn pop(&mut self) {
        self.entries.copy_within(1.., 0);
        self.len -= 1;
        self.entries[self.len as usize] = Entry::default();
        self.second_byte = false;
    }

    /// One external slot: writes a VRAM byte, or a CRAM or VSRAM word, of the oldest entry.
    pub fn drain(&mut self, vdp_mem: &mut Mems, trace: &mut Trace, cycle: u64) {
        if self.is_empty() {
            return;
        }
        let Entry { code, addr, value } = self.entries[0];
        match code & 0xF {
            1 => {
                // the high byte at the address, then the low byte beside it
                let (a, b) = if self.second_byte { (addr ^ 1, value as u8) } else { (addr, (value >> 8) as u8) };
                vdp_mem.vram.write8(a as usize, b);
                trace.point(Lane::Fifo, cycle, "drain", || format!("VRAM {a:04X}h = {b:02X}h"));
                if self.second_byte {
                    self.pop();
                } else {
                    self.second_byte = true;
                }
                return;
            }
            3 | 5 => {
                let name = if code & 0xF == 3 { "CRAM" } else { "VSRAM" };
                match vdp_mem.write_word(code, addr, value) {
                    Some((a, v)) => trace.point(Lane::Fifo, cycle, "drain", || format!("{name} {a:02X}h = {v:04X}h")),
                    // past VSRAM's 40 words: nothing there
                    None => trace.point(Lane::Fifo, cycle, "drain", || {
                        format!("{name} {:02X}h: past its 40 words (dropped)", addr & 0x7E)
                    }),
                }
            }
            _ => trace.point(Lane::Fifo, cycle, "drain", || format!("{value:04X}h with code {code:X}h (dropped)")),
        }
        self.pop();
    }

    /// The entries, oldest first: (access code, address, value).
    pub fn entries(&self) -> Vec<(u8, u16, u16)> {
        self.entries[..self.len as usize].iter().map(|e| (e.code, e.addr, e.value)).collect()
    }
}

impl Component for Fifo {
    fn save(&self, w: &mut Writer) {
        w.u8(self.len);
        w.bool(self.second_byte);
        for e in &self.entries {
            w.u8(e.code);
            w.u16(e.addr);
            w.u16(e.value);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        self.len = r.u8();
        self.second_byte = r.bool();
        for e in &mut self.entries {
            *e = Entry { code: r.u8(), addr: r.u16(), value: r.u16() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Vdp;
    use super::*;
    use crate::genesis::timing::MCLK_PER_LINE;

    #[test]
    fn a_full_fifo_makes_the_68000_wait_until_a_slot_drains_it() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.regs[1] = 0x44;
        v.regs[12] = 0x81;
        v.regs[15] = 2;
        // display on, H40; the beam in the active area: run to line 10
        for _ in 0..10 * MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
        }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0000, &mut t, 0);
        for k in 0..4 {
            assert!(v.data_port_ready(), "entry {k}");
            v.write_data(k, &mut t, 0);
        }
        assert!(!v.data_port_ready(), "the fifth write must wait");
        let mut waited = 0;
        while !v.data_port_ready() {
            v.tick(7, &mut t, 0);
            waited += 1;
        }
        assert!(waited > 0 && waited < 500, "an external slot comes within a line: {waited}");
    }

    fn mems_of(v: &mut Vdp) -> Mems<'_> {
        Mems { vram: &mut v.vram, cram: &mut v.cram, vsram: &mut v.vsram }
    }

    #[test]
    fn a_vram_word_takes_two_slots_and_cram_and_vsram_one() {
        let mut v = Vdp::new();
        let mut f = Fifo::default();
        let mut t = Trace::on();
        assert!(f.push(1, 0x0010, 0x1234));
        assert!(f.push(1, 0x0013, 0xABCD)); // odd: the word at 12h, bytes swapped
        assert!(f.push(3, 0x0082, 0xFFFF)); // CRAM wraps at 128 bytes
        assert!(f.push(5, 0x0004, 0xFFFF));
        assert!(f.is_full() && !f.push(1, 0, 0));
        assert_eq!(f.entries()[1], (1, 0x0013, 0xABCD));
        for _ in 0..4 {
            f.drain(&mut mems_of(&mut v), &mut t, 0);
        }
        assert_eq!(f.entries().len(), 2, "the two VRAM words, a byte a slot");
        assert_eq!(v.vram.bytes()[0x10..0x14], [0x12, 0x34, 0xCD, 0xAB]);
        f.drain(&mut mems_of(&mut v), &mut t, 0);
        f.drain(&mut mems_of(&mut v), &mut t, 0);
        assert!(f.is_empty());
        assert_eq!(v.cram.bytes()[2..4], [0x0E, 0xEE]);
        assert_eq!(v.vsram.bytes()[4..6], [0x03, 0xFF]);
        let texts: Vec<&str> = t.points.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts[..3], ["VRAM 0010h = 12h", "VRAM 0011h = 34h", "VRAM 0013h = ABh"]);
        assert_eq!(texts[4..], ["CRAM 02h = 0EEEh", "VSRAM 04h = 03FFh"]);
    }

    #[test]
    fn save_and_restore_keep_the_entries_and_the_half_written_word() {
        let mut v = Vdp::new();
        let mut a = Fifo::default();
        let mut t = Trace::default();
        a.push(1, 0x20, 0x5566);
        a.push(3, 0x02, 0x0123);
        a.drain(&mut mems_of(&mut v), &mut t, 0);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Fifo::default();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.entries(), b.second_byte), (a.entries(), true));
        b.drain(&mut mems_of(&mut v), &mut t, 0);
        assert_eq!(v.vram.bytes()[0x20..0x22], [0x55, 0x66]);
        assert_eq!(b.entries(), [(3, 0x02, 0x0123)]);
    }
}
