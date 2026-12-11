//! The delta modulation channel (the NESdev wiki's "APU DMC" and "DMA").
//!
//! - $4010 `IL-- RRRR`: IRQ enable, loop, the rate (`timing::DMC_RATES`, CPU cycles per output
//!   bit). Clearing the IRQ enable clears the DMC's IRQ flag.
//! - $4011 `-DDD DDDD`: the output level, directly.
//! - $4012: the sample's address, $C000 + A × 64; $4013: its length, L × 16 + 1 bytes.
//!
//! **The memory reader** fills the 8-bit sample buffer by DMA (`Bus::dma_cycle`) whenever the
//! buffer is empty and bytes remain: the address counts up, wrapping from $FFFF to $8000; when the
//! last byte is read the sample restarts if it loops, or else the IRQ flag sets if the IRQ is
//! enabled. A fill after $4015 starts playback with the buffer empty is a "load" DMA, which halts
//! the CPU from the first get cycle at least 3 CPU cycles after the write (the wiki: "during the
//! 2nd APU cycle after the write"); one after the output unit empties the buffer is a "reload" DMA,
//! halting from the next put cycle. The DMA's timing is the bus's. ESTIMATE: the wiki gives the
//! load's halt as the 3rd or 4th CPU cycle after the write and the reload's as a put cycle, without
//! the reload's latency from the emptying; this takes the first get cycle from write + 3 and the
//! first put cycle after the cycle the buffer empties.
//!
//! **The output unit**: on each timer period, unless silent, bit 0 of the shift register moves the
//! 7-bit level up 2 (if under 126) or down 2 (if over 1), and the register shifts right. After 8
//! bits a new cycle starts: the buffer's byte goes into the shift register (emptying the buffer), or
//! the unit is silent for 8 bits if the buffer is empty.

use crate::nes::timing::{DMC_RATES, GET_PARITY};
use crate::{Component, Reader, Writer};

/// The DMC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dmc {
    pub irq_enabled: bool,
    pub looping: bool,
    pub rate: u8,
    /// The timer, in CPU cycles.
    pub timer: u16,
    pub level: u8,
    pub sample_addr: u16,
    pub sample_len: u16,
    pub addr: u16,
    pub remaining: u16,
    pub buffer: Option<u8>,
    pub shift: u8,
    pub bits: u8,
    pub silent: bool,
    pub irq: bool,
    /// A DMA is wanted: the first cycle it may halt the CPU on.
    pub dma_at: Option<u64>,
}

impl Default for Dmc {
    fn default() -> Dmc {
        Dmc {
            irq_enabled: false,
            looping: false,
            rate: 0,
            timer: DMC_RATES[0] - 1,
            level: 0,
            sample_addr: 0xC000,
            sample_len: 1,
            addr: 0xC000,
            remaining: 0,
            buffer: None,
            shift: 0,
            bits: 8,
            silent: true,
            irq: false,
            dma_at: None,
        }
    }
}

/// The first cycle at or after `from` of parity `parity`.
fn first(from: u64, parity: u64) -> u64 {
    if from % 2 == parity {
        from
    } else {
        from + 1
    }
}

impl Dmc {
    /// A write to its register `reg` (0-3).
    pub fn write(&mut self, reg: u16, v: u8) {
        match reg {
            0 => {
                self.irq_enabled = v & 0x80 != 0;
                self.looping = v & 0x40 != 0;
                self.rate = v & 0x0F;
                if !self.irq_enabled {
                    self.irq = false;
                }
            }
            1 => self.level = v & 0x7F,
            2 => self.sample_addr = 0xC000 | (v as u16) << 6,
            _ => self.sample_len = (v as u16) << 4 | 1,
        }
    }

    /// $4015's bit 4, written in CPU cycle `cycle`.
    pub fn enable(&mut self, on: bool, cycle: u64) {
        self.irq = false;
        if !on {
            self.remaining = 0;
            self.dma_at = None;
        } else if self.remaining == 0 {
            self.addr = self.sample_addr;
            self.remaining = self.sample_len;
            if self.buffer.is_none() && self.dma_at.is_none() {
                self.dma_at = Some(first(cycle + 3, GET_PARITY));
            }
        }
    }

    /// The address the next DMA reads.
    pub fn dma_addr(&self) -> u16 {
        self.addr
    }

