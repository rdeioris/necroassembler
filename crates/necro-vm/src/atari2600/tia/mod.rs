//! The TIA (after the Stella Programmer's Guide and Andrew Towers' "Atari 2600 TIA Hardware
//! Notes"): the picture, the collisions, the fire buttons and WSYNC; the sound is `audio.rs`. It
//! counts colour clocks, three per CPU cycle, 228 a line (`timing`).
//!
//! **The line.** The horizontal sync counter's 57 counts of 4 clocks make the line; here the clock
//! is counted directly (`hclock`, 0-227). HBLANK covers clocks 0-67 (0-75 after an HMOVE), pixels
//! 0-159 are clocks 68-227. The picture is drawn as the beam goes (`video.rs`).
//!
//! **Writes** (A0-A5) take effect `WRITE_DELAY` clocks after their CPU cycle starts; reads
//! (A0-A3) give the collision latches and the input ports in bits 7-6, the rest being the data
//! bus's last value (the bus fills it in).
//!
//! **WSYNC** holds RDY low from the write until the line ends (the counter wraps to 0): the CPU's
//! next read waits, so the instruction after STA WSYNC starts on the next line's first cycle.
//!
//! **The frame.** VSYNC's bit 1 going from 1 to 0 ends a frame: the next lines are the new frame's
//! rows from 0, the line VSYNC went off on being row 0. The frame buffer is 160 × 312 colour bytes
//! (`palette.rs` turns them into RGB); a pixel in VBLANK or HBLANK is 0, black, and rows past the
//! frame's last line are cleared to black when it ends.

pub mod audio;
pub mod video;

use self::audio::Audio;

use self::video::{Object, Pixel, BL, M0, P0, P1};
use super::input::Input;
use super::timing::*;
use crate::{Component, PagedMem, Reader, Writer};

/// The chip.
#[derive(Clone)]
pub struct Tia {
    /// The colour clock in the line, 0-227.
    pub hclock: u8,
    /// The line in the frame (row of the frame buffer), from VSYNC's end.
    pub line: u16,
    /// Frames ended (VSYNC turned off) since power-on.
    pub frame_count: u64,
    /// 160 × 312 colour bytes.
    pub frame: PagedMem,
    /// HBLANK is on.
    pub hblank: bool,
    /// The clock HBLANK ends on in this line (68 or, after an HMOVE, 76).
    pub hblank_end: u8,
    /// HMOVE's latch: the next HBLANK end decoded is the late one. Cleared on clock
    /// `HMOVE_LATCH_CLEAR`, near the line's end.
    pub hmove_latch: bool,
    /// The clocks since an HMOVE took effect, while its compares run.
    pub hmove_clock: Option<u8>,
    /// WSYNC holds RDY low.
    pub wsync: bool,
    /// The write register file, by address (A0-A5): $00-$2C, the strobes' values too.
    pub regs: [u8; 0x40],
    /// The players' graphics registers, new and old (VDELP), and the ball's enable (VDELBL).
    pub grp_new: [u8; 2],
    pub grp_old: [u8; 2],
    pub enabl_new: bool,
    pub enabl_old: bool,
    /// The five position counters: P0, P1, M0, M1, BL.
    pub objects: [Object; 5],
    /// The playfield bit being shown and the next one, fetched ahead.
    pub pf_bit: bool,
    pub pf_next: bool,
    /// The collision latches, as read (bits 7 and 6 of CXM0P ... CXPPMM).
    pub collisions: [u8; 8],
    /// INPT4/INPT5's latches (VBLANK bit 6): false once the button was pressed.
    pub fire_latch: [bool; 2],
    /// A write waiting for its clock (`WRITE_DELAY`): the register and the value.
    pub pending: Option<(u8, u8)>,
    /// The two sound channels.
    pub audio: Audio,
    /// The sample the last CPU cycle finished (`Bus::after_cpu`); taken in the same cycle, so not
    /// saved.
    pub sample: Option<(i16, i16)>,
}

