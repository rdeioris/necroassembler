//! ADPCM-B, the YM2610's channel of long samples: Yamaha's Delta-T, as the YM2608 has it, with its samples in a
//! ROM. Written from the YM2608 application manual, chapter 5, and the NeoGeo Development Wiki's ADPCM page.
//!
//! Once a sample of the chip ([`AdpcmB::sample`], 55.5 kHz) Delta-N is added to a 16-bit fraction; each time
//! it runs over, the next nibble is decoded. What is heard is the line between the last two levels, at the
//! fraction (the manual's "linear interpolation at 55.5 kHz"; ESTIMATE: its rounding), so a level sounds a
//! step after it is decoded.
//!
//! A sample starts and stops at 256-byte units, with 24 bits of address. After the last nibble the channel
//! stops and raises its end flag, or with REPEAT starts over, its level and step too (as the manual's
//! initialisation has them at a start).
//! ESTIMATE: writing START while the channel plays starts it again (as in MAME 0.276), and a channel that ends
//! goes silent.

use crate::{Component, Reader, Writer};

pub const REGISTERS: usize = 12;
const CONTROL: u8 = 0;
pub const START: u8 = 0x80;
pub const REPEAT: u8 = 0x10;
pub const RESET: u8 = 0x01;

const STEP_FIRST: i32 = 127;
const STEP_LAST: i32 = 24576;
/// What each size multiplies the step by, in 64ths.
const SCALES: [i32; 8] = [57, 57, 57, 57, 77, 102, 128, 153];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdpcmB {
    /// $10-$1B.
    pub regs: [u8; REGISTERS],
    pub playing: bool,
    /// The byte the next nibble is in, and whether it is the low one.
    pub addr: u32,
    pub low: bool,
    /// The last nibble has been decoded.
    over: bool,
    byte: u8,
    /// The two levels heard between, the older first.
    pub levels: [i16; 2],
    pub step: u16,
    pub fraction: u16,
}

impl Default for AdpcmB {
    fn default() -> AdpcmB {
        AdpcmB {
            regs: [0; REGISTERS],
            playing: false,
            addr: 0,
            low: false,
            over: false,
            byte: 0,
            levels: [0; 2],
            step: STEP_FIRST as u16,
            fraction: 0,
        }
    }
}

/// What a sample did.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Did {
    pub read: Option<u32>,
    /// The sample ended; with REPEAT it started over.
    pub ended: bool,
}

impl AdpcmB {
    /// Register `reg` (0 is $10) written: whether it started the channel.
    pub fn write(&mut self, reg: u8, v: u8) -> bool {
        self.regs[reg as usize] = v;
        if reg != CONTROL {
            return false;
        }
        if v & RESET != 0 || v & START == 0 {
            self.playing = false;
            self.levels = [0; 2];
            return false;
        }
        self.begin();
        self.fraction = 0;
        self.playing = true;
        true
    }

    fn begin(&mut self) {
        self.addr = self.start();
        self.low = false;
        self.over = false;
        self.levels = [0; 2];
        self.step = STEP_FIRST as u16;
    }

    fn address(&self, at: usize) -> u32 {
        u32::from_le_bytes([0, self.regs[at], self.regs[at + 1], 0])
    }

    pub fn start(&self) -> u32 {
        self.address(2)
    }

    /// The last byte.
    pub fn stop(&self) -> u32 {
        self.address(4) | 0xFF
    }

    pub fn delta_n(&self) -> u16 {
        u16::from_le_bytes([self.regs[9], self.regs[10]])
    }

    pub fn volume(&self) -> u8 {
        self.regs[11]
    }

    /// The pan's bits, left above right.
    pub fn pan(&self) -> u8 {
        self.regs[1] >> 6
    }

    pub fn repeats(&self) -> bool {
        self.regs[0] & REPEAT != 0
    }

    /// The output, 16 bits.
    pub fn output(&self) -> i32 {
        let [a, b] = self.levels.map(|v| v as i32);
        let between = a + ((b - a) as i64 * self.fraction as i64 >> 16) as i32;
        between * self.volume() as i32 >> 8
    }

