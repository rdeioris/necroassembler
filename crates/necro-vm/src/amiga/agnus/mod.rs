//! Agnus: the beam counters and the DMA slot sequencer. Agnus runs once per colour clock (CCK,
//! two ticks). The beam counts horizontal positions $00-$E2 (227 CCKs a line) and lines 0-312; a
//! long frame has 313 lines. With interlace (BPLCON0's LACE) the frames alternate long and short
//! (312 lines), and LOF (VPOSR bit 15) says which one is running; without it every frame is long.
//! VERTB is requested at the start of line 0, where the copper restarts at COP1LC.
//!
//! Each CCK is one chip-memory slot, with one owner, decided in the HRM's priority order:
//!
//! 1. the fixed slots: memory refresh, disk and audio (Figure 6-9, "DMA time slot allocation");
//! 2. bitplanes, in their fetch window (an early DDFSTRT steals sprite slots: the bitplane wins);
//! 3. sprites, at their fixed slots, on the lines their lists fetch on (`sprites.rs`);
//! 4. the copper, on even CCKs, but $E1 for $E0 (`copper.rs`);
//! 5. the blitter, on any CCK left that one of its channel cycles needs (`blitter.rs`; its idle
//!    cycles pass without the bus, in a CCK nothing else took), except that with DMACON's BLTPRI
//!    clear, once the 68000 has been refused three CCKs in a row by the blitter, the next one it
//!    waits for is its own (HRM, "blitter nasty"; with BLTPRI set the 68000 waits while the
//!    blitter's channel cycles need the bus). The bus counts the refusals (`cpu_refused`), as the
//!    68000 is told to wait;
//! 6. the 68000, on any CCK left, odd or even (the HRM gives it the even ones; ESTIMATE, matches
//!    vAmiga v6.0b2, see `bus.rs`): a free CCK is the 68000's if it uses it, and the bus records
//!    it as `Cpu` when it does (`grant_cpu`).
//!
//! DMACON enables the channels: DMAEN is the master switch, then one bit per channel. It is
//! written the set/clear way (bit 15 set sets the bits given, clear clears them).
//!
//! The `slots` memory records each CCK's owner (`Owner::code`) at `v * 227 + h`: one frame,
//! overwritten frame after frame, for the debugger's DMA map.
//!
//! The beam's phase at power-on: it starts at line 0, h = 0, and the first CCK (ticks 0-1) is
//! h = 1, so at tick t (even) h = (t / 2 + 1) mod 227. The 68000 leaves reset `CPU_START` ticks
//! later. ESTIMATE, matches vAmiga v6.0b2 as far as a program can see: the star blitter_line.s
//! draws takes the 6,546 CCKs it takes in vAmiga, and the copper and the DMA debugger's slots
//! line up with vAmiga's; the beam position the program first reads is 5 CCKs before vAmiga's
//! (see `timing::CPU_START`).

pub mod bitplanes;
pub mod blitter;
pub mod copper;
pub mod sprites;

use super::paula::int;
use super::timing::{
    AUDIO_SLOTS, CCKS_PER_LINE, CHIP_MASK, DISK_SLOTS, LINES_LONG, LINES_SHORT, REFRESH_SLOTS, SLOT_MAP, VBLANK_LINES,
};
use crate::{Component, PagedMem, Reader, Writer};
use bitplanes::Bitplanes;
use blitter::Blitter;
use copper::{CopState, Copper};
use sprites::SpriteDma;

/// DMACON's bits.
pub mod dmacon {
    pub const AUD0EN: u16 = 1 << 0;
    pub const AUD1EN: u16 = 1 << 1;
    pub const AUD2EN: u16 = 1 << 2;
    pub const AUD3EN: u16 = 1 << 3;
    pub const DSKEN: u16 = 1 << 4;
    pub const SPREN: u16 = 1 << 5;
    pub const BLTEN: u16 = 1 << 6;
    pub const COPEN: u16 = 1 << 7;
    pub const BPLEN: u16 = 1 << 8;
    /// The master switch.
    pub const DMAEN: u16 = 1 << 9;
    /// Blitter priority ("blitter nasty").
    pub const BLTPRI: u16 = 1 << 10;
    /// DMACONR only: the blitter is busy.
    pub const BBUSY: u16 = 1 << 14;
    /// DMACONR only: the blitter's result was all zeros.
    pub const BZERO: u16 = 1 << 13;
    /// The bits a DMACON write can change.
    pub const WRITABLE: u16 = 0x07FF;
}

