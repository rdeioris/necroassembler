//! ADPCM-A, the YM2610's six channels of short samples (the YM2608's rhythm part, with its samples outside).
//! Written from the YM2608 application manual, chapter 4, the NeoGeo Development Wiki's ADPCM page and its
//! codec's account of the format.
//!
//! The channels take turns, a nibble each: [`AdpcmA::step`] is a channel's turn, 72 of the chip's clocks, so a
//! channel plays 8 MHz / 432 samples a second. A byte holds two, the high half first. Each moves a 12-bit
//! level, which wraps, by (2n + 1) / 8 of a step; the steps are 49, a tenth apart.
//!
//! A sample starts and stops at 256-byte units; its address counts 20 bits, inside the 1 MB page of its start.
//! A channel stops on its turn after its last nibble, and raises its end flag there. ESTIMATE: the start
//! address is taken at the key on, the stop address is compared as it stands.
//!
//! The volumes are attenuations of 0.75 dB a unit, the channel's (0-31) and the master's (0-63) added.
//! ESTIMATE: 63 and more are silence, as MAME 0.276 has it (the manual gives the master's 0 as -47.25 dB).

use crate::{Component, Reader, Writer};

/// The chip's clocks a turn.
pub const STEP_CLOCKS: u32 = 72;
pub const REGISTERS: usize = 0x30;

/// 16 x 1.1^n.
const STEPS: [i32; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190,
    209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552,
];
/// How far each size moves the place in the table.
const MOVES: [i8; 8] = [-1, -1, -1, -1, 2, 5, 7, 9];

/// 4096 x 2^(-n/8): eight units of 0.75 dB halve.
const GAINS: [i32; 8] = [4096, 3756, 3444, 3158, 2896, 2656, 2435, 2233];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Channel {
    pub playing: bool,
    /// The byte the next nibble is in, and whether it is the low one.
    pub addr: u32,
    pub low: bool,
    /// The last nibble has been played.
    over: bool,
    byte: u8,
    /// 12 bits, signed.
    pub level: i16,
    pub step: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdpcmA {
    pub regs: [u8; REGISTERS],
    pub channels: [Channel; 6],
    /// The channel whose turn is next.
    turn: u8,
}

impl Default for AdpcmA {
    fn default() -> AdpcmA {
        AdpcmA { regs: [0; REGISTERS], channels: Default::default(), turn: 0 }
    }
}

/// What a turn did.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Turn {
    pub channel: usize,
    /// The byte of the V ROM read.
    pub read: Option<u32>,
    pub ended: bool,
}

impl AdpcmA {
    /// A register written: for a key on, the channels it starts.
    pub fn write(&mut self, reg: u8, v: u8) -> u8 {
        self.regs[reg as usize] = v;
        if reg != 0 {
            return 0;
        }
        for ch in (0..6).filter(|ch| v >> ch & 1 != 0) {
            let addr = self.start(ch);
            self.channels[ch] = Channel { playing: v & 0x80 == 0, addr, ..Default::default() };
        }
        if v & 0x80 == 0 {
            v & 0x3F
        } else {
            0
        }
    }

    fn address(&self, at: usize) -> u32 {
        u32::from_le_bytes([0, self.regs[at], self.regs[at + 8], 0])
    }

    pub fn start(&self, ch: usize) -> u32 {
        self.address(0x10 + ch)
    }

    /// The last byte.
    pub fn stop(&self, ch: usize) -> u32 {
        self.address(0x20 + ch) | 0xFF
    }

    /// The attenuation, in units of 0.75 dB.
    pub fn attenuation(&self, ch: usize) -> u8 {
        (!self.regs[1] & 0x3F) + (!self.regs[8 + ch] & 0x1F)
    }

    /// The pan's bits, left above right.
    pub fn pan(&self, ch: usize) -> u8 {
        self.regs[8 + ch] >> 6
    }

    /// Channel `ch`'s output, 16 bits: its 12-bit level at its volume.
    pub fn output(&self, ch: usize) -> i32 {
        match self.attenuation(ch) {
            a if a < 63 => self.channels[ch].level as i32 * GAINS[a as usize & 7] >> 8 + (a >> 3),
            _ => 0,
        }
    }

    /// The next channel's turn.
    pub fn step(&mut self, rom: &[u8]) -> Turn {
        let ch = self.turn as usize;
        self.turn = (self.turn + 1) % 6;
        let stop = self.stop(ch);
        let c = &mut self.channels[ch];
        let mut turn = Turn { channel: ch, ..Default::default() };
        if !c.playing {
            return turn;
        }
        if c.over {
            *c = Channel { addr: c.addr, ..Default::default() };
            turn.ended = true;
            return turn;
        }
        if !c.low {
            c.byte = rom.get(c.addr as usize).copied().unwrap_or(0);
            turn.read = Some(c.addr);
        }
        let code = if c.low { c.byte & 15 } else { c.byte >> 4 };
        let change = (2 * (code as i32 & 7) + 1) * STEPS[c.step as usize] / 8;
        let level = c.level as i32 + if code & 8 != 0 { -change } else { change };
        c.level = ((level << 20) >> 20) as i16;
        c.step = (c.step as i8 + MOVES[code as usize & 7]).clamp(0, 48) as u8;
        if c.low {
            c.over = (c.addr ^ stop) & 0xF_FFFF == 0;
            c.addr = c.addr & !0xF_FFFF | (c.addr + 1) & 0xF_FFFF;
        }
        c.low = !c.low;
        turn
    }
}

