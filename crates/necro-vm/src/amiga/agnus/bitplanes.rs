//! Bitplane DMA: where on a line Agnus fetches each plane's words (HRM, "Bitplane DMA").
//!
//! DDFSTRT and DDFSTOP open and close the data fetch window, in colour clocks. Fetches come in
//! units of 8 CCKs: in low-res each unit fetches one word of every plane, in the order of
//! `LORES_ORDER` (planes 1-4 on odd CCKs, 5 and 6 on even ones); in high-res a unit is two
//! 4-CCK halves, each fetching one word of planes 1-4 (`HIRES_ORDER`). The unit that starts at or
//! before DDFSTOP is the last, so a line fetches `(DDFSTOP - DDFSTRT) / 8 + 1` units: 20 words a
//! plane in low-res for the standard $38-$D0 (320 pixels), 40 in high-res for $3C-$D4.
//!
//! DIWSTRT's and DIWSTOP's vertical positions gate the lines that fetch: from DIWSTRT's line
//! (V7-V0, V8 = 0) up to, not including, DIWSTOP's (V7-V0, V8 = NOT V7).
//!
//! Each fetch reads the word at the plane's pointer and moves it on by 2; after the line's last
//! fetch the odd planes' pointers add BPL1MOD and the even planes' BPL2MOD (signed).
//!
//! Not modelled yet (Task 24 checks them against vAmiga): the hardware's clamping of DDFSTRT and
//! DDFSTOP to $18 and $D8, BPU or DDF changes in the middle of a line, and a fetch window that
//! runs past the end of the line ($E2).

use super::super::be16;
use crate::{Component, PagedMem, Reader, Writer};

/// Low-res fetch unit: the plane at each of its 8 CCKs (0 = none). HRM, "Bitplane DMA".
pub const LORES_ORDER: [u8; 8] = [0, 4, 6, 2, 0, 3, 5, 1];
/// High-res fetch unit of 4 CCKs.
pub const HIRES_ORDER: [u8; 4] = [4, 2, 3, 1];
/// DDFSTRT and DDFSTOP hold H8-H3 in bits 7-2 (the OCS Agnus ignores the rest).
const DDF_MASK: u16 = 0x00FC;
/// A bitplane pointer: 512 KB of chip RAM, word-aligned.
const PT_MASK: u32 = 0x7_FFFE;

/// The bitplane registers as Agnus sees them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitplanes {
    /// BPL1PT-BPL6PT.
    pub pt: [u32; 6],
    /// BPL1MOD, for the odd planes.
    pub mod1: i16,
    /// BPL2MOD, for the even planes.
    pub mod2: i16,
    pub ddfstrt: u16,
    pub ddfstop: u16,
    pub diwstrt: u16,
    pub diwstop: u16,
    /// BPLCON0's BPU: the number of planes.
    pub bpu: u8,
    /// BPLCON0's HIRES.
    pub hires: bool,
}

impl Bitplanes {
    /// The planes this mode fetches: up to 6 in low-res, 4 in high-res.
    // ESTIMATE: BPU 7 is undocumented in the HRM; treated as 6 here and in Denise; it is commonly
    // reported as a 4-plane fetch with a 6-plane display (Task 24 checks it against vAmiga)
    fn planes(&self) -> u8 {
        self.bpu.min(if self.hires { 4 } else { 6 })
    }

    /// Line `v` is inside the display window's vertical span.
    fn line_fetches(&self, v: u16) -> bool {
        let start = self.diwstrt >> 8;
        let stop7 = self.diwstop >> 8;
        let stop = stop7 | (!stop7 >> 7 & 1) << 8;
        (start..stop).contains(&v)
    }

    /// The first CCK of the fetch window and the CCK just past its last unit.
    fn window(&self) -> (u16, u16) {
        let (start, stop) = (self.ddfstrt & DDF_MASK, self.ddfstop & DDF_MASK);
        let units = stop.saturating_sub(start) / 8 + 1;
        (start, start + units * 8)
    }

    /// The plane (1-6) fetched at CCK h on line v, if any.
    pub fn fetch_at(&self, v: u16, h: u16) -> Option<u8> {
        let (start, end) = self.window();
        if self.planes() == 0 || !(start..end).contains(&h) || !self.line_fetches(v) {
            return None;
        }
        let at = (h - start) as usize;
        let plane = if self.hires { HIRES_ORDER[at % 4] } else { LORES_ORDER[at % 8] };
        (plane != 0 && plane <= self.planes()).then_some(plane)
    }

    /// The CCK of the line's last fetch: the window's last CCK, because plane 1 closes every fetch
    /// unit in both resolutions and any fetching mode has plane 1.
    fn last_fetch(&self) -> u16 {
        self.window().1 - 1
    }

    /// Plane `n`'s fetch at CCK `h`: the word at its pointer, which moves on by 2; after the
    /// line's last fetch every fetched plane's pointer adds its modulo.
    pub fn fetch(&mut self, chip: &PagedMem, n: u8, h: u16) -> u16 {
        let i = (n - 1) as usize;
        let word = be16(chip, self.pt[i] as usize);
        self.pt[i] = self.pt[i].wrapping_add(2) & PT_MASK;
        if h == self.last_fetch() {
            for p in 0..self.planes() as usize {
                let m = if p % 2 == 0 { self.mod1 } else { self.mod2 };
                self.pt[p] = self.pt[p].wrapping_add(m as i32 as u32) & PT_MASK;
            }
        }
        word
    }

    /// A write to BPLxPTH (`low` false) or BPLxPTL for plane `n` (1-6).
    pub fn write_pt(&mut self, n: u8, low: bool, v: u16) {
        let p = &mut self.pt[(n - 1) as usize];
        *p = if low { *p & 0xFFFF_0000 | v as u32 } else { *p & 0xFFFF | (v as u32) << 16 } & PT_MASK;
    }