/// A fixed slot (`timing.rs`): what holds the horizontal position, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fixed {
    None,
    Refresh,
    Disk,
    /// A channel, 0-3.
    Audio(u8),
}

/// The fixed slot at each horizontal position, built once from `REFRESH_SLOTS`, `DISK_SLOTS`
/// and `AUDIO_SLOTS`, so that `decide` looks one up instead of scanning the lists every CCK.
const FIXED: [Fixed; CCKS_PER_LINE as usize] = {
    let mut t = [Fixed::None; CCKS_PER_LINE as usize];
    let mut i = 0;
    while i < AUDIO_SLOTS.len() {
        t[AUDIO_SLOTS[i] as usize] = Fixed::Audio(i as u8);
        i += 1;
    }
    let mut i = 0;
    while i < DISK_SLOTS.len() {
        t[DISK_SLOTS[i] as usize] = Fixed::Disk;
        i += 1;
    }
    // refresh comes first in `decide`, so it is written last
    let mut i = 0;
    while i < REFRESH_SLOTS.len() {
        t[REFRESH_SLOTS[i] as usize] = Fixed::Refresh;
        i += 1;
    }
    t
};

/// Who a colour clock's slot went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Free,
    Refresh,
    Disk,
    /// A channel, 0-3.
    Audio(u8),
    /// A sprite, 0-7.
    Sprite(u8),
    /// A plane, 1-6.
    Bitplane(u8),
    Copper,
    Blitter,
    Cpu,
}

impl Owner {
    /// The byte the `slots` memory stores: Free 0, Refresh 1, Disk 2, Audio(0-3) 3-6,
    /// Sprite(0-7) 7-14, Bitplane(1-6) 15-20, Copper 21, Blitter 22, Cpu 23.
    pub fn code(self) -> u8 {
        match self {
            Owner::Free => 0,
            Owner::Refresh => 1,
            Owner::Disk => 2,
            Owner::Audio(n) => 3 + n,
            Owner::Sprite(n) => 7 + n,
            Owner::Bitplane(n) => 14 + n,
            Owner::Copper => 21,
            Owner::Blitter => 22,
            Owner::Cpu => 23,
        }
    }

    /// The owner a `slots` byte stands for (an unknown code is `Free`).
    pub fn from_code(c: u8) -> Owner {
        match c {
            1 => Owner::Refresh,
            2 => Owner::Disk,
            3..=6 => Owner::Audio(c - 3),
            7..=14 => Owner::Sprite(c - 7),
            15..=20 => Owner::Bitplane(c - 14),
            21 => Owner::Copper,
            22 => Owner::Blitter,
            23 => Owner::Cpu,
            _ => Owner::Free,
        }
    }

    /// "refresh", "audio 2", "sprite 5", "bitplane 3", "copper", "CPU"...
    pub fn name(self) -> String {
        match self {
            Owner::Free => "free".into(),
            Owner::Refresh => "refresh".into(),
            Owner::Disk => "disk".into(),
            Owner::Audio(n) => format!("audio {n}"),
            Owner::Sprite(n) => format!("sprite {n}"),
            Owner::Bitplane(n) => format!("bitplane {n}"),
            Owner::Copper => "copper".into(),
            Owner::Blitter => "blitter".into(),
            Owner::Cpu => "CPU".into(),
        }
    }
}

/// A bitplane word fetched for Denise's BPLxDAT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// The plane, 1-6.
    pub plane: u8,
    pub word: u16,
}

/// What a CCK raised, for Paula and the bus (VERTB, COPER, BLIT; a new line; a new frame).
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Events {
    /// INTREQ bits to request.
    pub request: u16,
    /// The beam started a line (CIA-B's TOD).
    pub new_line: bool,
    /// The beam started a frame (CIA-A's TOD).
    pub new_frame: bool,
    /// The blitter's D write in this CCK: its address and value (for write breakpoints).
    pub dma_write: Option<(u32, u16)>,
    /// A bitplane word fetched in this CCK, for Denise.
    pub bpl: Option<Fetched>,
    /// A sprite word fetched in this CCK, for Denise: the sprite, the register (0 POS, 1 CTL,
    /// 2 DATA, 3 DATB) and the word.
    pub spr: Option<(u8, u16, u16)>,
    /// The copper read the first word of an instruction at this address.
    pub copper_fetch: Option<u32>,
    /// The copper's MOVE: the custom register and the value, for the bus to write.
    pub copper_move: Option<(u16, u16)>,
    /// The copper ran an instruction (a MOVE written, a WAIT armed, a SKIP decided; not one a
    /// SKIP skipped) on this CCK, its last: the address of its first word, IR1 and IR2.
    pub copper_done: Option<(u32, u16, u16)>,
}