impl Component for AdpcmA {
    fn save(&self, w: &mut Writer) {
        w.bytes(&self.regs);
        for c in &self.channels {
            w.u8(c.playing as u8 | (c.low as u8) << 1 | (c.over as u8) << 2);
            w.u32(c.addr);
            w.u8(c.byte);
            w.u16(c.level as u16);
            w.u8(c.step);
        }
        w.u8(self.turn);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.regs.copy_from_slice(r.bytes());
        for c in &mut self.channels {
            let bits = r.u8();
            (c.playing, c.low, c.over) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            c.addr = r.u32();
            c.byte = r.u8();
            c.level = r.u16() as i16;
            c.step = r.u8();
        }
        self.turn = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Channel `ch` keyed on from unit `start` to `stop`, at full volume.
    fn keyed(ch: usize, start: u16, stop: u16) -> AdpcmA {
        let mut a = AdpcmA::default();
        a.write(1, 0x3F);
        a.write(8 + ch as u8, 0xDF);
        for (at, v) in [(0x10, start), (0x20, stop)] {
            a.write(at + ch as u8, v as u8);
            a.write(at + 8 + ch as u8, (v >> 8) as u8);
        }
        assert_eq!(a.write(0, 1 << ch), 1 << ch);
        a
    }

    /// Channel `ch`'s next turn.
    fn turn(a: &mut AdpcmA, ch: usize, rom: &[u8]) -> Turn {
        loop {
            let t = a.step(rom);
            if t.channel == ch {
                return t;
            }
        }
    }

    #[test]
    fn the_first_nibbles_by_hand() {
        let mut rom = vec![0; 0x300];
        // 7: 15 * 16 / 8 = 30, the step 9 up to 37; then F: 15 * 37 / 8 = 69 down, up to 88
        // 0: 88 / 8 = 11 up, down to 80; 8: 80 / 8 = 10 down
        rom[0x200..0x202].copy_from_slice(&[0x7F, 0x08]);
        let mut a = keyed(2, 2, 2);
        let got: Vec<_> = (0..4)
            .map(|_| {
                let t = turn(&mut a, 2, &rom);
                (t.read, a.channels[2].level)
            })
            .collect();
        assert_eq!(got, [(Some(0x200), 30), (None, -39), (Some(0x201), -28), (None, -38)]);
        assert_eq!(a.output(2), -38 * 16);
    }

    #[test]
    fn it_ends_after_its_last_nibble_and_stays_in_its_page() {
        let rom = vec![0x08; 0x400];
        let mut a = keyed(5, 1, 2);
        for n in 0..1024 {
            assert!(!turn(&mut a, 5, &rom).ended, "{n}");
        }
        assert!(turn(&mut a, 5, &rom).ended);
        assert!(!a.channels[5].playing && a.output(5) == 0);
        assert!(!turn(&mut a, 5, &rom).ended, "once");
        // a stop before the start goes round the megabyte
        let mut a = keyed(0, 0x1FFF, 0x1000);
        let reads: Vec<_> = (0..514).filter_map(|_| turn(&mut a, 0, &rom).read).collect();
        assert_eq!((reads[0], reads[255], reads[256]), (0x1F_FF00, 0x1F_FFFF, 0x10_0000));
    }

    #[test]
    fn the_level_wraps_at_12_bits() {
        let rom = vec![0x77; 0x100];
        let mut a = keyed(0, 0, 0);
        let mut before = 0;
        let wrapped = (0..200).any(|_| {
            turn(&mut a, 0, &rom);
            let now = a.channels[0].level;
            assert!((-2048..2048).contains(&now));
            std::mem::replace(&mut before, now) > now
        });
        assert!(wrapped);
    }

    #[test]
    fn eight_units_halve() {
        let mut a = keyed(0, 0, 0);
        a.channels[0].level = 2000;
        assert_eq!(a.output(0), 32000);
        a.write(8, 0xC0 | 31 - 8);
        assert_eq!(a.output(0), 16000);
        a.write(1, 63 - 16);
        assert_eq!(a.output(0), 4000);
        a.write(8, 0xC0 | 31 - 9);
        assert!((3660..3680).contains(&a.output(0)), "0.75 dB less");
        a.write(1, 0);
        assert_eq!(a.output(0), 0);
        a.write(0, 0x81);
        assert!(!a.channels[0].playing, "dumped");
    }
}
