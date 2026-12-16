//! Paula's interrupt controller. Fourteen sources set bits in INTREQ; INTENA enables them, and
//! INTEN (bit 14) is the master switch. The 68000's three IPL lines carry the highest level of
//! any source that is requested and enabled:
//!
//! - level 1: TBE, DSKBLK, SOFT
//! - level 2: PORTS (CIA-A's /IRQ)
//! - level 3: COPER, VERTB, BLIT
//! - level 4: AUD0-AUD3
//! - level 5: RBF, DSKSYN
//! - level 6: EXTER (CIA-B's /IRQ)
//!
//! INTENA and INTREQ are written with the set/clear convention: bit 15 set sets the other bits
//! given, bit 15 clear clears them. The CIAs' lines are level-triggered: while one is low, its
//! INTREQ bit is set again on every tick, so clearing it in INTREQ does not stick until the CIA
//! has been serviced. The level reaches the 68000 `IPL_DELAY` ticks after it changes.
//!
//! Paula's four audio channels (HRM, "Audio Hardware"). Each has a location (AUDxLC) and a length
//! in words (AUDxLEN), a period (AUDxPER: colour clocks per byte) and a volume (AUDxVOL, 0-64),
//! and a holding latch, AUDxDAT, that audio DMA or the 68000 writes. Each runs the HRM's state
//! machine once a colour clock (`audio_cck`):
//!
//! - 000, idle. With the channel's DMA on (DMACON's DMAEN and AUDxEN), Agnus copies the location
//!   into its pointer and the length into its counter, a word is asked for, and the channel goes
//!   to 001. With DMA off, a write to AUDxDAT is direct mode: the word goes to the output buffer,
//!   the period counter loads, AUDx is requested (the program can write the next word), and the
//!   channel goes to 010.
//! - 001, DMA starting: the first word comes. AUDx is requested (the location and length have
//!   been copied, so the program can write the next block's), another word is asked for, and the
//!   channel goes to 101.
//! - 101: the second word comes, into the output buffer; the period counter loads, the next word
//!   is asked for, and the channel goes to 010. The first word, overwritten in the latch by the
//!   second, is never played: the HRM's diagram loads the buffer only here. With one holding
//!   latch a word is lost at start-up either way: the other reading of the diagram only moves the
//!   loss to the second word. ESTIMATE, unsettled: audio.s's block count ($34 AUD0 blocks in 5
//!   frames) matches vAmiga v6.0b2, MAME 0.276 and FS-UAE 3.1.66, but cannot tell.
//! - 010: the buffer's high byte is on the DAC for PER colour clocks, then 011.
//! - 011: the low byte, for PER colour clocks. Then, with DMA on, or with it off and the
//!   channel's AUDx no longer pending (the program wrote the next word and cleared it), the latch
//!   goes to the buffer, back to 010; with DMA off and AUDx still pending, back to 000.
//!
//! Each word loaded into the buffer with DMA on asks for the next. Agnus gives channel n the
//! audio slot `AUDIO_SLOTS[n]` of a line when it has asked; the word goes to the latch and the
//! pointer moves on by 2, until LEN words have been fetched: then the pointer reloads from the
//! location and the counter from AUDxLEN, and the new block's first word requests AUDx as it is
//! loaded into the buffer (the HRM's intreq2). LEN 0 is 65,536 words. With LEN 1 the first fetch
//! already reloads: its block start is the one 000 marked, so it is not traced again, but the
//! second word, the next block's first, still requests AUDx as it loads. With DMA off in 001 or
//! 101 the channel goes back to 000.
//!
//! "AUDxDAT written" is a strobe: it lasts the colour clock the write is seen on (a DMA word
//! arrives before the state machine runs in its CCK; a 68000 or copper write lands after it and
//! is seen on the next). A word DMA prefetched before it was turned off therefore does not start
//! direct mode from 000.
//!
//! The period counter counts down once a colour clock, from PER loaded as the byte starts, so a
//! byte lasts PER colour clocks (PER 0: 65,536). The HRM gives 124 as the shortest period DMA can
//! feed (one slot a line per channel); a shorter one replays the latch's stale word. ESTIMATE,
//! unsettled: the colour clock the counter starts on, and what PER below 124 does (no program
//! here measures them).
//!
//! The volume multiplies the byte on the DAC, a new AUDxVOL at once (bit 6 set is 64). The HRM's
//! volume counter is a pulse-width modulator reloaded with each word; this takes its average,
//! though the HRM's volcntrld loads the volume only as a byte starts, so a real AUDxVOL write may
//! wait for the next byte. ESTIMATE, unsettled. A channel that is not playing keeps its last byte on the DAC.
//!
//! ADKCON's USExVy and USExPy (bits 0-3 and 4-7) attach channel x to channel x+1 (channel 3 to
//! nothing): x is silent and its words go to x+1's AUDxVOL or AUDxPER instead. With the period
//! attached a word is loaded at each byte's end (010 to 011 too), one a period; with only the
//! volume, one per two periods; with both, the words loaded entering 010 are volumes and those
//! entering 011 periods (the HRM: they alternate). ESTIMATE, unsettled: the HRM leaves the
//! modulator's exact word rate open, and no program here attaches channels.
//!
//! The mix: channels 0 and 3 are the left side, 1 and 2 the right; each side is twice the sum of
//! byte x volume (one channel at full scale is 2 x 127 x 64). Every tick adds the two sides to a
//! box filter; every `SAMPLE_TICKS` ticks (44,061 Hz) the averages (rounded towards zero) are a
//! sample.

