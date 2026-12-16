//! The TIA's picture, one colour clock at a time (after Andrew Towers' "Atari 2600 TIA Hardware
//! Notes" and the Stella Programmer's Guide).
//!
//! **The playfield** is 40 bits over the 160 pixels, 4 pixels each: PF0 bits 4-7, PF1 bits 7-0,
//! PF2 bits 0-7 on the left half, then the same again on the right (CTRLPF bit 0 reflects it, PF2
//! bit 7 first). A bit is fetched `PLAYFIELD_LEAD` clocks before it is shown, so a PF write in the
//! middle of the line changes the bits fetched after it.
//!
//! **The movable objects** (two players, two missiles, the ball) have no X register: each has a
//! position counter of 160 counts clocked with the picture (the motion clock, off during HBLANK).
//! A reset (RESPx, RESMx, RESBL) zeroes it where the beam is, and the object is drawn where its
//! count decodes a start: the main copy one wrap of the counter later (so on the next line, at the
//! reset's pixel plus the start delay), the NUSIZ copies on the way (so on the reset's line too),
//! the ball at once. `Object::count` is the counter's value at the start of a clock, `armed` that
//! it has wrapped since the reset (the main copy's start decode).
//!
//! **HMOVE** sends extra clocks to the counters during HBLANK, each moving its object a pixel to
//! the left, and holds HBLANK 8 clocks longer, which moves everything 8 pixels to the right (see
//! `timing::HMOVE_FIRST_COMPARE`).

use super::super::timing::*;
use crate::{Reader, Writer};

/// The objects' indices.
pub const P0: usize = 0;
pub const P1: usize = 1;
pub const M0: usize = 2;
pub const M1: usize = 3;
pub const BL: usize = 4;

/// A movable object's position counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Object {
    /// The count at the start of this clock, 0-159.
    pub count: u8,
    /// The counter has wrapped since the reset: the main copy's start is decoded.
    pub armed: bool,
    /// HMOVE's "more motion" latch.
    pub moving: bool,
}

impl Object {
    /// A reset taking effect now; `motion` says whether the motion clock runs (outside HBLANK).
    pub fn reset(&mut self, motion: bool, ball: bool) {
        self.count = if motion { 0 } else { HBLANK_RESET_LEAD };
        self.armed = ball;
    }

    /// One clock of the counter.
    pub fn clock(&mut self) {
        self.count += 1;
        if self.count == WIDTH as u8 {
            self.count = 0;
            self.armed = true;
        }
    }

    pub fn save(&self, w: &mut Writer) {
        w.u8(self.count);
        w.bool(self.armed);
        w.bool(self.moving);
    }

    pub fn restore(&mut self, r: &mut Reader) {
        self.count = r.u8();
        self.armed = r.bool();
        self.moving = r.bool();
    }
}

/// A player's NUSIZ mode (bits 2-0): its copies' offsets from the main copy, and its width scale.
pub fn player_mode(nusiz: u8) -> (&'static [u8], u8) {
    match nusiz & 7 {
        0 => (&[], 1),
        1 => (&[COPY_CLOSE], 1),
        2 => (&[COPY_MEDIUM], 1),
        3 => (&[COPY_CLOSE, COPY_MEDIUM], 1),
        4 => (&[COPY_FAR], 1),
        5 => (&[], 2),
        6 => (&[COPY_MEDIUM, COPY_FAR], 1),
        _ => (&[], 4),
    }
}

/// Which pixel of its graphic (0-7, left to right before REFP) a player draws on this clock.
pub fn player_pixel(o: &Object, nusiz: u8) -> Option<u8> {
    let (copies, scale) = player_mode(nusiz);
    if scale > 1 {
        let start = PLAYER_DELAY + WIDE_PLAYER_EXTRA;
        return (o.armed && o.count >= start && o.count < start + 8 * scale).then(|| (o.count - start) / scale);
    }
    if o.armed && (PLAYER_DELAY..PLAYER_DELAY + 8).contains(&o.count) {
        return Some(o.count - PLAYER_DELAY);
    }
    copies.iter().map(|c| PLAYER_DELAY + c).find(|s| (*s..s + 8).contains(&o.count)).map(|s| o.count - s)
}