    /// BPLCON0 as Agnus sees it: HIRES (bit 15) and BPU (bits 14-12).
    pub fn write_bplcon0(&mut self, v: u16) {
        self.hires = v & 0x8000 != 0;
        self.bpu = (v >> 12 & 7) as u8;
    }
}

impl Component for Bitplanes {
    fn save(&self, w: &mut Writer) {
        for p in self.pt {
            w.u32(p);
        }
        w.u16(self.mod1 as u16);
        w.u16(self.mod2 as u16);
        w.u16(self.ddfstrt);
        w.u16(self.ddfstop);
        w.u16(self.diwstrt);
        w.u16(self.diwstop);
        w.u8(self.bpu);
        w.bool(self.hires);
    }

    fn restore(&mut self, r: &mut Reader) {
        for p in self.pt.iter_mut() {
            *p = r.u32();
        }
        self.mod1 = r.u16() as i16;
        self.mod2 = r.u16() as i16;
        self.ddfstrt = r.u16();
        self.ddfstop = r.u16();
        self.diwstrt = r.u16();
        self.diwstop = r.u16();
        self.bpu = r.u8();
        self.hires = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amiga::timing::CHIP_RAM;

    /// The standard PAL low-res screen: 320 x 256 from $2C81 to $2CC1, `planes` planes.
    fn lores(planes: u8) -> Bitplanes {
        Bitplanes { ddfstrt: 0x38, ddfstop: 0xD0, diwstrt: 0x2C81, diwstop: 0x2CC1, bpu: planes, ..Default::default() }
    }

    /// Every fetch on line `v`: (h, plane).
    fn line(b: &Bitplanes, v: u16) -> Vec<(u16, u8)> {
        (0..227).filter_map(|h| b.fetch_at(v, h).map(|p| (h, p))).collect()
    }

    #[test]
    fn a_standard_lores_screen_fetches_four_planes_in_its_window() {
        let b = lores(4);
        let want: Vec<(u16, u8)> =
            (0..20).flat_map(|k| [(1, 4), (3, 2), (5, 3), (7, 1)].map(|(o, p)| (0x38 + 8 * k + o, p))).collect();
        assert_eq!(line(&b, 0x2C), want);
        assert_eq!(want.len(), 80, "20 words a plane: 320 pixels");
        assert_eq!(line(&b, 0x12B), want, "the window's last line");
        assert_eq!(line(&b, 0x2B), vec![], "above the window");
        assert_eq!(line(&b, 0x12C), vec![], "DIWSTOP's line: $2C with V8 = NOT V7");
    }

    #[test]
    fn six_planes_take_the_even_slots_too() {
        let b = lores(6);
        let got = line(&b, 0x40);
        assert_eq!(got.len(), 120);
        for k in 0..20 {
            assert!(got.contains(&(0x38 + 8 * k + 2, 6)));
            assert!(got.contains(&(0x38 + 8 * k + 6, 5)));
        }
        let five = line(&lores(5), 0x40);
        assert_eq!(five.iter().filter(|f| f.0 % 2 == 0).collect::<Vec<_>>().len(), 20, "plane 5 only");
        assert!(five.iter().all(|f| f.1 != 6));
    }

    #[test]
    fn hires_fetches_four_planes_in_units_of_four() {
        let b = Bitplanes { hires: true, ddfstrt: 0x3C, ddfstop: 0xD4, ..lores(4) };
        let got = line(&b, 0x2C);
        let want: Vec<(u16, u8)> =
            (0..40).flat_map(|k| [(0, 4), (1, 2), (2, 3), (3, 1)].map(|(o, p)| (0x3C + 4 * k + o, p))).collect();
        assert_eq!(got, want);
        assert_eq!(line(&Bitplanes { bpu: 6, ..b }, 0x2C).len(), 160, "no more than 4 planes in high-res");
    }

    #[test]
    fn the_modulos_are_added_after_the_lines_last_fetch() {
        let chip = PagedMem::new(CHIP_RAM);
        let mut b = lores(4);
        b.pt = [0x1000, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000];
        (b.mod1, b.mod2) = (8, -40);
        for h in 0..227 {
            if let Some(n) = b.fetch_at(0x2C, h) {
                b.fetch(&chip, n, h);
            }
        }
        assert_eq!(b.pt, [0x1000 + 48, 0x2000, 0x3000 + 48, 0x4000, 0x5000, 0x6000]);
    }

    #[test]
    fn fetch_reads_the_word_and_pointers_take_their_high_and_low_halves() {
        let mut chip = PagedMem::new(CHIP_RAM);
        crate::amiga::set_be16(&mut chip, 0x1_2340, 0xBEEF);
        let mut b = lores(1);
        b.write_pt(1, false, 0x0001);
        b.write_pt(1, true, 0x2340);
        assert_eq!(b.pt[0], 0x1_2340);
        assert_eq!(b.fetch(&chip, 1, 0x3F), 0xBEEF);
        assert_eq!(b.pt[0], 0x1_2342);
        b.write_bplcon0(0xC200);
        assert_eq!((b.hires, b.bpu), (true, 4));
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut b = lores(5);
        b.pt[3] = 0x7_0000;
        (b.mod1, b.mod2, b.hires) = (-2, 80, true);
        let mut w = Writer::new();
        b.save(&mut w);
        let mut c = Bitplanes::default();
        let mut r = Reader::new(&w.buf);
        c.restore(&mut r);
        assert!(r.done());
        assert_eq!(c, b);
    }
}