/// Register addresses.
pub mod reg {
    pub const VSYNC: u8 = 0x00;
    pub const VBLANK: u8 = 0x01;
    pub const WSYNC: u8 = 0x02;
    pub const RSYNC: u8 = 0x03;
    pub const NUSIZ0: u8 = 0x04;
    pub const NUSIZ1: u8 = 0x05;
    pub const COLUP0: u8 = 0x06;
    pub const COLUP1: u8 = 0x07;
    pub const COLUPF: u8 = 0x08;
    pub const COLUBK: u8 = 0x09;
    pub const CTRLPF: u8 = 0x0A;
    pub const REFP0: u8 = 0x0B;
    pub const REFP1: u8 = 0x0C;
    pub const PF0: u8 = 0x0D;
    pub const PF1: u8 = 0x0E;
    pub const PF2: u8 = 0x0F;
    pub const RESP0: u8 = 0x10;
    pub const RESBL: u8 = 0x14;
    pub const GRP0: u8 = 0x1B;
    pub const GRP1: u8 = 0x1C;
    pub const ENAM0: u8 = 0x1D;
    pub const ENABL: u8 = 0x1F;
    pub const HMP0: u8 = 0x20;
    pub const HMBL: u8 = 0x24;
    pub const VDELP0: u8 = 0x25;
    pub const VDELBL: u8 = 0x27;
    pub const RESMP0: u8 = 0x28;
    pub const HMOVE: u8 = 0x2A;
    pub const HMCLR: u8 = 0x2B;
    pub const CXCLR: u8 = 0x2C;
}

impl Default for Tia {
    fn default() -> Tia {
        Tia::new()
    }
}

impl Tia {
    /// At power-on: every register 0, the beam at the start of a line, of frame row 0.
    pub fn new() -> Tia {
        Tia {
            hclock: 0,
            line: 0,
            frame_count: 0,
            frame: PagedMem::new(WIDTH * LINES_MAX),
            hblank: true,
            hblank_end: HBLANK_CLOCKS,
            hmove_latch: false,
            hmove_clock: None,
            wsync: false,
            regs: [0; 0x40],
            grp_new: [0; 2],
            grp_old: [0; 2],
            enabl_new: false,
            enabl_old: false,
            objects: [Object::default(); 5],
            pf_bit: false,
            pf_next: false,
            collisions: [0; 8],
            fire_latch: [true; 2],
            pending: None,
            audio: Audio::default(),
            sample: None,
        }
    }

    /// The CPU's write of `v` to register `a` (A0-A5): WSYNC at once, the rest after
    /// `WRITE_DELAY` clocks (`step` applies it).
    pub fn write(&mut self, a: u8, v: u8) {
        let a = a & 0x3F;
        if a == reg::WSYNC {
            self.wsync = true;
        }
        self.pending = Some((a, v));
    }

    /// Bits 7-6 of read register `a` (A0-A3): the collision latches, INPT0-3 (no paddles: 0),
    /// INPT4-5 (the fire buttons, 0 while pressed or latched).
    pub fn read(&self, a: u8, input: &Input) -> u8 {
        match a & 0x0F {
            a @ 0..=7 => self.collisions[a as usize],
            a @ 0x0C..=0x0D => {
                let n = (a - 0x0C) as usize;
                let latched = self.regs[reg::VBLANK as usize] & 0x40 != 0 && !self.fire_latch[n];
                if input.fire(n) || latched {
                    0
                } else {
                    0x80
                }
            }
            _ => 0,
        }
    }

    /// The TIA's share of a CPU cycle: its colour clocks, the write the CPU made (if any) taking
    /// effect after `WRITE_DELAY` of them.
    pub fn step(&mut self, input: &Input) {
        for n in 0..CLOCKS_PER_CPU {
            if n == WRITE_DELAY {
                self.apply_pending();
            }
            self.clock();
        }
        if WRITE_DELAY >= CLOCKS_PER_CPU {
            self.apply_pending();
        }
        if self.regs[reg::VBLANK as usize] & 0x40 != 0 {
            for n in 0..2 {
                if input.fire(n) {
                    self.fire_latch[n] = false;
                }
            }
        }
    }

    fn apply_pending(&mut self) {
        if let Some((a, v)) = self.pending.take() {
            self.apply(a, v);
        }
    }

    /// The motion clock runs: the objects' counters count with the picture.
    fn motion(&self) -> bool {
        !self.hblank
    }