pub struct Agnus {
    /// The line, 0-312.
    pub v: u16,
    /// The horizontal position in CCKs, $00-$E2.
    pub h: u16,
    /// The running frame is a long one (313 lines).
    pub lof: bool,
    /// Interlace (BPLCON0 bit 2): frames alternate long and short.
    pub lace: bool,
    /// Frames begun since power-on (the debugger's frame number).
    pub frames: u64,
    /// DMACON's writable bits.
    pub dmacon: u16,
    /// This CCK's owner.
    pub owner: Owner,
    /// 227 * 313 bytes: one frame of owners.
    pub slots: PagedMem,
    /// The bitplane registers and pointers.
    pub bpl: Bitplanes,
    /// The sprites' pointers and list states.
    pub spr: SpriteDma,
    pub copper: Copper,
    pub blitter: Blitter,
    /// Even CCKs in a row on which the blitter refused the 68000 the bus (BLTPRI).
    pub cpu_denied: u8,
}

impl Default for Agnus {
    fn default() -> Self {
        Agnus::new()
    }
}

impl Agnus {
    /// At power-on: line 0, position 0, a long frame, no DMA.
    pub fn new() -> Agnus {
        Agnus {
            v: 0,
            h: 0,
            lof: true,
            lace: false,
            frames: 0,
            dmacon: 0,
            owner: Owner::Free,
            slots: PagedMem::new(SLOT_MAP),
            bpl: Bitplanes::default(),
            spr: SpriteDma::default(),
            copper: Copper::new(),
            blitter: Blitter::new(),
            cpu_denied: 0,
        }
    }

    /// Called on the first tick of each CCK: advances the beam, decides the owner, runs the DMA.
    /// `cpu_wants` (the 68000 is waiting for the chip bus) is for the blitter's BLTPRI rule;
    /// `audio` has bit n set while Paula's channel n waits for a word. An audio slot's fetch is
    /// the bus's: the pointer is Paula's (`Paula::audio_word`).
    pub fn cck(&mut self, cpu_wants: bool, audio: u8, chip: &mut PagedMem, events: &mut Events) {
        self.advance(events);
        self.blitter.step();
        self.copper.step(self.v, self.h, self.blitter.busy);
        self.owner = self.decide(cpu_wants, audio);
        self.record();
        match self.owner {
            Owner::Bitplane(plane) => {
                let word = self.bpl.fetch(chip, plane, self.h);
                events.bpl = Some(Fetched { plane, word });
            }
            Owner::Sprite(n) => {
                let second = SpriteDma::slot(self.h).is_some_and(|(_, second)| second);
                let (reg, word) = self.spr.fetch(chip, n, second);
                events.spr = Some((n, reg, word));
            }
            Owner::Copper => {
                let c = &mut self.copper;
                if c.state == CopState::Fetch1 {
                    events.copper_fetch = Some(c.pc);
                }
                let runs = c.state == CopState::Fetch2 && !c.skip;
                events.copper_move = c.cycle(chip, self.v, self.h, self.blitter.busy);
                if runs {
                    events.copper_done = Some((c.pc.wrapping_sub(4) & CHIP_MASK, c.ir1, c.ir2));
                }
            }
            Owner::Blitter => {
                if self.blitter.cycle_with(chip, &mut events.dma_write) {
                    events.request |= int::BLIT;
                }
            }
            _ => {}
        }
        // an idle cycle of a running blit passes without the bus, but only in a CCK no DMA channel
        // took: the 68000 may use it. ESTIMATE, matches vAmiga v6.0b2: refresh, bitplane, sprite,
        // audio and copper slots hold the blitter's idle cycles back too (a D-only blit and the
        // 68000 lose just the 4 refresh CCKs a line, not the 68000's CCKs between them)
        if self.owner == Owner::Free && self.dma(dmacon::BLTEN) && self.blitter.idle() && self.blitter.cycle(chip) {
            events.request |= int::BLIT;
        }
    }

    /// The blitter has this CCK and the 68000 was told to wait for it (the BLTPRI count).
    pub fn cpu_refused(&mut self) {
        self.cpu_denied = self.cpu_denied.saturating_add(1);
    }

    /// The 68000 uses this CCK, which no DMA channel took.
    pub fn grant_cpu(&mut self) {
        self.owner = Owner::Cpu;
        self.record();
    }

