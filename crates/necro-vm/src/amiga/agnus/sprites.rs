//! Sprite DMA: Agnus's side of the eight sprites (HRM, "Sprites").
//!
//! Each sprite has a pointer, SPRxPT, to a list in chip RAM: a control pair (POS, CTL), then two
//! data words (DATA, DATB) for each line the sprite shows, then the next control pair, for the
//! sprite's next use lower down the screen, and so on; a control pair of two zeros ends the list.
//! POS holds VSTART's bits 7-0 in bits 15-8; CTL VSTOP's bits 7-0 in bits 15-8, VSTART's bit 8 in
//! bit 2 and VSTOP's bit 8 in bit 1. The sprite shows on lines VSTART up to, not including, VSTOP.
//!
//! Sprite n has two slots a line, at CCKs `SPRITE_SLOT + 4n` and `+ 2` (odd CCKs, which the 68000
//! never has). What they fetch follows a state per sprite, which moves on as each line starts:
//!
//! - `Control`: from the first sprite line of a frame (`SPRITE_FIRST_LINE`, an ESTIMATE), and
//!   from the line VSTOP, the slots fetch POS and CTL. Then the sprite waits for VSTART, or is
//!   done for the frame if both words were 0.
//! - `Waiting`: no fetch; on the line VSTART the sprite goes to `Data`.
//! - `Data`: the slots fetch DATA and DATB; on the line VSTOP the sprite goes back to `Control`.
//! - `Done`: no fetch until the next frame.
//!
//! Every fetch moves the pointer on by 2 and goes to Denise's register of the same name, without
//! passing through the custom registers' copies. The pointer is not reloaded at each frame: the
//! copper or the 68000 must write it in the vertical blank. A bitplane fetch takes a sprite's slot
//! when DDFSTRT is early (the bitplane wins): the sprite's word is not fetched on that line, and
//! the pointer does not move. In the `Control` state that shifts the list: with the POS slot
//! taken, the CTL slot reads the POS word as CTL, and the end-of-list check compares the stale
//! POS of the last control fetch; with the CTL slot taken, the sprite stays in `Control` and the
//! next line's POS slot reads the CTL word as POS. ESTIMATE: vAmiga (Task 24): the HRM says only
//! that the sprite is lost; what the hardware fetches afterwards is this model's guess.
//! Agnus also sees the 68000's and the copper's writes to SPRxPOS and SPRxCTL, for VSTART and
//! VSTOP.

use super::super::be16;
use super::super::timing::{SPRITE_FIRST_LINE, SPRITE_SLOT};
use crate::{Component, PagedMem, Reader, Writer};

/// A sprite pointer: 512 KB of chip RAM, word-aligned.
const PT_MASK: u32 = 0x7_FFFE;

/// What a sprite's DMA does on the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SprState {
    /// Fetches POS and CTL.
    #[default]
    Control,
    /// Waits for VSTART.
    Waiting,
    /// Fetches DATA and DATB, up to VSTOP.
    Data,
    /// Fetches nothing until the next frame.
    Done,
}

impl SprState {
    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(c: u8) -> SprState {
        match c {
            1 => SprState::Waiting,
            2 => SprState::Data,
            3 => SprState::Done,
            _ => SprState::Control,
        }
    }

    /// The state fetches words on its line.
    fn fetches(self) -> bool {
        matches!(self, SprState::Control | SprState::Data)
    }
}

/// The eight sprites' DMA.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpriteDma {
    /// SPR0PT-SPR7PT.
    pub pt: [u32; 8],
    /// The first line each sprite shows (9 bits).
    pub vstart: [u16; 8],
    /// The line after its last (9 bits).
    pub vstop: [u16; 8],
    pub state: [SprState; 8],
    /// The POS word the last control fetch read, to tell the end of the list once CTL comes.
    pos: [u16; 8],
}

impl SpriteDma {
    /// The sprite whose slot CCK `h` is, and whether it is the second of its two.
    pub fn slot(h: u16) -> Option<(u8, bool)> {
        let at = h.checked_sub(SPRITE_SLOT)?;
        (at < 32 && at % 2 == 0).then_some(((at / 4) as u8, at % 4 == 2))
    }

    /// The sprite fetching at CCK `h` of line `v`, if it has the slot and fetches on this line.
    pub fn fetch_at(&self, v: u16, h: u16) -> Option<u8> {
        let (n, _) = Self::slot(h)?;
        (v >= SPRITE_FIRST_LINE && self.state[n as usize].fetches()).then_some(n)
    }