    /// One sample of the chip.
    pub fn sample(&mut self, rom: &[u8]) -> Did {
        let mut did = Did::default();
        if !self.playing {
            return did;
        }
        let (fraction, over) = self.fraction.overflowing_add(self.delta_n());
        self.fraction = fraction;
        if !over {
            return did;
        }
        if self.over {
            did.ended = true;
            if !self.repeats() {
                self.playing = false;
                self.levels = [0; 2];
                return did;
            }
            self.begin();
        }
        if !self.low {
            self.byte = rom.get(self.addr as usize).copied().unwrap_or(0);
            did.read = Some(self.addr);
        }
        let code = if self.low { self.byte & 15 } else { self.byte >> 4 };
        let change = (2 * (code as i32 & 7) + 1) * self.step as i32 / 8;
        let level = self.levels[1] as i32 + if code & 8 != 0 { -change } else { change };
        self.levels = [self.levels[1], level.clamp(-32768, 32767) as i16];
        self.step = (self.step as i32 * SCALES[code as usize & 7] / 64).clamp(STEP_FIRST, STEP_LAST) as u16;
        if self.low {
            self.over = self.addr == self.stop();
            self.addr = (self.addr + 1) & 0xFF_FFFF;
        }
        self.low = !self.low;
        did
    }
}

impl Component for AdpcmB {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        w.u8(self.playing as u8 | (self.low as u8) << 1 | (self.over as u8) << 2);
        w.u32(self.addr);
        w.u8(self.byte);
        w.u16(self.levels[0] as u16);
        w.u16(self.levels[1] as u16);
        w.u16(self.step);
        w.u16(self.fraction);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        let bits = r.u8();
        (self.playing, self.low, self.over) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
        self.addr = r.u32();
        self.byte = r.u8();
        self.levels = [r.u16() as i16, r.u16() as i16];
        self.step = r.u16();
        self.fraction = r.u16();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(control: u8, delta_n: u16, stop: u8) -> AdpcmB {
        let mut b = AdpcmB::default();
        for (reg, v) in [(1, 0xC0), (4, stop), (9, delta_n as u8), (10, (delta_n >> 8) as u8), (11, 0xFF)] {
            assert!(!b.write(reg, v));
        }
        assert!(b.write(0, control));
        b
    }

    #[test]
    fn the_first_nibbles_by_hand() {
        // 7: 15 * 127 / 8 = 238, the step 153/64 up to 303; 0: 303 / 8 = 37, down to 269
        // F: 15 * 269 / 8 = 504 down, up to 643; 8: 80 down
        let mut b = started(START, 0x8000, 0);
        let rom = [0x70, 0xF8];
        let mut got = vec![];
        for n in 0..8 {
            let did = b.sample(&rom);
            assert_eq!(did.read, [None, Some(0), None, None, None, Some(1), None, None][n], "{n}");
            if n % 2 == 1 {
                got.push((b.levels[1], b.step));
            }
        }
        assert_eq!(got, [(238, 303), (275, 269), (-229, 643), (-309, 572)]);
        assert_eq!(b.output(), -229 * 255 >> 8, "a step behind");
        b.sample(&rom);
        assert_eq!(b.output(), -269 * 255 >> 8, "half way to the next");
    }

    #[test]
    fn delta_n_is_the_rate() {
        // 18.5 kHz of 55.5: a nibble every three samples
        let mut b = started(START | REPEAT, 0x5556, 0xFF);
        let reads = (0..6000).filter(|_| b.sample(&[]).read.is_some()).count();
        assert_eq!(reads, 1000);
    }

    #[test]
    fn it_ends_or_repeats() {
        let rom = vec![0x08; 0x100];
        for (control, after) in [(START, false), (START | REPEAT, true)] {
            let mut b = started(control, 0xFFFF, 0);
            let ends: Vec<_> = (0..1100).filter(|_| b.sample(&rom).ended).collect();
            // the first sample's fraction is one short of a step
            assert_eq!(ends, if after { vec![513, 1025] } else { vec![513] });
            assert_eq!(b.playing, after);
            assert!(after || b.output() == 0);
        }
        let mut b = started(START, 0xFFFF, 0);
        b.write(0, RESET);
        assert!(!b.playing);
    }
}
