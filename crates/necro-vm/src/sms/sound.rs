//! The console's sound: the PSG (`crate::chips::sn76489`) on every model and, with the FM unit
//! (`Options::fm`, the Japanese Master System), the YM2413 (`crate::chips::ym2413`) and the audio
//! control register $F2; their writes decoded on the `PSG` and `FM` lanes, and the mix into the
//! audio sample.
//!
//! [`Sound::tick`] runs once per tick, after the VDP and before the Z80 (the spec's order): the
//! PSG steps (it divides the Z80's clock by 16 itself) and the YM2413 ticks (a slot every 4 ticks,
//! a sample every 72). Every [`SAMPLE_TICKS`] ticks from power-on (the YM2413's slot counter is
//! never reset, so its samples end on the same ticks, with or without the FM unit) the stereo
//! sample is made: `samples_before(cycle) = cycle / 72`.
//!
//! # The mix
//!
//! Each side is the PSG's centred average over the sample (`Psg::take_centred_lr`: ±4096 a
//! channel at volume 0, the Game Gear's channels panned by its stereo register, port $06; $FF, both
//! sides, on the Master System) × [`PSG_LEVEL`] / 16, plus the YM2413's DAC average over the sample
//! (`Ym2413::take_sample`: the sum of its 18 slots' 9-bit levels, ±255 a melodic channel at full
//! volume, ±4608 at most) × [`FM_GAIN`], on both sides (the chip is mono), clamped to 16 bits. A
//! chip $F2 mutes still runs and its average is still taken, so unmuting it starts clean.
//!
//! # The audio control register ($F2)
//!
//! SMS Power's Audio Control Port page (the forum threads it cites: FMPSGMixTestingTheAudioControlPort,
//! SonicFMHackEnablingPSGFMMixing): bit 0 enables the YM2413, bit 1 controls the SN76489, so
//!
//! | $F2 bits 1-0 | heard |
//! |---|---|
//! | 0 | the PSG only (the power-on value) |
//! | 1 | the FM only |
//! | 2 | neither |
//! | 3 | both |
//!
//! (the PSG is heard while bits 1 and 0 are equal). A read gives the last value written in bits
//! 1-0 (0 at power on), 0 in bits 4-2 and in bits 7-5 bits 11, 7 and 3 of a 12-bit counter clocked
//! by C-Sync into the 315-5297 (Charles MacDonald, as the page cites him). SMS Power's FM Chip
//! Detection routine disables the I/O chip (port $3E bit 2), writes 0 and 1 to $F2 alternately
//! seven times and checks that each read, masked to bits 2-0, gives back what was written: so the
//! register answers with the I/O chip disabled, and without the FM unit the read is the pads' port
//! $DD, $FF while the I/O chip is disabled, and the check fails.
//!
//! ESTIMATE: the C-Sync counter counts one pulse a line from 0 at power on (`cycle / 228`); the
//! vertical sync's equalising and serration pulses, which C-Sync also carries, are not counted, and
//! nothing documents its power-on value. No program relies on it.
//!
//! ESTIMATE: [`PSG_LEVEL`] and [`FM_GAIN`], the chips' levels against each other, until Task 26
//! measures MAME's and BlastEm's (they move to `timing.rs` then).
//!
//! # The lanes
//!
//! `PSG`: each write decoded as on the Mega Drive ("tone 0 period 1ACh", "volume 2 5", "noise
//! white, rate 3 (follows tone 2)"; a tone's latch byte waits for its data byte). `FM`: each data
//! write as `Ym2413::describe` words it, an address or data write that came sooner than the manual
//! asks marked "too soon", $F2's writes, and at each sample's end its key on and off points
//! ("ch3 key on", "BD hit", "SD off"). The `Audio` lane is drawn from the audio log.

use super::options::{Options, Video};
use crate::chips::sn76489::Psg;
use crate::chips::ym2413::{Ym2413, KEY_CHANNELS, RHYTHM_NAMES};
use crate::{Component, Lane, Reader, Trace, Writer};