    /// A write taking effect.
    fn apply(&mut self, a: u8, v: u8) {
        let old = self.regs[a as usize];
        self.regs[a as usize] = v;
        let motion = self.motion();
        match a {
            reg::VSYNC => {
                if old & 2 != 0 && v & 2 == 0 {
                    self.end_frame();
                }
            }
            reg::VBLANK => {
                if v & 0x40 == 0 {
                    self.fire_latch = [true; 2];
                }
            }
            reg::RSYNC => {
                // ESTIMATE: Towers says the horizontal sync counter resets a full H@1-H@2 cycle, 4
                // clocks, after the strobe. Not followed: 4 clocks isn't a whole CPU cycle, so from
                // then on every line would start inside a CPU cycle, and every program that clears
                // the TIA with the usual loop (which strobes RSYNC) would put its objects a pixel or
                // two from where MAME puts them; MAME's objects match this
                // (tests/vm/atari2600/rsync.s). Here the line ends where the write takes effect,
                // between two CPU cycles, so the CPU stays aligned with the line. A WSYNC then waits
                // for the restarted line's end (Towers: RDY comes back at the next HBLANK), where
                // MAME releases it at its fixed line's end.
                self.end_line();
            }
            0x10..=0x14 => {
                let o = (a - reg::RESP0) as usize;
                self.objects[o].reset(motion, o == BL);
            }
            reg::GRP0 => {
                self.grp_new[0] = v;
                self.grp_old[1] = self.grp_new[1];
            }
            reg::GRP1 => {
                self.grp_new[1] = v;
                self.grp_old[0] = self.grp_new[0];
                self.enabl_old = self.enabl_new;
            }
            reg::ENABL => self.enabl_new = v & 2 != 0,
            reg::HMOVE => {
                self.hmove_latch = true;
                self.hmove_clock = Some(0);
                for o in &mut self.objects {
                    o.moving = true;
                }
            }
            reg::HMCLR => {
                for r in reg::HMP0..=reg::HMBL {
                    self.regs[r as usize] = 0;
                }
            }
            reg::CXCLR => self.collisions = [0; 8],
            _ => {}
        }
    }

    /// VSYNC went off: rows past the frame's last line go black, and the new frame starts.
    fn end_frame(&mut self) {
        let from = (self.line as usize + 1).min(LINES_MAX) * WIDTH;
        let black = vec![0; LINES_MAX * WIDTH - from];
        self.frame.write_slice(from, &black);
        self.frame_count += 1;
        self.line = 0;
    }

    /// HMOVE's extra clocks on this clock: each object whose latch is still set gets one every 4
    /// clocks. The latches clear only when the ripple counter matches their HMxx value
    /// (`timing::HMOVE_COMPARES`): one whose HMxx changed to a value the counter has already passed
    /// stays set after the counter stops, on the following lines too, until the next HMOVE.
    fn hmove_pulses(&mut self) -> [bool; 5] {
        let mut pulse = [false; 5];
        let Some(t) = self.hmove_clock else { return pulse };
        let mut next = t + 1;
        if t >= HMOVE_FIRST_COMPARE && (t - HMOVE_FIRST_COMPARE).is_multiple_of(HMOVE_COMPARE_EVERY) {
            let i = (t - HMOVE_FIRST_COMPARE) / HMOVE_COMPARE_EVERY;
            for (o, p) in pulse.iter_mut().enumerate() {
                let obj = &mut self.objects[o];
                if i < HMOVE_COMPARES {
                    // the comparator matches the value with D7 inverted, counting 15 - (value ^ 8)
                    let target = (self.regs[(reg::HMP0 as usize) + o] >> 4) ^ 7;
                    if obj.moving && 15 - i == target {
                        obj.moving = false;
                    }
                }
                *p = obj.moving;
            }
            if !pulse.contains(&true) {
                self.hmove_clock = None;
                return pulse;
            }
            if i >= HMOVE_COMPARES {
                // the counter has stopped: stay on its last state, a pulse every 4 clocks
                next = t + 1 - HMOVE_COMPARE_EVERY;
            }
        }
        self.hmove_clock = Some(next);
        pulse
    }