    /// Writes this CCK's owner to the slot map, if it changed (a write marks the page dirty).
    fn record(&mut self) {
        // VPOSW and VHPOSW can put the beam past the last line or position until it wraps
        if self.h >= CCKS_PER_LINE {
            return;
        }
        let at = self.v as usize * CCKS_PER_LINE as usize + self.h as usize;
        if at < SLOT_MAP && self.slots.read8(at) != self.owner.code() {
            self.slots.write8(at, self.owner.code());
        }
    }

    /// The beam moves one CCK on.
    fn advance(&mut self, events: &mut Events) {
        self.h += 1;
        if self.h < CCKS_PER_LINE {
            return;
        }
        self.h = 0;
        self.v += 1;
        events.new_line = true;
        let lines = if self.lof { LINES_LONG } else { LINES_SHORT };
        if self.v < lines {
            self.spr.new_line(self.v);
        } else {
            self.v = 0;
            self.lof = !self.lace || !self.lof;
            events.new_frame = true;
            self.frames += 1;
            events.request |= int::VERTB;
            // ESTIMATE: the copper restarts at COP1LC with its first fetch due (Fetch1) from line
            // 0, h 0; unsettled: its first fetches are in the vertical blank, which no reference
            // shows (copper.s's bars land where vAmiga v6.0b2's do)
            self.copper.jump(1);
        }
    }

    /// The owner of the CCK at the beam, in priority order, `Free` if no DMA channel takes it.
    /// `cpu_wants`: the 68000 is waiting for the chip bus, for the blitter's BLTPRI rule;
    /// `audio`: the channels waiting for a word.
    fn decide(&mut self, cpu_wants: bool, audio: u8) -> Owner {
        let h = self.h;
        if !cpu_wants {
            self.cpu_denied = 0;
        }
        // the beam is always on the line here (`advance` wraps it), but VHPOSW is the guest's
        match FIXED.get(h as usize).copied().unwrap_or(Fixed::None) {
            Fixed::Refresh => return Owner::Refresh,
            Fixed::Disk if self.disk_wants() => return Owner::Disk,
            Fixed::Audio(n) if audio >> n & 1 != 0 && self.dma(dmacon::AUD0EN << n) => return Owner::Audio(n),
            _ => {}
        }
        if let Some(n) = self.bitplane_fetch() {
            return Owner::Bitplane(n);
        }
        if let Some(n) = self.sprite_fetch() {
            return Owner::Sprite(n);
        }
        if self.dma(dmacon::COPEN) && self.copper.wants(h) {
            return Owner::Copper;
        }
        if self.dma(dmacon::BLTEN) && self.blitter.wants() {
            // the HRM: with BLTPRI clear, a 68000 refused three CCKs in a row gets the next one.
            // Any CCK: the 68000's bus cycles start on any (matches vAmiga v6.0b2: "C BBBB C"
            // under a copy, the 68000 asking from the second B)
            if cpu_wants && self.dmacon & dmacon::BLTPRI == 0 && self.cpu_denied >= 3 {
                self.cpu_denied = 0;
                return Owner::Free;
            }
            return Owner::Blitter;
        }
        self.cpu_denied = 0;
        Owner::Free
    }

    /// Disk DMA comes with the floppy drive (milestone 2): its slots stay free.
    fn disk_wants(&self) -> bool {
        false
    }

    /// The sprite fetching in this slot.
    fn sprite_fetch(&self) -> Option<u8> {
        if !self.dma(dmacon::SPREN) {
            return None;
        }
        self.spr.fetch_at(self.v, self.h)
    }

    /// The plane fetching in this slot.
    fn bitplane_fetch(&self) -> Option<u8> {
        if !self.dma(dmacon::BPLEN) {
            return None;
        }
        self.bpl.fetch_at(self.v, self.h)
    }

    /// DMAEN and `bit` are both set.
    pub fn dma(&self, bit: u16) -> bool {
        self.dmacon & dmacon::DMAEN != 0 && self.dmacon & bit != 0
    }

    /// A DMACON write: bit 15 set sets the other bits given, clear clears them.
    pub fn write_dmacon(&mut self, v: u16) {
        if v & 0x8000 != 0 {
            self.dmacon |= v & dmacon::WRITABLE;
        } else {
            self.dmacon &= !(v & dmacon::WRITABLE);
        }
    }

    /// DMACONR: DMACON with the blitter's BBUSY and BZERO.
    pub fn dmaconr(&self) -> u16 {
        self.dmacon | (self.blitter.bbusy() as u16) << 14 | (self.blitter.zero as u16) << 13
    }

    /// LOF | Agnus ID 0 (OCS, PAL) | V8.
    pub fn vposr(&self) -> u16 {
        (self.lof as u16) << 15 | self.v >> 8 & 1
    }