/// Ticks per audio sample: the YM2413's (`timing::SAMPLE_TICKS`).
pub const SAMPLE_TICKS: u64 = super::timing::SAMPLE_TICKS as u64;

/// The PSG's level in the mix, in sixteenths of its centred output (±4096 a channel at volume 0),
/// so ±1280 a channel. ESTIMATE: the Mega Drive's value (`genesis::timing::PSG_LEVEL`, between
/// MAME's and BlastEm's there) as a start; Task 26 measures MAME's `smsj` and moves this to
/// `timing.rs`.
pub const PSG_LEVEL: i32 = 5;

/// The YM2413's sum of 9-bit levels to the 16-bit sample: 7 puts its loudest output (±4608, every
/// slot at full scale) just inside 16 bits, a melodic channel at full volume at ±1785, a little
/// above a PSG channel. ESTIMATE, as [`PSG_LEVEL`].
pub const FM_GAIN: i32 = 7;

/// The C-Sync counter's bits in $F2's read: D7, D6 and D5 are its bits 11, 7 and 3.
const CSYNC_BITS: [(u32, u8); 3] = [(11, 7), (7, 6), (3, 5)];

pub struct Sound {
    pub psg: Psg,
    /// The YM2413, with the FM unit.
    pub fm: Option<Ym2413>,
    /// $F2's bits 1-0 as last written.
    pub control: u8,
    /// The key edges of the sample that ended in the last tick (`Ym2413::key_edges`'s on, off):
    /// for the breakpoints, not saved.
    pub keys: (u16, u16),
    /// The chips' clock in Hz, the Z80's (for the notes on the `FM` lane): set from the options,
    /// not saved.
    pub clock: f64,
}

/// The Z80's clock in Hz on `video`: the master clock / 15.
pub fn clock(video: Video) -> f64 {
    let master = match video {
        Video::Ntsc => super::timing::MASTER_HZ_NTSC,
        Video::Pal => super::timing::MASTER_HZ_PAL,
    };
    master as f64 / super::timing::MCLK_PER_TICK as f64
}

impl Sound {
    pub fn new(opts: &Options) -> Sound {
        Sound {
            psg: Psg::default(),
            fm: opts.fm.then(Ym2413::default),
            control: 0,
            keys: (0, 0),
            clock: clock(opts.video),
        }
    }

    /// The PSG is heard: always without the FM unit; with it while $F2's bits 1 and 0 are equal.
    pub fn psg_on(&self) -> bool {
        self.fm.is_none() || (self.control >> 1 & 1) == (self.control & 1)
    }

    /// The YM2413 is heard: with the FM unit, while $F2's bit 0 is set.
    pub fn fm_on(&self) -> bool {
        self.fm.is_some() && self.control & 1 != 0
    }