use super::set_half;
use super::timing::{CHIP_MASK, IPL_DELAY, SAMPLE_TICKS};
use crate::{Component, Reader, Writer};

/// The INTREQ/INTENA bits.
pub mod int {
    pub const TBE: u16 = 1 << 0;
    pub const DSKBLK: u16 = 1 << 1;
    pub const SOFT: u16 = 1 << 2;
    pub const PORTS: u16 = 1 << 3;
    pub const COPER: u16 = 1 << 4;
    pub const VERTB: u16 = 1 << 5;
    pub const BLIT: u16 = 1 << 6;
    pub const AUD0: u16 = 1 << 7;
    pub const AUD1: u16 = 1 << 8;
    pub const AUD2: u16 = 1 << 9;
    pub const AUD3: u16 = 1 << 10;
    pub const RBF: u16 = 1 << 11;
    pub const DSKSYN: u16 = 1 << 12;
    pub const EXTER: u16 = 1 << 13;
    /// The master enable, in INTENA only.
    pub const INTEN: u16 = 1 << 14;
    /// The sources' names by bit number.
    pub const NAMES: [&str; 14] = [
        "TBE", "DSKBLK", "SOFT", "PORTS", "COPER", "VERTB", "BLIT", "AUD0", "AUD1", "AUD2", "AUD3", "RBF", "DSKSYN",
        "EXTER",
    ];
}

/// The level each source (by bit number) interrupts at.
const LEVELS: [u8; 14] = [1, 1, 1, 2, 3, 3, 3, 4, 4, 4, 4, 5, 5, 6];

/// The source bits: INTREQ has no bit 14.
const SOURCES: u16 = 0x3FFF;

/// DMACON's master switch, AUDxEN being bits 0-3.
const DMAEN: u16 = 1 << 9;

/// The HRM's states.
pub mod state {
    pub const IDLE: u8 = 0;
    pub const START: u8 = 1;
    pub const SECOND: u8 = 5;
    pub const HIGH: u8 = 2;
    pub const LOW: u8 = 3;
}

/// One audio channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Channel {
    /// AUDxLC: where each block starts.
    pub lc: u32,
    /// AUDxLEN: words a block.
    pub len: u16,
    /// AUDxPER: colour clocks a byte.
    pub per: u16,
    /// AUDxVOL, 0-64.
    pub vol: u8,
    /// AUDxDAT, the holding latch.
    pub dat: u16,
    /// Agnus's pointer: the next word audio DMA fetches.
    pub pt: u32,
    /// Agnus's length counter: words left in the block, this one included.
    pub left: u16,
    /// The period counter.
    pub count: u16,
    /// The HRM's audio state machine: 0, 1, 5, 2, 3 (`state`).
    pub state: u8,
    /// The byte on the DAC now.
    pub output: i8,
    /// The channel has asked Agnus for a word.
    pub wants_dma: bool,
    /// The output buffer: the word whose bytes go to the DAC.
    pub buf: u16,
    /// AUDxDAT was written and the state machine has not taken the event yet.
    pub written: bool,
    /// The block ended: the next word fetched is a new block's first.
    pub restart: bool,
    /// The HRM's intreq2: the latch holds a block's first word, which requests AUDx as it is
    /// loaded into the buffer.
    pub intreq2: bool,
}