    /// V7-0 | H8-1.
    pub fn vhposr(&self) -> u16 {
        (self.v & 0xFF) << 8 | self.h & 0xFF
    }

    /// A VPOSW write: LOF and V8.
    pub fn write_vposw(&mut self, v: u16) {
        self.lof = v & 0x8000 != 0;
        self.v = self.v & 0xFF | (v & 1) << 8;
    }

    /// A VHPOSW write: V7-0 in bits 15-8, H8-1 (the CCK) in bits 7-0.
    pub fn write_vhposw(&mut self, v: u16) {
        self.v = self.v & 0x100 | v >> 8;
        self.h = v & 0xFF;
    }

    /// The kind of the line lane's run for the beam's line: "vblank", "window" inside the
    /// display window's vertical span (DIWSTRT to DIWSTOP), else "line".
    pub fn line_kind(&self) -> &'static str {
        if self.v < VBLANK_LINES {
            "vblank"
        } else if self.bpl.in_window(self.v) {
            "window"
        } else {
            "line"
        }
    }
}

impl Component for Agnus {
    fn save(&self, w: &mut Writer) {
        w.u16(self.v);
        w.u16(self.h);
        w.bool(self.lof);
        w.u64(self.frames);
        w.bool(self.lace);
        w.u16(self.dmacon);
        w.u8(self.owner.code());
        self.bpl.save(w);
        self.spr.save(w);
        self.copper.save(w);
        self.blitter.save(w);
        w.u8(self.cpu_denied);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.v = r.u16();
        self.h = r.u16();
        self.lof = r.bool();
        self.frames = r.u64();
        self.lace = r.bool();
        self.dmacon = r.u16();
        self.owner = Owner::from_code(r.u8());
        self.bpl.restore(r);
        self.spr.restore(r);
        self.copper.restore(r);
        self.blitter.restore(r);
        self.cpu_denied = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amiga::timing::CHIP_RAM;

    #[test]
    fn the_fixed_slot_table_matches_the_slot_lists() {
        for h in 0..CCKS_PER_LINE {
            let want = if REFRESH_SLOTS.contains(&h) {
                Fixed::Refresh
            } else if DISK_SLOTS.contains(&h) {
                Fixed::Disk
            } else if let Some(n) = AUDIO_SLOTS.iter().position(|&s| s == h) {
                Fixed::Audio(n as u8)
            } else {
                Fixed::None
            };
            assert_eq!(FIXED[h as usize], want, "h {h:02X}");
        }
    }

    /// Runs `n` CCKs, gathering what they raised: (VERTB positions, new lines, new frames).
    fn run(a: &mut Agnus, n: usize) -> (Vec<(u16, u16)>, usize, usize) {
        let mut chip = PagedMem::new(CHIP_RAM);
        let (mut vertb, mut lines, mut frames) = (vec![], 0, 0);
        for _ in 0..n {
            let mut e = Events::default();
            a.cck(false, 0, &mut chip, &mut e);
            if e.request & int::VERTB != 0 {
                vertb.push((a.v, a.h));
            }
            lines += e.new_line as usize;
            frames += e.new_frame as usize;
        }
        (vertb, lines, frames)
    }

    #[test]
    fn frames_counts_the_frames_begun_and_is_saved() {
        use crate::amiga::timing::{TICKS_PER_CCK, TICKS_PER_FRAME};
        let mut a = Agnus::new();
        let (_, _, frames) = run(&mut a, (2 * TICKS_PER_FRAME / TICKS_PER_CCK) as usize);
        assert_eq!((frames, a.frames), (2, 2));
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Agnus::new();
        b.restore(&mut Reader::new(&w.buf));
        assert_eq!(b.frames, 2);
    }

    /// Puts the beam so that the next CCK is at `(v, h)`.
    fn before(a: &mut Agnus, v: u16, h: u16) {
        if h == 0 {
            (a.v, a.h) = (v - 1, CCKS_PER_LINE - 1);
        } else {
            (a.v, a.h) = (v, h - 1);
        }
    }

    #[test]
    fn the_beam_comes_round_once_a_frame() {
        let mut a = Agnus::new();
        let (vertb, lines, frames) = run(&mut a, 227 * 313);
        assert_eq!((a.v, a.h), (0, 0));
        assert_eq!(frames, 1);
        assert_eq!(lines, 313);
        assert_eq!(vertb, vec![(0, 0)]);
        assert!(a.lof);
    }

    #[test]
    fn vposr_and_vhposr_give_the_beam() {
        let mut a = Agnus::new();
        (a.v, a.h) = (0x2C, 0x40);
        assert_eq!(a.vhposr(), 0x2C40);
        a.v = 0x105;
        assert_eq!(a.vposr(), 0x8001);
        a.lof = false;
        assert_eq!(a.vposr(), 0x0001);
        a.write_vposw(0x8000);
        assert_eq!((a.v, a.lof), (0x05, true));
    }

    #[test]
    fn interlaced_frames_alternate_long_and_short() {
        let mut a = Agnus::new();
        a.lace = true;
        let mut lengths = vec![];
        let mut lofs = vec![];
        for _ in 0..4 {
            lofs.push(a.lof);
            let n = (1..=227 * 314).find(|_| run(&mut a, 1).2 == 1).unwrap_or(0);
            lengths.push(n / 227);
        }
        assert_eq!(lengths, vec![313, 312, 313, 312]);
        assert_eq!(lofs, vec![true, false, true, false]);
    }

    fn owner_at(a: &mut Agnus, v: u16, h: u16) -> Owner {
        before(a, v, h);
        run(a, 1);
        a.owner
    }

    #[test]
    fn the_fixed_slots_have_their_owners() {
        let mut a = Agnus::new();
        assert_eq!(owner_at(&mut a, 10, 0x01), Owner::Refresh);
        assert_eq!(owner_at(&mut a, 10, 0xE2), Owner::Refresh);
        assert_eq!(owner_at(&mut a, 10, 0x07), Owner::Free);
        a.write_dmacon(0x8000 | dmacon::DMAEN | dmacon::DSKEN);
        assert_eq!(owner_at(&mut a, 10, 0x07), Owner::Free, "no disk DMA in this milestone");
        a.write_dmacon(0x8000 | dmacon::AUD0EN);
        assert_eq!(owner_at(&mut a, 10, 0x0D), Owner::Free, "audio is idle");
        // channels 0 and 2 wait for a word: channel 0 has its DMA on, channel 2 not
        let mut chip = PagedMem::new(CHIP_RAM);
        before(&mut a, 10, 0x0D);
        a.cck(false, 0b0101, &mut chip, &mut Events::default());
        assert_eq!(a.owner, Owner::Audio(0));
        before(&mut a, 10, 0x11);
        a.cck(false, 0b0101, &mut chip, &mut Events::default());
        assert_eq!(a.owner, Owner::Free, "AUD2EN is off");
        a.write_dmacon(0x8000 | dmacon::AUD2EN);
        before(&mut a, 10, 0x11);
        a.cck(false, 0b0101, &mut chip, &mut Events::default());
        assert_eq!(a.owner, Owner::Audio(2));
    }

    #[test]
    fn the_slot_map_holds_each_ccks_owner() {
        let mut a = Agnus::new();
        run(&mut a, 227 * 313);
        for v in [0usize, 44, 312] {
            assert_eq!(a.slots.read8(v * 227 + 1), Owner::Refresh.code());
            assert_eq!(a.slots.read8(v * 227 + 0xE2), Owner::Refresh.code());
            assert_eq!(a.slots.read8(v * 227 + 0x40), Owner::Free.code());
        }
        let mut chip = PagedMem::new(CHIP_RAM);
        before(&mut a, 44, 0x40);
        a.cck(true, 0, &mut chip, &mut Events::default());
        assert_eq!(a.slots.read8(44 * 227 + 0x40), Owner::Free.code(), "free until the 68000 takes it");
    }

    #[test]
    fn a_bitplane_slot_fetches_the_planes_word_for_denise() {
        let mut a = Agnus::new();
        let mut chip = PagedMem::new(CHIP_RAM);
        crate::mem::set_be16(&mut chip, 0x3000, 0x1234);
        a.write_dmacon(0x8000 | dmacon::DMAEN | dmacon::BPLEN);
        (a.bpl.ddfstrt, a.bpl.ddfstop, a.bpl.diwstrt, a.bpl.diwstop) = (0x38, 0xD0, 0x2C81, 0x2CC1);
        a.bpl.bpu = 4;
        a.bpl.pt[0] = 0x3000;
        before(&mut a, 0x2C, 0x3F);
        let mut e = Events::default();
        a.cck(false, 0, &mut chip, &mut e);
        assert_eq!(a.owner, Owner::Bitplane(1));
        assert_eq!(e.bpl, Some(Fetched { plane: 1, word: 0x1234 }));
        assert_eq!(a.bpl.pt[0], 0x3002);
        assert_eq!(a.slots.read8(0x2C * 227 + 0x3F), Owner::Bitplane(1).code());
        let mut e = Events::default();
        a.cck(false, 0, &mut chip, &mut e);
        assert_eq!((a.owner, e.bpl), (Owner::Free, None), "plane 6's slot, with 4 planes");
        a.write_dmacon(dmacon::BPLEN);
        assert_eq!(owner_at(&mut a, 0x2C, 0x3F), Owner::Free, "bitplane DMA off");
    }

    /// Runs from the beam's position to the end of line `v`, gathering each sprite fetch:
    /// (line, CCK, sprite, register, word).
    fn sprite_fetches(a: &mut Agnus, chip: &mut PagedMem, v: u16) -> Vec<(u16, u16, u8, u16, u16)> {
        let mut got = vec![];
        while !(a.v == v && a.h == CCKS_PER_LINE - 1) {
            let mut e = Events::default();
            a.cck(false, 0, chip, &mut e);
            if let Some((n, reg, word)) = e.spr {
                assert_eq!(a.owner, Owner::Sprite(n));
                got.push((a.v, a.h, n, reg, word));
            }
        }
        got
    }

    #[test]
    fn sprite_dma_fetches_control_words_then_data_from_vstart_and_the_next_control_words_at_vstop() {
        use crate::amiga::timing::{SPRITE_FIRST_LINE, SPRITE_SLOT};
        use crate::mem::set_be16;
        let mut a = Agnus::new();
        let mut chip = PagedMem::new(CHIP_RAM);
        // sprite 0: lines $30-$31, then lines $40-$40, then the end
        let list = [0x3050, 0x3200, 0xA001, 0xB001, 0xA002, 0xB002, 0x4060, 0x4100, 0xA003, 0xB003, 0, 0];
        for (k, w) in list.iter().enumerate() {
            set_be16(&mut chip, 0x5000 + 2 * k, *w);
        }
        a.spr.pt[0] = 0x5000;
        a.write_dmacon(0x8000 | dmacon::DMAEN | dmacon::SPREN);
        before(&mut a, SPRITE_FIRST_LINE - 1, 0);
        let got = sprite_fetches(&mut a, &mut chip, 0x42);
        // sprites 1-7 point at $0, two zero words: each fetches them on the first line, and is done
        let others: Vec<_> = got.iter().filter(|g| g.2 != 0).collect();
        assert_eq!(others.len(), 14);
        assert!(others.iter().all(|g| g.0 == SPRITE_FIRST_LINE && g.4 == 0 && g.3 < 2));
        let got: Vec<_> = got.into_iter().filter(|g| g.2 == 0).collect();
        let (s0, s1) = (SPRITE_SLOT, SPRITE_SLOT + 2);
        let first = SPRITE_FIRST_LINE;
        assert_eq!(
            got,
            vec![
                (first, s0, 0, 0, 0x3050),
                (first, s1, 0, 1, 0x3200),
                (0x30, s0, 0, 2, 0xA001),
                (0x30, s1, 0, 3, 0xB001),
                (0x31, s0, 0, 2, 0xA002),
                (0x31, s1, 0, 3, 0xB002),
                (0x32, s0, 0, 0, 0x4060),
                (0x32, s1, 0, 1, 0x4100),
                (0x40, s0, 0, 2, 0xA003),
                (0x40, s1, 0, 3, 0xB003),
                (0x41, s0, 0, 0, 0),
                (0x41, s1, 0, 1, 0),
            ]
        );
        assert_eq!(a.spr.state[0], sprites::SprState::Done);
        assert_eq!(a.spr.pt[0], 0x5000 + 2 * list.len() as u32);
        assert_eq!(a.slots.read8(0x30 * 227 + s1 as usize), Owner::Sprite(0).code());
        assert_eq!(a.slots.read8(0x30 * 227 + s1 as usize + 2), Owner::Free.code(), "sprite 1 is done");
        // the next frame starts the list again from wherever the pointer is
        a.spr.pt[0] = 0x5000;
        let got = sprite_fetches(&mut a, &mut chip, first);
        assert_eq!(
            got.iter().filter(|g| g.2 == 0).map(|g| (g.0, g.1, g.4)).collect::<Vec<_>>(),
            [(first, s0, 0x3050), (first, s1, 0x3200)]
        );
        // sprite 7's slots; no fetches with SPREN clear
        assert_eq!(owner_at(&mut a, first + 1, SPRITE_SLOT + 30), Owner::Free, "sprite 7 waits");
        a.write_dmacon(dmacon::SPREN);
        a.spr.state[0] = sprites::SprState::Control;
        assert_eq!(owner_at(&mut a, 0x50, SPRITE_SLOT), Owner::Free, "sprite DMA off");
    }

    #[test]
    fn an_early_bitplane_fetch_takes_a_sprites_slot() {
        let mut a = Agnus::new();
        a.write_dmacon(0x8000 | dmacon::DMAEN | dmacon::SPREN | dmacon::BPLEN);
        (a.bpl.ddfstrt, a.bpl.ddfstop, a.bpl.diwstrt, a.bpl.diwstop) = (0x28, 0xD0, 0x2C81, 0x2CC1);
        a.bpl.bpu = 1;
        // DDFSTRT $28: plane 1 at $2F, sprite 6's second slot
        a.spr.state[6] = sprites::SprState::Data;
        assert_eq!(owner_at(&mut a, 0x40, 0x2D), Owner::Sprite(6));
        assert_eq!(owner_at(&mut a, 0x40, 0x2F), Owner::Bitplane(1));
    }

    #[test]
    fn the_68000_takes_a_free_even_cck_and_the_slot_map_records_it() {
        let mut a = Agnus::new();
        let mut chip = PagedMem::new(CHIP_RAM);
        before(&mut a, 44, 0x40);
        a.cck(false, 0, &mut chip, &mut Events::default());
        assert_eq!(a.owner, Owner::Free);
        a.grant_cpu();
        assert_eq!(a.owner, Owner::Cpu);
        assert_eq!(a.slots.read8(44 * 227 + 0x40), Owner::Cpu.code());
    }

    #[test]
    fn vhposw_moves_the_beam() {
        let mut a = Agnus::new();
        a.v = 0x105;
        a.write_vhposw(0x2C40);
        assert_eq!((a.v, a.h), (0x12C, 0x40), "V8 stays");
    }

    #[test]
    fn owner_codes_round_trip_and_have_names() {
        let all = [Owner::Free, Owner::Refresh, Owner::Disk]
            .into_iter()
            .chain((0..4).map(Owner::Audio))
            .chain((0..8).map(Owner::Sprite))
            .chain((1..=6).map(Owner::Bitplane))
            .chain([Owner::Copper, Owner::Blitter, Owner::Cpu]);
        for (i, o) in all.enumerate() {
            assert_eq!(o.code() as usize, i);
            assert_eq!(Owner::from_code(i as u8), o);
        }
        assert_eq!(Owner::Bitplane(3).name(), "bitplane 3");
        assert_eq!(Owner::Audio(2).name(), "audio 2");
        assert_eq!(Owner::Sprite(5).name(), "sprite 5");
        assert_eq!(Owner::Cpu.name(), "CPU");
        assert_eq!(Owner::Refresh.name(), "refresh");
    }

    #[test]
    fn dmacon_sets_and_clears_and_dmaconr_reads_it_back() {
        let mut a = Agnus::new();
        a.write_dmacon(0x8200 | 0x0100);
        assert!(a.dma(dmacon::BPLEN));
        assert!(!a.dma(dmacon::COPEN));
        assert_eq!(a.dmaconr(), 0x0300);
        a.write_dmacon(0x0100);
        assert!(!a.dma(dmacon::BPLEN));
        assert_eq!(a.dmaconr(), 0x0200);
        a.write_dmacon(0xFFFF);
        assert_eq!(a.dmaconr() & (dmacon::BBUSY | dmacon::BZERO), 0, "no blit yet");
        a.write_dmacon(0x8000 | dmacon::BPLEN);
        a.write_dmacon(dmacon::DMAEN);
        assert!(!a.dma(dmacon::BPLEN), "DMAEN is the master switch");
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut a = Agnus::new();
        a.lace = true;
        a.write_dmacon(0x8301);
        a.bpl.pt[2] = 0x1234;
        a.bpl.bpu = 3;
        a.copper.lc1 = 0x4000;
        a.spr.pt[4] = 0x6000;
        a.spr.write_ctl(4, 0x2006);
        a.write_dmacon(0x8000 | dmacon::COPEN | dmacon::SPREN);
        run(&mut a, 227 * 313 + 1234);
        a.blitter.start(5 << 6 | 7);
        a.cpu_denied = 2;
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Agnus::new();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!((b.v, b.h, b.lof, b.lace, b.dmacon, b.owner), (a.v, a.h, a.lof, a.lace, a.dmacon, a.owner));
        assert_eq!(b.bpl, a.bpl);
        assert_eq!(b.spr, a.spr);
        assert_eq!(b.copper, a.copper);
        assert_eq!((b.blitter.clone(), b.cpu_denied), (a.blitter.clone(), a.cpu_denied));
    }
}