    /// One colour clock.
    fn clock(&mut self) {
        let c = self.hclock;
        if c == 0 {
            self.hblank = true;
        }
        if c == HMOVE_LATCH_CLEAR {
            self.hmove_latch = false;
        }
        if c == HBLANK_DECODE {
            self.hblank_end = if self.hmove_latch { HMOVE_HBLANK_CLOCKS } else { HBLANK_CLOCKS };
        }
        if c == self.hblank_end {
            self.hblank = false;
        }
        // the playfield's fetch, PLAYFIELD_LEAD clocks ahead of its pixels
        if c >= HBLANK_CLOCKS - PLAYFIELD_LEAD && (c - (HBLANK_CLOCKS - PLAYFIELD_LEAD)).is_multiple_of(4) {
            if c >= HBLANK_CLOCKS {
                self.pf_bit = self.pf_next;
            }
            let n = (c - (HBLANK_CLOCKS - PLAYFIELD_LEAD)) as usize / 4;
            if n < 40 {
                let r = &self.regs;
                let pf = [r[reg::PF0 as usize], r[reg::PF1 as usize], r[reg::PF2 as usize]];
                self.pf_next = video::playfield_bit(pf, r[reg::CTRLPF as usize] & 1 != 0, n);
            }
        }
        if AUDIO_CLOCKS.contains(&c) {
            self.audio.clock(&self.regs);
        }
        let pulses = self.hmove_pulses();
        let motion = self.motion();
        if c >= HBLANK_CLOCKS {
            self.pixel((c - HBLANK_CLOCKS) as usize, motion);
        }
        for (o, pulse) in pulses.into_iter().enumerate() {
            // ESTIMATE (timing::HMOVE_VISIBLE_PULSES_LOST): a pulse while the motion clock runs is lost
            if motion || pulse {
                self.objects[o].clock();
            }
        }
        if motion {
            self.lock_missiles();
        }
        self.hclock += 1;
        if self.hclock == CLOCKS_PER_LINE {
            self.end_line();
        }
    }

    /// The horizontal sync counter wraps (or RSYNC resets it): a new line, HBLANK, and WSYNC's
    /// hold ends.
    fn end_line(&mut self) {
        self.hclock = 0;
        self.hblank = true;
        self.line = self.line.saturating_add(1);
        self.wsync = false;
    }

    /// RESMPx: a missile locked to its player is reset at the player's centre
    /// (`RESMP_CENTRE`) on every line.
    fn lock_missiles(&mut self) {
        for p in [P0, P1] {
            if self.regs[(reg::RESMP0 as usize) + p] & 2 == 0 {
                continue;
            }
            let nusiz = self.regs[(reg::NUSIZ0 as usize) + p];
            let (_, scale) = video::player_mode(nusiz);
            let start = PLAYER_DELAY + if scale > 1 { WIDE_PLAYER_EXTRA } else { 0 };
            let o = &self.objects[p];
            // the player's main copy is on its first pixel on the clock just counted
            if o.armed && o.count == start + 1 {
                // the missile's count, one clock on, such that its start comes RESMP_CENTRE
                // pixels on from that first pixel
                let m = &mut self.objects[M0 + p];
                let back = RESMP_CENTRE[scale.trailing_zeros() as usize] as i32 - MISSILE_DELAY as i32 - 1;
                m.count = (-back).rem_euclid(WIDTH as i32) as u8;
                m.armed = true;
            }
        }
    }

    /// The pixel at x, drawn on this clock (before the objects' counters count it).
    fn pixel(&mut self, x: usize, motion: bool) {
        let row = self.line as usize;
        // ESTIMATE (MAME 0.276, the only reference; no document says): with VBLANK on no collision
        // latches. Towers and the Stella guide say only that VBLANK blanks the picture.
        let vblank = self.regs[reg::VBLANK as usize] & 2 != 0;
        if !motion {
            // the late HBLANK after an HMOVE (the comb): black. ESTIMATE (MAME 0.276, the only
            // reference): a player under the comb still latches its collisions, where it would be
            // without the comb. Here its counter stands still there (Towers: the motion clock is
            // off), so it is drawn from the count it would have, the comb's remaining clocks back
            // (`comb_player`); the playfield, fetched all along, is there too. The missiles and
            // the ball aren't (MAME not measured for them).
            if !vblank {
                let back = (self.hblank_end - HBLANK_CLOCKS) as usize - x;
                let players = [P0, P1].map(|p| self.comb_player(p, back));
                let px = self.objects_pixel(players, false);
                for (latch, c) in self.collisions.iter_mut().zip(px.collisions()) {
                    *latch |= c;
                }
            }
            if row < LINES_MAX {
                self.frame.write8(row * WIDTH + x, 0);
            }
            return;
        }
        let px = self.objects_pixel([self.objects[P0], self.objects[P1]], true);
        if !vblank {
            for (latch, c) in self.collisions.iter_mut().zip(px.collisions()) {
                *latch |= c;
            }
        }
        if row < LINES_MAX {
            let r = &self.regs;
            let colour = if vblank {
                0
            } else {
                let colup = [r[reg::COLUP0 as usize], r[reg::COLUP1 as usize]];
                px.colour(x, r[reg::CTRLPF as usize], colup, r[reg::COLUPF as usize], r[reg::COLUBK as usize])
            };
            self.frame.write8(row * WIDTH + x, colour);
        }
    }

