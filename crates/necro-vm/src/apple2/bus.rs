//! The Apple II+'s bus (Apple II Reference Manual, memory map; Sather, chapters 5 and 7):
//!
//! | Addresses   | What                                                                       |
//! |-------------|----------------------------------------------------------------------------|
//! | $0000-$BFFF | 48 KB of RAM                                                               |
//! | $C000-$C00F | KBD: the keyboard's code, the strobe in bit 7                              |
//! | $C010-$C01F | KBDSTRB: clears the strobe                                                 |
//! | $C020-$C02F | the cassette output: toggles                                               |
//! | $C030-$C03F | SPKR: the speaker toggles                                                  |
//! | $C040-$C04F | the game port's utility strobe                                             |
//! | $C050-$C05F | the video soft switches and the annunciators (`video::Video::switch`)     |
//! | $C060-$C06F | the cassette input, buttons 0-2, paddles 0-3 in bit 7 ($C068-$C06F mirror)  |
//! | $C070-$C07F | PTRIG: starts the paddles' timers                                          |
//! | $C080-$CFFF | the slots' I/O and ROM: empty                                              |
//! | $D000-$FFFF | the ROM: the stub (`stub.rs`) or Apple's 12 KB                             |
//!
//! The soft switches act on any access, read or write, dummy ones included (an `INC $C030` clicks
//! the speaker three times). **The floating bus**: a read that nothing drives gives the byte the
//! video fetched in the same cycle (`Video::byte`): every switch but KBD, and the empty slots. The
//! game port's inputs drive bit 7 only: nothing is plugged in, so it is 0 (no button pressed, the
//! paddles' timers run out at once) under the floating bits 0-6.
//!
//! The bus owns the chips. A cycle is the video's fetch (`before_cpu`, PHASE 1), the CPU's access,
//! then `after_cpu`: the speaker's count and sample, the scanner's step. There is no IRQ, NMI or
//! RDY source: no card is in a slot.

use super::keyboard::Keyboard;
use super::speaker::Speaker;
use super::stub;
use super::video::Video;
use crate::mos6502::Mos6502Bus;
use crate::{Component, PagedMem, Reader, Writer};

/// RAM's size: $0000-$BFFF.
pub const RAM_SIZE: usize = 0xC000;

/// The system around the CPU.
#[derive(Clone)]
pub struct Bus {
    pub ram: PagedMem,
    /// $D000-$FFFF (not machine state).
    pub rom: Vec<u8>,
    /// Apple's ROM was given (else the stub).
    pub real_rom: bool,
    pub video: Video,
    pub speaker: Speaker,
    pub keyboard: Keyboard,
    /// The cassette output's level (toggled by $C02x).
    pub cassette: bool,
    /// The CPU cycle running (the cycles before it, counted from power-on).
    pub cycle: u64,
}

impl Bus {
    /// The machine with `rom` at $D000 (12 KB), its RAM clear.
    pub fn new(rom: Vec<u8>, real_rom: bool) -> Bus {
        assert_eq!(rom.len(), stub::ROM_SIZE);
        Bus {
            ram: PagedMem::new(RAM_SIZE),
            rom,
            real_rom,
            video: Video::new(),
            speaker: Speaker::new(),
            keyboard: Keyboard::default(),
            cassette: false,
            cycle: 0,
        }
    }

    /// The video's fetch, before the CPU's access.
    pub fn before_cpu(&mut self) {
        self.video.fetch(&self.ram);
    }

    /// The chips' share of the cycle, after the CPU's access.
    pub fn after_cpu(&mut self) {
        self.speaker.step();
        if self.video.step() {
            self.speaker.end_frame();
        }
        self.cycle += 1;
    }

    /// An access to $C000-$C0FF: its side effect, and what a read gives.
    fn io(&mut self, a: u16) -> u8 {
        let floating = self.video.byte;
        match a & 0xF0 {
            0x00 => return self.keyboard.data(),
            0x10 => self.keyboard.clear(),
            0x20 => self.cassette = !self.cassette,
            0x30 => self.speaker.toggle(self.cycle),
            0x50 => self.video.switch(a),
            0x60 => return floating & 0x7F,
            _ => {}
        }
        floating
    }

    /// A read without side effects.
    pub fn peek_at(&self, a: u16) -> u8 {
        match a {
            0x0000..=0xBFFF => self.ram.read8(a as usize),
            0xC000..=0xC00F => self.keyboard.data(),
            0xC060..=0xC06F => self.video.byte & 0x7F,
            0xC010..=0xCFFF => self.video.byte,
            _ => self.rom[(a - 0xD000) as usize],
        }
    }

    pub fn memories(&self) -> Vec<&PagedMem> {
        let mut m = vec![&self.ram];
        m.extend(self.video.memories());
        m
    }

    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let mut m = vec![&mut self.ram];
        m.extend(self.video.memories_mut());
        m
    }
}

impl Mos6502Bus for Bus {
    fn read(&mut self, a: u16) -> u8 {
        match a {
            0xC000..=0xC0FF => self.io(a),
            _ => self.peek_at(a),
        }
    }

    fn write(&mut self, a: u16, v: u8) {
        match a {
            0x0000..=0xBFFF => self.ram.write8(a as usize, v),
            0xC000..=0xC0FF => {
                self.io(a);
            }
            _ => {}
        }
    }

    fn irq(&self) -> bool {
        false
    }

    fn nmi(&self) -> bool {
        false
    }

    fn peek(&self, a: u16) -> u8 {
        self.peek_at(a)
    }
}

impl Component for Bus {
    fn save(&self, w: &mut Writer) {
        self.video.save(w);
        self.speaker.save(w);
        self.keyboard.save(w);
        w.bool(self.cassette);
        w.u64(self.cycle);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.video.restore(r);
        self.speaker.restore(r);
        self.keyboard.restore(r);
        self.cassette = r.bool();
        self.cycle = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_act_on_reads_and_writes_and_float_the_video_byte() {
        let mut b = Bus::new(stub::rom(0x0803), false);
        b.video.byte = 0xA5;
        assert_eq!(b.read(0xC050), 0xA5);
        assert!(!b.video.text);
        b.write(0xC051, 0);
        assert!(b.video.text);
        assert_eq!(b.read(0xC030), 0xA5);
        b.write(0xC03F, 0);
        assert_eq!(b.speaker.toggles, 2);
        assert_eq!(b.read(0xC061), 0x25, "a button not pressed: bit 7 low under the floating bits");
        assert_eq!(b.read(0xC0E8), 0xA5, "an empty slot's I/O");
        assert_eq!(b.read(0xC600), 0xA5, "an empty slot's ROM");
        b.keyboard.press(b'Q');
        assert_eq!(b.read(0xC00A), 0xD1);
        assert_eq!(b.read(0xC01F), 0xA5);
        assert_eq!(b.read(0xC000), 0x51);
        assert_eq!(b.read(0xFFFC), 0x00);
        assert_eq!(b.read(0xFFFD), 0xFF);
        b.write(0xBFFF, 7);
        assert_eq!(b.peek(0xBFFF), 7);
        b.write(0xE000, 7);
        assert_eq!(b.peek(0xE000), 0, "ROM");
    }
}