/// The player's graphic bit for `pixel`: bit 7 first, bit 0 first with REFP.
pub fn player_bit(grp: u8, refp: bool, pixel: u8) -> bool {
    let bit = if refp { pixel } else { 7 - pixel };
    (grp >> bit) & 1 != 0
}

/// A missile is drawn on this clock (its copies follow its player's NUSIZ, not its width scale);
/// its width is NUSIZ bits 5-4: 1, 2, 4 or 8 pixels.
pub fn missile_on(o: &Object, nusiz: u8) -> bool {
    let w = 1 << ((nusiz >> 4) & 3);
    let (copies, scale) = player_mode(nusiz);
    let within = |s: u8| (s..s + w).contains(&o.count);
    (o.armed && within(MISSILE_DELAY)) || (scale == 1 && copies.iter().any(|c| within(MISSILE_DELAY + c)))
}

/// The ball is drawn on this clock; its width is CTRLPF bits 5-4.
pub fn ball_on(o: &Object, ctrlpf: u8) -> bool {
    let w = 1 << ((ctrlpf >> 4) & 3);
    o.armed && (BALL_DELAY..BALL_DELAY + w).contains(&o.count)
}

/// Playfield bit `n` (0-39) from PF0-PF2, CTRLPF bit 0 reflecting the right half.
pub fn playfield_bit(pf: [u8; 3], reflect: bool, n: usize) -> bool {
    let mut j = n % 20;
    if n >= 20 && reflect {
        j = 19 - j;
    }
    match j {
        0..=3 => (pf[0] >> (4 + j)) & 1 != 0,
        4..=11 => (pf[1] >> (11 - j)) & 1 != 0,
        _ => (pf[2] >> (j - 12)) & 1 != 0,
    }
}

/// What the objects put on a pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pixel {
    pub pf: bool,
    pub bl: bool,
    pub p0: bool,
    pub p1: bool,
    pub m0: bool,
    pub m1: bool,
}

impl Pixel {
    /// The collisions this pixel latches, in the read registers' layout: register n's bits 7 and 6
    /// (CXM0P, CXM1P, CXP0FB, CXP1FB, CXM0FB, CXM1FB, CXBLPF, CXPPMM).
    pub fn collisions(&self) -> [u8; 8] {
        let b = |x: bool, y: bool, bit: u8| ((x && y) as u8) << bit;
        let p = *self;
        [
            b(p.m0, p.p1, 7) | b(p.m0, p.p0, 6),
            b(p.m1, p.p0, 7) | b(p.m1, p.p1, 6),
            b(p.p0, p.pf, 7) | b(p.p0, p.bl, 6),
            b(p.p1, p.pf, 7) | b(p.p1, p.bl, 6),
            b(p.m0, p.pf, 7) | b(p.m0, p.bl, 6),
            b(p.m1, p.pf, 7) | b(p.m1, p.bl, 6),
            b(p.bl, p.pf, 7),
            b(p.p0, p.p1, 7) | b(p.m0, p.m1, 6),
        ]
    }