    /// The DMA read `byte`: into the buffer, on to the next byte.
    pub fn fill(&mut self, byte: u8) {
        self.dma_at = None;
        if self.remaining == 0 {
            return;
        }
        self.buffer = Some(byte);
        self.addr = if self.addr == 0xFFFF { 0x8000 } else { self.addr + 1 };
        self.remaining -= 1;
        if self.remaining == 0 {
            if self.looping {
                self.addr = self.sample_addr;
                self.remaining = self.sample_len;
            } else if self.irq_enabled {
                self.irq = true;
            }
        }
    }

    /// A CPU cycle (`cycle`): the timer and the output unit, then a reload DMA if the buffer is empty.
    pub fn tick(&mut self, cycle: u64) {
        if self.timer == 0 {
            self.timer = DMC_RATES[self.rate as usize] - 1;
            self.clock_output();
        } else {
            self.timer -= 1;
        }
        if self.buffer.is_none() && self.remaining > 0 && self.dma_at.is_none() {
            self.dma_at = Some(first(cycle + 1, 1 - GET_PARITY));
        }
    }

    fn clock_output(&mut self) {
        if !self.silent {
            if self.shift & 1 != 0 {
                if self.level <= 125 {
                    self.level += 2;
                }
            } else if self.level >= 2 {
                self.level -= 2;
            }
        }
        self.shift >>= 1;
        self.bits -= 1;
        if self.bits == 0 {
            self.bits = 8;
            match self.buffer.take() {
                Some(b) => {
                    self.shift = b;
                    self.silent = false;
                }
                None => self.silent = true,
            }
        }
    }
}

impl Component for Dmc {
    fn save(&self, w: &mut Writer) {
        for b in [self.irq_enabled, self.looping, self.silent, self.irq, self.buffer.is_some()] {
            w.bool(b);
        }
        for v in [self.rate, self.level, self.shift, self.bits, self.buffer.unwrap_or(0)] {
            w.u8(v);
        }
        for v in [self.timer, self.sample_addr, self.sample_len, self.addr, self.remaining] {
            w.u16(v);
        }
        w.bool(self.dma_at.is_some());
        w.u64(self.dma_at.unwrap_or(0));
    }

    fn restore(&mut self, r: &mut Reader) {
        for b in [&mut self.irq_enabled, &mut self.looping, &mut self.silent, &mut self.irq] {
            *b = r.bool();
        }
        let has = r.bool();
        for v in [&mut self.rate, &mut self.level, &mut self.shift, &mut self.bits] {
            *v = r.u8();
        }
        let b = r.u8();
        self.buffer = has.then_some(b);
        for v in [&mut self.timer, &mut self.sample_addr, &mut self.sample_len, &mut self.addr, &mut self.remaining] {
            *v = r.u16();
        }
        let has = r.bool();
        let at = r.u64();
        self.dma_at = has.then_some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_plays_its_bits_and_raises_the_irq_at_its_end() {
        let mut d = Dmc::default();
        d.write(0, 0x8F); // IRQ, rate 15 (54 cycles)
        d.timer = 53; // the timer still runs the old rate's period: line it up
        d.write(1, 64);
        d.write(3, 0); // 1 byte
        d.enable(true, 100);
        assert_eq!(d.dma_at, Some(first(103, GET_PARITY)));
        d.fill(0xFF);
        assert!(d.irq, "the last byte read, no loop: the IRQ");
        assert_eq!((d.remaining, d.addr), (0, 0xC001));
        // the first 8 bits are silent (the buffer was empty when the unit started), then +2 each
        let mut levels = vec![];
        for c in 0..54 * 16 {
            d.tick(c);
            levels.push(d.level);
        }
        assert_eq!(levels[54 * 8 - 1], 64);
        assert_eq!(levels[54 * 16 - 1], 64 + 16, "the 8 bits of $FF");
        assert_eq!(d.dma_at, None, "nothing left to read");
    }

    #[test]
    fn the_address_wraps_to_8000_and_a_looping_sample_restarts() {
        let mut d = Dmc::default();
        d.write(0, 0x40);
        d.write(2, 0xFF); // $FFC0
        d.write(3, 0x04); // 65 bytes
        d.enable(true, 0);
        for _ in 0..64 {
            d.fill(0);
        }
        assert_eq!((d.addr, d.remaining), (0x8000, 1));
        d.fill(0);
        assert_eq!((d.addr, d.remaining, d.irq), (0xFFC0, 65, false));
    }
}