    /// What $F2's bits 1-0 select, in words.
    pub fn control_text(v: u8) -> &'static str {
        ["the PSG only", "the FM only", "neither", "the PSG and the FM"][(v & 3) as usize]
    }

    /// One tick (`cycle` the tick's number): the PSG's and the YM2413's steps, and the stereo
    /// sample if the tick ends one.
    pub fn tick(&mut self, trace: &mut Trace, cycle: u64) -> Option<(i16, i16)> {
        self.keys = (0, 0);
        self.psg.step();
        if let Some(ym) = &mut self.fm {
            if ym.tick() {
                self.keys = ym.key_edges();
                if trace.enabled {
                    key_points(ym, self.keys, self.clock, trace, cycle);
                }
            }
        }
        ((cycle + 1) % SAMPLE_TICKS == 0).then(|| self.mix())
    }

    /// The sample just finished: the PSG's and the YM2413's averages over it, as $F2 selects.
    fn mix(&mut self) -> (i16, i16) {
        let (pl, pr) = self.psg.take_centred_lr();
        let (pl, pr) = if self.psg_on() { (pl * PSG_LEVEL / 16, pr * PSG_LEVEL / 16) } else { (0, 0) };
        let fm_on = self.fm_on();
        let fm = match &mut self.fm {
            Some(ym) => {
                let v = ym.take_sample();
                if fm_on {
                    v * FM_GAIN
                } else {
                    0
                }
            }
            None => 0,
        };
        let side = |p: i32| (p + fm).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        (side(pl), side(pr))
    }

    /// A byte written to the PSG (ports $40-$7F): a latch byte (`1cctdddd`) or a data byte
    /// (`0xdddddd`), and its point on the `PSG` lane, worded as on the Mega Drive.
    pub fn psg_write(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        self.psg.write(v);
        let latch = self.psg.latch();
        let ch = (latch >> 5 & 3) as usize;
        let text = if latch & 0x10 != 0 {
            Some(if ch == 3 { format!("noise volume {}", v & 15) } else { format!("volume {ch} {}", v & 15) })
        } else if ch == 3 {
            let kind = if v & 4 != 0 { "white" } else { "periodic" };
            let rate = match v & 3 {
                3 => "3 (follows tone 2)".to_string(),
                r => r.to_string(),
            };
            Some(format!("noise {kind}, rate {rate}"))
        } else if v & 0x80 != 0 {
            // the low 4 bits of the period; the data byte that follows completes and reports it
            None
        } else {
            Some(format!("tone {ch} period {:03X}h", self.psg.period(ch)))
        };
        if let Some(text) = text {
            trace.point(Lane::Psg, cycle, "psg", || text);
        }
    }

    /// The Game Gear's stereo register (port $06).
    pub fn set_stereo(&mut self, v: u8) {
        self.psg.set_stereo(v);
    }

    /// A write to $F0, the YM2413's address.
    pub fn fm_addr(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        let Some(ym) = &mut self.fm else { return };
        if ym.write_addr(v) {
            trace.point(Lane::Fm, cycle, "soon", || {
                format!("address {v:02X}h written too soon (the manual asks 12 T-states after an address write, 84 after a data write)")
            });
        }
    }

    /// A write to $F1, the YM2413's data: its point on the `FM` lane, worded before the write.
    pub fn fm_data(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        let Some(ym) = &mut self.fm else { return };
        let text = trace.enabled.then(|| ym.describe(ym.addr, v));
        let soon = ym.write_data(v);
        if let Some(text) = text {
            let text = if soon {
                format!("{text} (too soon: the manual asks 12 T-states after an address write, 84 after a data write)")
            } else {
                text
            };
            trace.point(Lane::Fm, cycle, if soon { "soon" } else { "fm" }, || text);
        }
    }

    /// A write to $F2, the audio control register: bits 1-0 kept.
    pub fn control_write(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        self.control = v & 3;
        trace.point(Lane::Fm, cycle, "control", || format!("audio control = {v:02X}h: {}", Self::control_text(v)));
    }

    /// A read of $F2 at tick `cycle`: bits 1-0 as written, bits 4-2 0, bits 7-5 the C-Sync
    /// counter's (see the module doc).
    pub fn control_read(&self, cycle: u64) -> u8 {
        let csync = (cycle / super::timing::TICKS_PER_LINE as u64) as u32 & 0xFFF;
        CSYNC_BITS.iter().fold(self.control, |v, &(bit, d)| v | ((csync >> bit & 1) as u8) << d)
    }
}