    /// Player `p`'s counter as it would be without the comb, `back` clocks before its count now.
    fn comb_player(&self, p: usize, back: usize) -> Object {
        let o = self.objects[p];
        let count = (o.count as usize + WIDTH - back) % WIDTH;
        Object { count: count as u8, ..o }
    }

    /// What the objects put on this clock's pixel: the playfield, the players from the counters
    /// `players`, and, when `others`, the missiles and the ball.
    fn objects_pixel(&self, players: [Object; 2], others: bool) -> Pixel {
        let r = &self.regs;
        let nusiz = [r[reg::NUSIZ0 as usize], r[reg::NUSIZ1 as usize]];
        let mut px = Pixel { pf: self.pf_bit, ..Pixel::default() };
        for p in [P0, P1] {
            let grp = if r[(reg::VDELP0 as usize) + p] & 1 != 0 { self.grp_old[p] } else { self.grp_new[p] };
            let refp = r[(reg::REFP0 as usize) + p] & 8 != 0;
            let on = video::player_pixel(&players[p], nusiz[p]).is_some_and(|i| video::player_bit(grp, refp, i));
            let m = others
                && r[(reg::ENAM0 as usize) + p] & 2 != 0
                && r[(reg::RESMP0 as usize) + p] & 2 == 0
                && video::missile_on(&self.objects[M0 + p], nusiz[p]);
            if p == P0 {
                (px.p0, px.m0) = (on, m);
            } else {
                (px.p1, px.m1) = (on, m);
            }
        }
        let enabl = if r[reg::VDELBL as usize] & 1 != 0 { self.enabl_old } else { self.enabl_new };
        px.bl = others && enabl && video::ball_on(&self.objects[BL], r[reg::CTRLPF as usize]);
        px
    }

    /// The frame buffer, the TIA's only memory that changes.
    pub fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.frame]
    }

    /// The frame buffer, for restoring a snapshot.
    pub fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.frame]
    }
}

impl Component for Tia {
    fn save(&self, w: &mut Writer) {
        w.u8(self.hclock);
        w.u16(self.line);
        w.u64(self.frame_count);
        w.bool(self.hblank);
        w.u8(self.hblank_end);
        w.bool(self.hmove_latch);
        w.opt_u32(self.hmove_clock.map(u32::from));
        w.bool(self.wsync);
        w.bytes(&self.regs);
        w.bytes(&self.grp_new);
        w.bytes(&self.grp_old);
        w.bool(self.enabl_new);
        w.bool(self.enabl_old);
        for o in &self.objects {
            o.save(w);
        }
        w.bool(self.pf_bit);
        w.bool(self.pf_next);
        w.bytes(&self.collisions);
        w.bool(self.fire_latch[0]);
        w.bool(self.fire_latch[1]);
        w.bool(self.pending.is_some());
        let (a, v) = self.pending.unwrap_or_default();
        w.u8(a);
        w.u8(v);
        self.audio.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.hclock = r.u8();
        self.line = r.u16();
        self.frame_count = r.u64();
        self.hblank = r.bool();
        self.hblank_end = r.u8();
        self.hmove_latch = r.bool();
        self.hmove_clock = r.opt_u32().map(|t| t as u8);
        self.wsync = r.bool();
        self.regs.copy_from_slice(r.bytes());
        self.grp_new.copy_from_slice(r.bytes());
        self.grp_old.copy_from_slice(r.bytes());
        self.enabl_new = r.bool();
        self.enabl_old = r.bool();
        for o in &mut self.objects {
            o.restore(r);
        }
        self.pf_bit = r.bool();
        self.pf_next = r.bool();
        self.collisions.copy_from_slice(r.bytes());
        self.fire_latch = [r.bool(), r.bool()];
        let some = r.bool();
        let (a, v) = (r.u8(), r.u8());
        self.pending = some.then_some((a, v));
        self.audio.restore(r);
        self.sample = None;
    }
}