    /// The colour the pixel takes at `x`: players and missiles over the playfield and the ball,
    /// unless CTRLPF bit 2 (priority) puts those on top; in score mode (CTRLPF bit 1) the
    /// playfield takes COLUP0 on the left half and COLUP1 on the right. ESTIMATE: the Stella guide
    /// doesn't say what score mode does with priority set; here priority wins and the playfield
    /// keeps COLUPF, and the ball keeps COLUPF in score mode.
    pub fn colour(&self, x: usize, ctrlpf: u8, colup: [u8; 2], colupf: u8, colubk: u8) -> u8 {
        let priority = ctrlpf & 4 != 0;
        let score = ctrlpf & 2 != 0 && !priority;
        let field = if self.pf {
            Some(if score { colup[(x >= WIDTH / 2) as usize] } else { colupf })
        } else if self.bl {
            Some(colupf)
        } else {
            None
        };
        let players = if self.p0 || self.m0 {
            Some(colup[0])
        } else if self.p1 || self.m1 {
            Some(colup[1])
        } else {
            None
        };
        let c = if priority { field.or(players) } else { players.or(field) };
        c.unwrap_or(colubk) & 0xFE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixels (0-159 of a line, counting from a reset with the motion clock on at pixel
    /// `at`) where the object draws, on the reset's line and on the next.
    fn drawn(at: usize, on: impl Fn(&Object) -> bool) -> (Vec<usize>, Vec<usize>) {
        let mut o = Object::default();
        o.reset(true, false);
        let (mut this, mut next) = (vec![], vec![]);
        for i in 0..2 * WIDTH - at {
            let x = at + i;
            if on(&o) {
                if x < WIDTH {
                    this.push(x)
                } else {
                    next.push(x - WIDTH)
                }
            }
            o.clock();
        }
        (this, next)
    }

    #[test]
    fn a_player_starts_5_pixels_after_its_reset_and_its_copies_on_the_same_line() {
        // Towers' table: a reset on pixel 1 draws the main copy at 6, the close copy at 22
        let (this, next) = drawn(1, |o| player_pixel(o, 1).is_some());
        assert_eq!(this, (22..30).collect::<Vec<_>>());
        let mut want: Vec<usize> = (6..14).collect();
        want.extend(22..30);
        assert_eq!(next, want);
        // three medium copies: 38 and 70 too
        let (this, _) = drawn(1, |o| player_pixel(o, 6).is_some());
        assert_eq!(this.first(), Some(&38));
        assert_eq!(this.iter().filter(|&&x| x >= 70).count(), 8);
        // a double-width player: 16 pixels, one later
        let (_, next) = drawn(1, |o| player_pixel(o, 5).is_some());
        assert_eq!(next, (7..23).collect::<Vec<_>>());
    }

    #[test]
    fn a_missile_starts_4_pixels_after_its_reset_and_the_ball_at_once() {
        let (this, next) = drawn(10, |o| missile_on(o, 0x20));
        assert!(this.is_empty());
        assert_eq!(next, [14, 15, 16, 17]);
        let mut o = Object::default();
        o.reset(true, true);
        let mut at = vec![];
        for x in 10..30 {
            if ball_on(&o, 0x10) {
                at.push(x);
            }
            o.clock();
        }
        assert_eq!(at, [14, 15]);
    }

    #[test]
    fn the_playfield_bits_and_reflection() {
        let pf = [0x10, 0x80, 0x01];
        let on: Vec<usize> = (0..40).filter(|&n| playfield_bit(pf, false, n)).collect();
        assert_eq!(on, [0, 4, 12, 20, 24, 32]);
        let on: Vec<usize> = (0..40).filter(|&n| playfield_bit(pf, true, n)).collect();
        assert_eq!(on, [0, 4, 12, 27, 35, 39]);
    }

    #[test]
    fn priorities_and_score_mode() {
        let p = Pixel { pf: true, p0: true, ..Pixel::default() };
        assert_eq!(p.colour(0, 0, [0x10, 0x20], 0x30, 0x40), 0x10);
        assert_eq!(p.colour(0, 4, [0x10, 0x20], 0x30, 0x40), 0x30);
        let pf = Pixel { pf: true, ..Pixel::default() };
        assert_eq!(pf.colour(100, 2, [0x10, 0x20], 0x30, 0x41), 0x20);
        assert_eq!(Pixel::default().colour(0, 0, [0; 2], 0, 0x41), 0x40);
        let c = Pixel { p0: true, m0: true, pf: true, bl: true, p1: true, m1: true }.collisions();
        assert_eq!(c, [0xC0, 0xC0, 0xC0, 0xC0, 0xC0, 0xC0, 0x80, 0xC0]);
    }
}