/// The key on and off points of the sample that just ended.
fn key_points(ym: &Ym2413, (on, off): (u16, u16), clock: f64, trace: &mut Trace, cycle: u64) {
    for bit in 0..14 {
        let (is_on, is_off) = (on >> bit & 1 != 0, off >> bit & 1 != 0);
        if !is_on && !is_off {
            continue;
        }
        if 1 << bit & KEY_CHANNELS != 0 {
            let ch = bit as usize;
            if is_on {
                let c = ym.channel(ch);
                trace.point(Lane::Fm, cycle, "key", || {
                    let hz = crate::chips::ym2413::hz(c.fnum, c.block, clock);
                    let note = crate::chips::ym2413::note_name(hz);
                    format!("ch{} key on: {} ({}), {note}", ch + 1, c.instrument, c.name)
                });
            }
            if is_off {
                trace.point(Lane::Fm, cycle, "key", || format!("ch{} key off", ch + 1));
            }
        } else {
            let name = RHYTHM_NAMES[bit - 9];
            if is_on {
                trace.point(Lane::Fm, cycle, "rhythm", || format!("{name} hit"));
            }
            if is_off {
                trace.point(Lane::Fm, cycle, "rhythm", || format!("{name} off"));
            }
        }
    }
}

impl Component for Sound {
    fn save(&self, w: &mut Writer) {
        self.psg.save(w);
        w.bool(self.fm.is_some());
        if let Some(ym) = &self.fm {
            ym.save(w);
        }
        w.u8(self.control);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.psg.restore(r);
        self.fm = r.bool().then(|| {
            let mut ym = Ym2413::default();
            ym.restore(r);
            ym
        });
        self.control = r.u8();
        self.keys = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fm(on: bool) -> Sound {
        Sound::new(&Options { fm: on, ..Options::default() })
    }

    /// `n` ticks from `cycle`, the samples made.
    fn run(s: &mut Sound, t: &mut Trace, cycle: &mut u64, n: u64) -> Vec<(u64, (i16, i16))> {
        let mut out = vec![];
        for _ in 0..n {
            if let Some(v) = s.tick(t, *cycle) {
                out.push((*cycle, v));
            }
            *cycle += 1;
        }
        out
    }

    /// Tone 0 at volume 0, period $0FE (about 440 Hz).
    fn a4(s: &mut Sound, t: &mut Trace) {
        for b in [0x8E, 0x0F, 0x90] {
            s.psg_write(b, t, 0);
        }
    }

    #[test]
    fn a_sample_every_72_ticks_from_power_on() {
        let mut s = fm(false);
        let mut t = Trace::default();
        a4(&mut s, &mut t);
        let mut c = 0;
        let out = run(&mut s, &mut t, &mut c, 72 * 100);
        assert_eq!(out.len(), 100);
        assert!(out.iter().enumerate().all(|(k, (c, _))| *c == 72 * k as u64 + 71));
        let peak = out.iter().map(|(_, (l, _))| l.unsigned_abs()).max().unwrap();
        assert_eq!(peak as i32, 4096 * PSG_LEVEL / 16, "a full-swing tone 0");
        assert!(out.iter().all(|(_, (l, r))| l == r), "mono on both sides");
    }

    #[test]
    fn the_game_gears_stereo_pans_the_psg() {
        let mut s = fm(false);
        let mut t = Trace::default();
        a4(&mut s, &mut t);
        s.set_stereo(0x10); // tone 0 left only
        let mut c = 0;
        let out = run(&mut s, &mut t, &mut c, 72 * 50);
        assert!(out.iter().any(|(_, (l, _))| *l != 0));
        assert!(out.iter().all(|(_, (_, r))| *r == 0), "silent tones count 0, tone 0 not on the right");
    }

    #[test]
    fn psg_writes_are_decoded_as_on_the_mega_drive() {
        let mut s = fm(false);
        let mut t = Trace::on();
        for b in [0x8C, 0x1A, 0x9F, 0xE7, 0xF3, 0xB5] {
            s.psg_write(b, &mut t, 0);
        }
        let texts: Vec<&str> = t.points.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "tone 0 period 1ACh",
                "volume 0 15",
                "noise white, rate 3 (follows tone 2)",
                "noise volume 3",
                "volume 1 5"
            ]
        );
        assert!(t.points.iter().all(|p| p.lane == Lane::Psg));
    }

    /// Channel 1 keyed with instrument 3 (piano) at full volume, A4.
    fn fm_a4(s: &mut Sound, t: &mut Trace) {
        for (r, v) in [(0x10, 0x22), (0x30, 0x30), (0x20, 0x19)] {
            s.fm_addr(r, t, 0);
            s.fm_data(v, t, 0);
        }
    }

    #[test]
    fn f2_selects_what_is_heard() {
        for (control, psg, heard) in [(0, true, false), (1, false, true), (2, false, false), (3, true, true)] {
            let mut s = fm(true);
            let mut t = Trace::default();
            s.control_write(control, &mut t, 0);
            assert_eq!((s.psg_on(), s.fm_on()), (psg, heard), "$F2 = {control}");
            fm_a4(&mut s, &mut t);
            let mut c = 0;
            let out = run(&mut s, &mut t, &mut c, 72 * 400);
            assert_eq!(out.iter().any(|(_, (l, _))| *l != 0), heard, "$F2 = {control}: the FM key on (the PSG silent)");
        }
        let s = fm(false);
        assert!(s.psg_on() && !s.fm_on(), "no FM unit: the PSG always");
    }

    #[test]
    fn f2_reads_back_its_bits_and_the_csync_counter() {
        let mut s = fm(true);
        let mut t = Trace::default();
        assert_eq!(s.control_read(0), 0);
        s.control_write(0xFF, &mut t, 0);
        assert_eq!(s.control_read(0), 3, "bits 1-0 only");
        s.control_write(1, &mut t, 0);
        assert_eq!(s.control_read(8 * 228) & 0xE7, 0x21, "line 8: counter bit 3 in D5");
        assert_eq!(s.control_read(128 * 228), 0x41, "counter bit 7 in D6");
        assert_eq!(s.control_read(2048 * 228), 0x81, "counter bit 11 in D7");
        assert_eq!(s.control_read(4096 * 228), 0x01, "12 bits");
    }

    #[test]
    fn the_fm_lane_tells_writes_keys_rhythm_and_writes_too_soon() {
        let mut s = fm(true);
        let mut t = Trace::on();
        s.control_write(3, &mut t, 0);
        fm_a4(&mut s, &mut t); // every write at once: too soon after the first
        let mut c = 0;
        run(&mut s, &mut t, &mut c, 200);
        s.fm_addr(0x0E, &mut t, c);
        run(&mut s, &mut t, &mut c, 20);
        s.fm_data(0x30, &mut t, c); // rhythm on, BD
        run(&mut s, &mut t, &mut c, 200);
        let texts: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Fm).map(|p| p.text.as_str()).collect();
        assert_eq!(texts[0], "audio control = 03h: the PSG and the FM");
        assert!(texts[1].starts_with("ch1 F-number 022h"), "{texts:?}");
        assert!(texts.iter().any(|s| s.starts_with("address 30h written too soon")), "{texts:?}");
        assert!(texts.contains(&"ch1 key on: 3 (piano), A4"), "{texts:?}");
        assert!(texts.contains(&"rhythm on: BD"), "{texts:?}");
        assert!(texts.contains(&"BD hit"), "{texts:?}");
        assert!(!texts.iter().any(|s| s.starts_with("rhythm on: BD (too soon")), "{texts:?}");
    }

    #[test]
    fn save_and_restore_mid_sample_make_the_same_samples() {
        let mut a = fm(true);
        let mut t = Trace::default();
        a.control_write(3, &mut t, 0);
        a4(&mut a, &mut t);
        fm_a4(&mut a, &mut t);
        let mut c = 0;
        run(&mut a, &mut t, &mut c, 1000 + 35);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = fm(false);
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done() && b.fm.is_some());
        let mut cb = c;
        assert_eq!(run(&mut a, &mut t, &mut c, 5000), run(&mut b, &mut t, &mut cb, 5000));
    }
}