impl Channel {
    fn save(&self, w: &mut Writer) {
        w.u32(self.lc);
        w.u16(self.len);
        w.u16(self.per);
        w.u8(self.vol);
        w.u16(self.dat);
        w.u32(self.pt);
        w.u16(self.left);
        w.u16(self.count);
        w.u8(self.state);
        w.u8(self.output as u8);
        w.bool(self.wants_dma);
        w.u16(self.buf);
        w.bool(self.written);
        w.bool(self.restart);
        w.bool(self.intreq2);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.lc = r.u32();
        self.len = r.u16();
        self.per = r.u16();
        self.vol = r.u8();
        self.dat = r.u16();
        self.pt = r.u32();
        self.left = r.u16();
        self.count = r.u16();
        self.state = r.u8();
        self.output = r.u8() as i8;
        self.wants_dma = r.bool();
        self.buf = r.u16();
        self.written = r.bool();
        self.restart = r.bool();
        self.intreq2 = r.bool();
    }

    /// An AUDxVOL value: bits 6-0, bit 6 being 64 whatever the others.
    fn volume(v: u16) -> u8 {
        if v & 0x40 != 0 {
            64
        } else {
            (v & 0x3F) as u8
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paula {
    /// INTENA, with INTEN in bit 14.
    pub intena: u16,
    /// INTREQ.
    pub intreq: u16,
    /// The level the 68000 sees on IPL.
    ipl_seen: u8,
    /// Ticks the level has differed from `ipl_seen`.
    ipl_delay: u8,
    /// The four audio channels.
    pub ch: [Channel; 4],
    /// ADKCON.
    pub adkcon: u16,
    /// The box filter: the left and right sums so far, and the ticks they hold.
    acc: (i32, i32),
    phase: u8,
    /// Not saved: the channels whose pointer was loaded from AUDxLC on this colour clock (a
    /// block started), for the Paula lane. The bus takes it.
    pub blocks: u8,
    /// Not saved, for the Paula lane, taken by the bus: the channels whose DMA a DMACON write
    /// turned on and off (`dma_changed`), and the words written to AUDxDAT with the channel's DMA
    /// off (direct mode).
    pub dma_on: u8,
    pub dma_off: u8,
    pub direct: [Option<u16>; 4],
}

/// `old` with `v` written the set/clear way.
fn set_clear(old: u16, v: u16, mask: u16) -> u16 {
    if v & 0x8000 != 0 {
        old | v & mask
    } else {
        old & !(v & mask)
    }
}

impl Paula {
    pub fn new() -> Paula {
        Paula::default()
    }

    /// An INTENA write: bit 15 set -> enable the other bits given, clear -> disable them.
    pub fn write_intena(&mut self, v: u16) {
        self.intena = set_clear(self.intena, v, SOURCES | int::INTEN);
    }

    /// An INTREQ write: bit 15 set -> request the other bits given, clear -> clear them.
    pub fn write_intreq(&mut self, v: u16) {
        self.intreq = set_clear(self.intreq, v, SOURCES);
    }

    /// Raises sources (from the chipset).
    pub fn request(&mut self, bits: u16) {
        self.intreq |= bits & SOURCES;
    }

    /// The level the requested and enabled sources give now (0 if INTEN is off).
    pub fn level(&self) -> u8 {
        if self.intena & int::INTEN == 0 {
            return 0;
        }
        let live = self.intreq & self.intena & SOURCES;
        if live == 0 {
            return 0;
        }
        (0..14).filter(|i| live >> i & 1 != 0).map(|i| LEVELS[i]).max().unwrap_or(0)
    }

    /// Once per tick: the CIA lines (CIA-A to PORTS, CIA-B to EXTER) are level-triggered, then
    /// the level on IPL follows `level()` after `IPL_DELAY` ticks.
    pub fn tick(&mut self, ports: bool, exter: bool) {
        if ports {
            self.request(int::PORTS);
        }
        if exter {
            self.request(int::EXTER);
        }
        let level = self.level();
        if level == self.ipl_seen {
            self.ipl_delay = 0;
        } else {
            self.ipl_delay += 1;
            if self.ipl_delay >= IPL_DELAY {
                self.ipl_seen = level;
                self.ipl_delay = 0;
            }
        }
    }

    /// The level on the 68000's IPL lines.
    pub fn ipl(&self) -> u8 {
        self.ipl_seen
    }

    /// Notes, for the Paula lane, the channels a DMACON write (from `before` to `after`) turned
    /// on or off: a channel's DMA is on with DMAEN and its AUDxEN.
    pub fn dma_changed(&mut self, before: u16, after: u16) {
        let on = |d: u16| if d & DMAEN != 0 { (d & 15) as u8 } else { 0 };
        let (was, now) = (on(before), on(after));
        self.dma_on |= now & !was;
        self.dma_off |= was & !now;
    }

    /// An ADKCON write, the set/clear way.
    pub fn write_adkcon(&mut self, v: u16) {
        self.adkcon = set_clear(self.adkcon, v, 0x7FFF);
    }

    /// A write to channel `n`'s register `reg` (0 LCH, 1 LCL, 2 LEN, 3 PER, 4 VOL, 5 DAT).
    pub fn write_audio(&mut self, n: usize, reg: u16, v: u16) {
        let c = &mut self.ch[n];
        match reg {
            0 => c.lc = set_half(c.lc, false, v),
            1 => c.lc = set_half(c.lc, true, v),
            2 => c.len = v,
            3 => c.per = v,
            4 => c.vol = Channel::volume(v),
            5 => (c.dat, c.written) = (v, true),
            _ => {}
        }
    }

    /// Channel `n`'s attach bits: (its words set n+1's volume, its words set n+1's period).
    fn attached(&self, n: usize) -> (bool, bool) {
        (self.adkcon >> n & 1 != 0, self.adkcon >> (n + 4) & 1 != 0)
    }

    /// A DMA fetch delivered to channel `ch`: into the latch, the pointer moving on, or reloading
    /// at the block's end.
    pub fn audio_word(&mut self, ch: usize, word: u16) {
        let c = &mut self.ch[ch];
        (c.dat, c.written, c.wants_dma) = (word, true, false);
        c.intreq2 = std::mem::take(&mut c.restart);
        if c.left == 1 {
            (c.pt, c.left, c.restart) = (c.lc, c.len, true);
            // with LEN 1 the first fetch reloads: 000 has already marked that block's start
            if c.state != state::START {
                self.blocks |= 1 << ch;
            }
        } else {
            c.left = c.left.wrapping_sub(1);
            c.pt = c.pt.wrapping_add(2) & CHIP_MASK;
        }
    }

    /// The latch goes to channel `n`'s output buffer, as a byte starts (`second`: the low byte's,
    /// with the period attached). With DMA `on` the next word is asked for. An attached channel's
    /// word goes to the next channel instead. True if AUDx is to be requested.
    fn load(&mut self, n: usize, second: bool, on: bool) -> bool {
        let (av, ap) = self.attached(n);
        let c = &mut self.ch[n];
        (c.buf, c.written) = (c.dat, false);
        let word = c.buf;
        let ir = if on {
            c.wants_dma = true;
            std::mem::take(&mut c.intreq2)
        } else {
            true
        };
        if n < 3 && (av || ap) {
            let next = &mut self.ch[n + 1];
            if av && !second {
                next.vol = Channel::volume(word);
            } else {
                next.per = word;
            }
        }
        ir
    }

    /// Channel `n`'s colour clock: its state machine. `on`: its DMA is on; `ip`: its AUDx is
    /// pending. True if AUDx is to be requested.
    fn channel_cck(&mut self, n: usize, on: bool, ip: bool) -> bool {
        let mut ir = false;
        let c = &mut self.ch[n];
        match c.state {
            state::IDLE if on => {
                (c.pt, c.left, c.wants_dma, c.written) = (c.lc, c.len, true, false);
                (c.restart, c.intreq2) = (false, false);
                c.state = state::START;
                self.blocks |= 1 << n;
            }
            state::IDLE if c.written => {
                (c.state, c.count) = (state::HIGH, c.per);
                ir = self.load(n, false, on);
            }
            state::START | state::SECOND if !on => (c.state, c.wants_dma) = (state::IDLE, false),
            state::START if c.written => {
                (c.state, c.written, c.wants_dma) = (state::SECOND, false, true);
                ir = true;
            }
            state::SECOND if c.written => {
                (c.state, c.count) = (state::HIGH, c.per);
                ir = self.load(n, false, on);
            }
            state::HIGH => {
                c.count = c.count.wrapping_sub(1);
                if c.count == 0 {
                    (c.state, c.count) = (state::LOW, c.per);
                    if self.attached(n).1 {
                        ir = self.load(n, true, on);
                    }
                }
            }
            state::LOW => {
                c.count = c.count.wrapping_sub(1);
                if c.count == 0 {
                    if on || !ip {
                        (c.state, c.count) = (state::HIGH, c.per);
                        ir = self.load(n, false, on);
                    } else {
                        (c.state, c.wants_dma) = (state::IDLE, false);
                    }
                }
            }
            _ => {}
        }
        let (av, ap) = self.attached(n);
        let c = &mut self.ch[n];
        // AUDxDAT written is a strobe, taken or lost on this CCK
        c.written = false;
        if av || ap {
            c.output = 0;
        } else if c.state == state::HIGH {
            c.output = (c.buf >> 8) as i8;
        } else if c.state == state::LOW {
            c.output = c.buf as i8;
        }
        ir
    }

    /// Once a colour clock: each channel's state machine, with DMACON (`dmacon`) saying whose
    /// DMA is on. The AUDx bits to request are ORed into `events`.
    pub fn audio_cck(&mut self, dmacon: u16, events: &mut u16) {
        for n in 0..4 {
            let on = dmacon & DMAEN != 0 && dmacon >> n & 1 != 0;
            let ip = self.intreq & int::AUD0 << n != 0;
            if self.channel_cck(n, on, ip) {
                *events |= int::AUD0 << n;
            }
        }
    }

    /// The bits of the channels waiting for a DMA word.
    pub fn audio_wants(&self) -> u8 {
        (0..4).filter(|&n| self.ch[n].wants_dma).fold(0, |m, n| m | 1 << n)
    }

    /// The left and right sides now: twice the sum of byte x volume of channels 0 and 3, and 1
    /// and 2.
    pub fn mix(&self) -> (i32, i32) {
        let v = |n: usize| self.ch[n].output as i32 * self.ch[n].vol as i32;
        (2 * (v(0) + v(3)), 2 * (v(1) + v(2)))
    }

    /// Once per tick: accumulates the box filter; Some(sample) every SAMPLE_TICKS ticks.
    pub fn sample_tick(&mut self) -> Option<(i16, i16)> {
        let (l, r) = self.mix();
        self.acc = (self.acc.0 + l, self.acc.1 + r);
        self.phase += 1;
        if (self.phase as u64) < SAMPLE_TICKS {
            return None;
        }
        let n = SAMPLE_TICKS as i32;
        let (l, r) = std::mem::take(&mut self.acc);
        self.phase = 0;
        Some(((l / n) as i16, (r / n) as i16))
    }
}

impl Component for Paula {
    fn save(&self, w: &mut Writer) {
        w.u16(self.intena);
        w.u16(self.intreq);
        w.u8(self.ipl_seen);
        w.u8(self.ipl_delay);
        for c in &self.ch {
            c.save(w);
        }
        w.u16(self.adkcon);
        w.u32(self.acc.0 as u32);
        w.u32(self.acc.1 as u32);
        w.u8(self.phase);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.intena = r.u16();
        self.intreq = r.u16();
        self.ipl_seen = r.u8();
        self.ipl_delay = r.u8();
        for c in self.ch.iter_mut() {
            c.restore(r);
        }
        self.adkcon = r.u16();
        self.acc = (r.u32() as i32, r.u32() as i32);
        self.phase = r.u8();
        self.blocks = 0;
        (self.dma_on, self.dma_off, self.direct) = (0, 0, [None; 4]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> Paula {
        let mut p = Paula::new();
        p.write_intena(0xC000 | 0x3FFF);
        p
    }

    #[test]
    fn each_source_alone_gives_its_level() {
        for (i, want) in LEVELS.iter().enumerate() {
            let mut p = enabled();
            p.write_intreq(0x8000 | 1 << i);
            assert_eq!(p.level(), *want, "{}", int::NAMES[i]);
        }
        let mut p = enabled();
        p.write_intreq(0x8000 | int::TBE | int::EXTER);
        assert_eq!(p.level(), 6);
    }

    #[test]
    fn nothing_without_inten_or_the_sources_enable() {
        let mut p = Paula::new();
        p.write_intreq(0x8000 | int::VERTB);
        p.write_intena(0x8000 | int::VERTB);
        assert_eq!(p.level(), 0, "INTEN off");
        p.write_intena(0x8000 | int::INTEN);
        assert_eq!(p.level(), 3);
        p.write_intena(int::VERTB);
        assert_eq!(p.level(), 0, "VERTB disabled");
        assert_eq!(p.intena, int::INTEN);
    }

    #[test]
    fn intreq_sets_and_clears_with_bit_15() {
        let mut p = Paula::new();
        p.write_intreq(0x8020);
        assert_eq!(p.intreq, int::VERTB);
        p.write_intreq(0x0020);
        assert_eq!(p.intreq, 0);
        p.write_intreq(0xFFFF);
        assert_eq!(p.intreq, 0x3FFF, "there is no bit 14");
    }

    #[test]
    fn ipl_follows_the_level_after_the_delay() {
        let mut p = enabled();
        p.write_intreq(0x8000 | int::COPER);
        for _ in 0..IPL_DELAY - 1 {
            p.tick(false, false);
            assert_eq!(p.ipl(), 0);
        }
        p.tick(false, false);
        assert_eq!(p.ipl(), 3);
        p.write_intreq(int::COPER);
        for _ in 0..IPL_DELAY - 1 {
            p.tick(false, false);
            assert_eq!(p.ipl(), 3);
        }
        p.tick(false, false);
        assert_eq!(p.ipl(), 0);
    }

    #[test]
    fn the_cia_lines_are_level_triggered() {
        let mut p = enabled();
        p.tick(true, false);
        assert_eq!(p.intreq, int::PORTS);
        p.write_intreq(int::PORTS);
        assert_eq!(p.intreq, 0);
        p.tick(true, false);
        assert_eq!(p.intreq, int::PORTS, "the line is still low");
        p.tick(false, false);
        p.write_intreq(int::PORTS);
        p.tick(false, false);
        assert_eq!(p.intreq, 0, "the line is released");
        p.tick(false, true);
        assert_eq!(p.intreq, int::EXTER);
    }

    const DMA0: u16 = DMAEN | 1;

    /// Paula's audio, colour clock by colour clock, with Agnus's audio slots: channel n gets a
    /// word from `mem` (word i at $1000 + 2i) at CCK `AUDIO_SLOTS[n]` of each 227-CCK line. The
    /// first CCK is h 0.
    struct Sim {
        p: Paula,
        h: u16,
        mem: Vec<u16>,
    }

    impl Sim {
        fn new(mem: &[u16]) -> Sim {
            Sim { p: Paula::new(), h: 0, mem: mem.to_vec() }
        }

        /// One CCK: (channel 0's byte on the DAC, the AUDx bits requested).
        fn cck(&mut self, dmacon: u16) -> (i8, u16) {
            use crate::amiga::timing::AUDIO_SLOTS;
            if let Some(n) = AUDIO_SLOTS.iter().position(|&s| s == self.h) {
                if self.p.audio_wants() >> n & 1 != 0 && dmacon & DMAEN != 0 && dmacon >> n & 1 != 0 {
                    let word = self.mem[(self.p.ch[n].pt as usize - 0x1000) / 2];
                    self.p.audio_word(n, word);
                }
            }
            let mut req = 0;
            self.p.audio_cck(dmacon, &mut req);
            self.p.request(req);
            self.h = (self.h + 1) % 227;
            (self.p.ch[0].output, req)
        }

        /// Runs until channel 0's state is `state`, at most `max` CCKs: the CCKs run.
        fn until(&mut self, dmacon: u16, state: u8, max: usize) -> usize {
            (1..=max).find(|_| (self.cck(dmacon), self.p.ch[0].state).1 == state).expect("never got there")
        }
    }

    #[test]
    fn audio_dma_starts_a_block_requests_aud0_and_plays_each_byte_for_per_cck_then_reloads() {
        let mut sim = Sim::new(&[0x7F80, 0x1122]);
        let c = &mut sim.p.ch[0];
        (c.lc, c.len, c.per, c.vol) = (0x1000, 2, 200, 64);
        // 000 -> 001: the location and length are copied, a word is asked for
        assert_eq!(sim.cck(DMA0), (0, 0));
        assert_eq!((sim.p.ch[0].state, sim.p.ch[0].pt, sim.p.ch[0].left), (1, 0x1000, 2));
        assert!(sim.p.ch[0].wants_dma);
        assert_eq!(sim.p.blocks, 1, "a block starts");
        // the first word comes at the next audio slot, h $0D: AUD0, the block has started
        for _ in 1..0x0D {
            assert_eq!(sim.cck(DMA0), (0, 0));
        }
        assert_eq!(sim.cck(DMA0), (0, int::AUD0));
        assert_eq!((sim.p.ch[0].state, sim.p.ch[0].dat, sim.p.ch[0].pt), (5, 0x7F80, 0x1002));
        assert!(sim.p.ch[0].wants_dma, "and the next is asked for");
        // the second, one line later: the last of the block, so the pointer reloads; it goes to
        // the buffer and plays, high byte first, without AUD0 (the first word is never played)
        for _ in 1..227 {
            assert_eq!(sim.cck(DMA0), (0, 0));
        }
        assert_eq!(sim.cck(DMA0), (0x11, 0));
        assert_eq!((sim.p.ch[0].state, sim.p.ch[0].pt, sim.p.ch[0].left), (2, 0x1000, 2));
        let mut bytes = vec![];
        let mut irqs = vec![];
        for i in 0..1600 {
            let (b, req) = sim.cck(DMA0);
            bytes.push(b);
            if req != 0 {
                irqs.push(i);
            }
        }
        // 0x11 for 200 CCKs (one of them above), 0x22 for 200, then the new block: $7F, $80
        assert!(bytes[..199].iter().all(|&b| b == 0x11));
        assert!(bytes[199..399].iter().all(|&b| b == 0x22));
        assert!(bytes[399..599].iter().all(|&b| b == 0x7F));
        assert!(bytes[599..799].iter().all(|&b| b == -128));
        assert!(bytes[799..999].iter().all(|&b| b == 0x11));
        // AUD0 as each block's first word starts to play: every 2 words, 800 CCKs
        assert_eq!(irqs, [399, 1199]);
    }

    #[test]
    fn direct_mode_plays_a_written_word_and_requests_aud0_for_each() {
        let mut sim = Sim::new(&[]);
        sim.p.ch[0].per = 10;
        sim.p.ch[0].vol = 64;
        assert_eq!(sim.cck(0), (0, 0), "idle");
        sim.p.write_audio(0, 5, 0x40C0);
        assert_eq!(sim.cck(0), (0x40, int::AUD0), "taken at once: the program can write the next");
        let bytes: Vec<i8> = (0..19).map(|_| sim.cck(0).0).collect();
        assert!(bytes[..9].iter().all(|&b| b == 0x40) && bytes[9..].iter().all(|&b| b == -64), "{bytes:?}");
        // the handler clears AUD0 and writes the next word
        sim.p.write_intreq(int::AUD0);
        sim.p.write_audio(0, 5, 0x1020);
        assert_eq!(sim.cck(0), (0x10, int::AUD0));
        for _ in 0..19 {
            sim.cck(0);
        }
        // no new word: AUD0 is still pending, so the channel stops, keeping its last byte
        assert_eq!(sim.cck(0), (0x20, 0));
        assert_eq!(sim.p.ch[0].state, state::IDLE);
        assert!(!sim.p.ch[0].wants_dma);
    }

    #[test]
    fn dma_turned_off_with_aud0_pending_stops_without_playing_the_prefetched_word() {
        let mut sim = Sim::new(&[0x1111, 0x2222, 0x3333, 0x4444]);
        let c = &mut sim.p.ch[0];
        (c.lc, c.len, c.per, c.vol) = (0x1000, 4, 150, 64);
        sim.until(DMA0, state::HIGH, 1000);
        assert_eq!(sim.p.ch[0].output, 0x22);
        // the next word is prefetched into the latch while 0x2222 plays
        while sim.p.ch[0].wants_dma {
            sim.cck(DMA0);
        }
        assert_eq!(sim.p.ch[0].dat, 0x3333);
        assert_ne!(sim.p.intreq & int::AUD0, 0, "AUD0 pending: never cleared");
        sim.until(0, state::IDLE, 1000);
        assert_eq!(sim.p.ch[0].output, 0x22, "the last byte stays on the DAC");
        for _ in 0..1000 {
            assert_eq!(sim.cck(0), (0x22, 0), "no direct mode from the prefetched word");
        }
        assert_eq!(sim.p.ch[0].state, state::IDLE);
    }

    #[test]
    fn len_1_marks_one_block_start_on_the_first_fetch() {
        let mut sim = Sim::new(&[0x1111]);
        let c = &mut sim.p.ch[0];
        (c.lc, c.len, c.per, c.vol) = (0x1000, 1, 200, 64);
        sim.cck(DMA0);
        assert_eq!(std::mem::take(&mut sim.p.blocks), 1);
        sim.until(DMA0, state::SECOND, 1000);
        assert_eq!(sim.p.blocks, 0, "the reload on the first fetch is the block 000 marked");
    }

    #[test]
    fn the_volume_scales_the_byte_and_use0v1_gives_channel_0s_words_to_channel_1s_volume() {
        let mut p = Paula::new();
        p.ch[0].output = 100;
        for (vol, want) in [(64, 2 * 100 * 64), (32, 2 * 100 * 32), (0, 0), (0x7F, 2 * 100 * 64), (0x3F, 2 * 100 * 63)]
        {
            p.write_audio(0, 4, vol);
            assert_eq!(p.mix().0, want, "AUD0VOL {vol:#X}");
        }
        // modulation: channel 0's words go to AUD1VOL, and channel 0 is silent
        let mut sim = Sim::new(&[0x0010, 0x0020, 0x0030, 0x0040]);
        sim.p.write_adkcon(0x8001);
        assert_eq!(sim.p.adkcon, 1);
        let c = &mut sim.p.ch[0];
        (c.lc, c.len, c.per, c.vol) = (0x1000, 4, 300, 64);
        sim.until(DMA0, state::HIGH, 1000);
        assert_eq!((sim.p.ch[1].vol, sim.p.ch[0].output), (0x20, 0), "the second word, as the first played");
        sim.until(DMA0, state::LOW, 1000);
        assert_eq!(sim.p.ch[1].vol, 0x20, "one word per two periods");
        sim.until(DMA0, state::HIGH, 1000);
        assert_eq!((sim.p.ch[1].vol, sim.p.ch[0].output), (0x30, 0));
        // USE0P1 too: words alternate, volume then period
        sim.p.write_adkcon(0x8010);
        sim.until(DMA0, state::LOW, 1000);
        assert_eq!((sim.p.ch[1].vol, sim.p.ch[1].per), (0x30, 0x40));
    }

    #[test]
    fn the_mix_puts_channels_0_and_3_left_and_1_and_2_right() {
        let mut p = Paula::new();
        (p.ch[0].output, p.ch[0].vol) = (127, 64);
        assert_eq!(p.mix(), (2 * 127 * 64, 0));
        (p.ch[3].output, p.ch[3].vol) = (127, 64);
        assert_eq!(p.mix(), (4 * 127 * 64, 0), "0 and 3 add on the left");
        (p.ch[1].output, p.ch[1].vol, p.ch[2].output, p.ch[2].vol) = (-128, 64, -128, 64);
        assert_eq!(p.mix(), (32512, -32768), "the extremes fit an i16");
    }

    #[test]
    fn the_box_filter_averages_a_samples_ticks() {
        let mut p = Paula::new();
        p.ch[0].vol = 64;
        p.ch[0].output = 100;
        for _ in 0..80 {
            assert_eq!(p.sample_tick(), None);
        }
        p.ch[0].output = -100;
        for _ in 80..SAMPLE_TICKS - 1 {
            assert_eq!(p.sample_tick(), None);
        }
        let (hi, lo) = (2 * 100 * 64, -2 * 100 * 64);
        let want = ((80 * hi + 81 * lo) / SAMPLE_TICKS as i32) as i16;
        assert_eq!(p.sample_tick(), Some((want, 0)));
        assert_eq!(want, -79);
        // and the next sample starts afresh
        for _ in 0..SAMPLE_TICKS - 1 {
            assert_eq!(p.sample_tick(), None);
        }
        assert_eq!(p.sample_tick(), Some((lo as i16, 0)));
    }

    #[test]
    fn save_and_restore_round_trip() {
        let mut p = enabled();
        p.write_intreq(0x8000 | int::BLIT);
        p.tick(false, false);
        p.write_adkcon(0x8011);
        let c = &mut p.ch[2];
        (c.lc, c.len, c.per, c.vol, c.state, c.output, c.restart) = (0x1234, 5, 300, 40, 3, -7, true);
        p.sample_tick();
        let mut w = Writer::new();
        p.save(&mut w);
        let mut q = Paula::new();
        let mut r = Reader::new(&w.buf);
        q.restore(&mut r);
        assert!(r.done());
        assert_eq!(p, q);
    }
}