    /// A line starts: each sprite's state moves on. The frame's first sprite line starts every
    /// list again; VSTART starts the data; VSTOP fetches the next control words.
    pub fn new_line(&mut self, v: u16) {
        for n in 0..8 {
            let s = &mut self.state[n];
            if v == SPRITE_FIRST_LINE {
                *s = SprState::Control;
                continue;
            }
            if *s == SprState::Waiting && v == self.vstart[n] {
                *s = SprState::Data;
            }
            if *s == SprState::Data && v == self.vstop[n] {
                *s = SprState::Control;
            }
        }
    }

    /// Sprite `n`'s fetch in its first slot (`second` false) or its second: the word at its
    /// pointer, which moves on by 2, and the Denise register it goes to (0 POS, 1 CTL, 2 DATA,
    /// 3 DATB). The CTL fetch decides what the sprite does next. If a bitplane took the POS
    /// slot, `pos[i]` is the last control fetch's (stale) and `word` the POS word: an ESTIMATE
    /// (see the module doc).
    pub fn fetch(&mut self, chip: &PagedMem, n: u8, second: bool) -> (u16, u16) {
        let i = n as usize;
        let word = be16(chip, self.pt[i] as usize);
        self.pt[i] = self.pt[i].wrapping_add(2) & PT_MASK;
        let control = self.state[i] == SprState::Control;
        match (control, second) {
            (true, false) => {
                self.pos[i] = word;
                self.write_pos(n, word);
            }
            (true, true) => {
                self.write_ctl(n, word);
                let end = self.pos[i] == 0 && word == 0;
                self.state[i] = if end { SprState::Done } else { SprState::Waiting };
            }
            _ => {}
        }
        (if control { 0 } else { 2 } + second as u16, word)
    }

    /// A write to SPRxPTH (`low` false) or SPRxPTL for sprite `n` (0-7).
    pub fn write_pt(&mut self, n: u8, low: bool, v: u16) {
        let p = &mut self.pt[n as usize];
        *p = if low { *p & 0xFFFF_0000 | v as u32 } else { *p & 0xFFFF | (v as u32) << 16 } & PT_MASK;
    }

    /// SPRxPOS as Agnus sees it: VSTART's bits 7-0.
    pub fn write_pos(&mut self, n: u8, v: u16) {
        let s = &mut self.vstart[n as usize];
        *s = *s & 0x100 | v >> 8;
    }

    /// SPRxCTL as Agnus sees it: VSTOP's bits 7-0, VSTART's and VSTOP's bit 8.
    pub fn write_ctl(&mut self, n: u8, v: u16) {
        let i = n as usize;
        self.vstart[i] = self.vstart[i] & 0xFF | (v & 4) << 6;
        self.vstop[i] = v >> 8 | (v & 2) << 7;
    }
}

impl Component for SpriteDma {
    fn save(&self, w: &mut Writer) {
        for n in 0..8 {
            w.u32(self.pt[n]);
            w.u16(self.vstart[n]);
            w.u16(self.vstop[n]);
            w.u8(self.state[n].code());
            w.u16(self.pos[n]);
        }
    }

    fn restore(&mut self, r: &mut Reader) {
        for n in 0..8 {
            self.pt[n] = r.u32();
            self.vstart[n] = r.u16();
            self.vstop[n] = r.u16();
            self.state[n] = SprState::from_code(r.u8());
            self.pos[n] = r.u16();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sprite_has_two_odd_slots_four_ccks_apart() {
        assert_eq!(SpriteDma::slot(0x15), Some((0, false)));
        assert_eq!(SpriteDma::slot(0x17), Some((0, true)));
        assert_eq!(SpriteDma::slot(0x19), Some((1, false)));
        assert_eq!(SpriteDma::slot(0x33), Some((7, true)));
        assert_eq!(SpriteDma::slot(0x16), None);
        assert_eq!(SpriteDma::slot(0x13), None);
        assert_eq!(SpriteDma::slot(0x35), None);
    }

    #[test]
    fn ctl_and_pos_give_vstart_and_vstop_with_their_ninth_bits() {
        let mut s = SpriteDma::default();
        s.write_pos(3, 0x2C90);
        s.write_ctl(3, 0x4006);
        assert_eq!((s.vstart[3], s.vstop[3]), (0x12C, 0x140));
        s.write_ctl(3, 0x4000);
        assert_eq!((s.vstart[3], s.vstop[3]), (0x2C, 0x40));
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut s = SpriteDma::default();
        s.write_pt(5, false, 0x0001);
        s.write_pt(5, true, 0x2345);
        s.write_pos(5, 0x3000);
        s.write_ctl(5, 0x3800);
        s.state[5] = SprState::Data;
        s.pos[5] = 0x3000;
        let mut w = Writer::new();
        s.save(&mut w);
        let mut t = SpriteDma::default();
        let mut r = Reader::new(&w.buf);
        t.restore(&mut r);
        assert!(r.done());
        assert_eq!(t, s);
        assert_eq!(t.pt[5], 0x1_2344);
    }
}
