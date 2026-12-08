//! The SPU (psx-spx, "Sound Processing Unit"): 24 voices playing ADPCM from 512 KiB of sound
//! RAM, mixed into 44.1 kHz stereo, one sample every 768 CPU cycles. Registers 1F801C00h-
//! 1F801FFFh, 16-bit: voice n at n*10h (volume L/R, pitch, start, ADSR1/2, ENVX, LSAX); 180h
//! main volume, 184h reverb volume, 188h/18Ch key on/off, 190h FM, 194h noise, 198h reverb on,
//! 19Ch ENDX, 1A2h reverb base, 1A4h IRQ address, 1A6h transfer address, 1A8h FIFO, 1AAh
//! SPUCNT, 1ACh transfer control, 1AEh SPUSTAT, 1B0h CD volume, 1B8h current main volume,
//! 1C0h-1FFh reverb configuration, 200h-25Fh current voice volumes.
//!
//! Each sample: key on/off written since the last one act; the noise steps; each voice plays
//! (voice.rs) and its output goes to the dry mix and, with its reverb bit, to the reverb input;
//! the capture buffers at 0-FFFh get CD L/R (silence: no disc) and voices 1 and 3; the reverb
//! runs every other sample (reverb.rs); the main volume (which may sweep) scales the mix.
//! The SPU IRQ (IRQ 9) fires when the IRQ address is touched by a voice's block fetch, a
//! transfer, a capture write or the reverb, with SPUCNT bits 15 and 6 set.
//!
//! Known gaps: CD audio is silence; everything in a sample happens at its last cycle.

use super::irq::Irq;
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};
use crate::json::{arr, hex, obj, str};
use envelope::{Phase, Sweep};
use noise::Noise;
use reverb::Reverb;
use transfer::Transfer;
use voice::{Regs, Voice};

pub mod adpcm;
pub mod envelope;
mod gauss;
pub mod noise;
mod reverb;
pub mod transfer;
pub mod voice;

/// CPU cycles per sample: 33 868 800 Hz / 44 100 Hz.
pub const SAMPLE_CYCLES: u64 = 768;

/// Main volume L/R (180h, 182h).
pub const MAIN_VOL: u32 = 0x180;
/// Reverb output volume L/R (184h, 186h).
pub const REVERB_VOL: u32 = 0x184;
/// Key on, voices 0-15 (188h) and 16-23 (18Ah).
pub const KON: u32 = 0x188;
/// Key off, voices 0-15 (18Ch) and 16-23 (18Eh).
pub const KOFF: u32 = 0x18C;
/// Frequency modulation by the previous voice, a bit per voice (190h).
pub const FM: u32 = 0x190;
/// Noise instead of ADPCM, a bit per voice (194h).
pub const NOISE: u32 = 0x194;
/// Voice output into the reverb, a bit per voice (198h).
pub const REVERB_ON: u32 = 0x198;
/// Voices that reached a loop end (19Ch, 19Eh).
pub const ENDX: u32 = 0x19C;
/// Reverb work area start / 8 (1A2h).
pub const REVERB_BASE: u32 = 0x1A2;
/// IRQ address / 8 (1A4h).
pub const IRQ_ADDR: u32 = 0x1A4;
/// Transfer address / 8 (1A6h).
pub const TRANSFER_ADDR: u32 = 0x1A6;
/// Data FIFO (1A8h).
pub const FIFO: u32 = 0x1A8;
/// SPUCNT (1AAh).
pub const CNT: u32 = 0x1AA;
/// Transfer control (1ACh).
pub const TRANSFER_CTRL: u32 = 0x1AC;
/// SPUSTAT (1AEh).
pub const STAT: u32 = 0x1AE;
/// CD audio volume L/R (1B0h).
pub const CD_VOL: u32 = 0x1B0;
/// Current main volume L/R (1B8h).
pub const MAIN_NOW: u32 = 0x1B8;
/// Current voice volumes, L and R per voice (200h).
pub const VOL_NOW: u32 = 0x200;

/// What the SPU did this cycle, for breakpoints (cleared at the top of each `tick`).
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct SpuHappened {
    pub irq: bool,
    /// Voices keyed on (bit n = voice n).
    pub keyon: u32,
    /// Voices that set their ENDX bit.
    pub endx: u32,
}

pub struct Spu {
    pub regs: Vec<u16>,
    pub ram: PagedMem,
    /// The sound RAM transfer: its address and FIFO.
    pub transfer: Transfer,
    /// What happened this cycle.
    pub happened: SpuHappened,
    /// The 24 voices.
    pub voices: Vec<Voice>,
    /// The main volume's sweeps, left and right.
    pub main: [Sweep; 2],
    /// The noise generator.
    pub noise: Noise,
    /// Voices that reached a loop end since their key on.
    pub endx: u32,
    /// Position (0..0x1FF) in the capture buffers.
    pub capture: u16,
    /// The SPU IRQ flag (SPUSTAT bit 6).
    pub irq_flag: bool,
    /// The last stereo sample.
    pub out: (i16, i16),
    /// The reverb unit.
    pub reverb: Reverb,
    /// Scratch: addresses the reverb touched this sample (not saved).
    touched: Vec<u32>,
    kon: u32,
    koff: u32,
}

impl Default for Spu {
    fn default() -> Self {
        Spu::new()
    }
}

impl Spu {
    pub fn new() -> Spu {
        Spu {
            regs: vec![0; 512],
            ram: PagedMem::new(512 * 1024),
            transfer: Transfer::default(),
            happened: SpuHappened::default(),
            voices: vec![Voice::default(); 24],
            main: [Sweep::default(); 2],
            noise: Noise::default(),
            endx: 0,
            capture: 0,
            irq_flag: false,
            out: (0, 0),
            reverb: Reverb::default(),
            touched: Vec::new(),
            kon: 0,
            koff: 0,
        }
    }

    /// Called every cycle; makes a stereo sample on the last cycle of each 768.
    pub fn tick(&mut self, c: u64, irq: &mut Irq, trace: &mut Trace) -> Option<(i16, i16)> {
        self.happened = SpuHappened::default();
        let mode = (self.cnt() >> 4) & 3;
        let mut touched = std::mem::take(&mut self.touched);
        touched.clear();
        self.transfer.tick(mode, c, &mut self.ram, &mut touched);
        for &a in &touched {
            self.hit_irq(a, 2, c, irq, trace);
        }
        if !touched.is_empty() {
            let what = ["", "manual write", "DMA write", "DMA read"][mode as usize];
            trace.span(Lane::Spu, c, "transfer", 1, || format!("{what} at {:05X}h", touched[0]));
        }
        self.touched = touched;
        (c % SAMPLE_CYCLES == SAMPLE_CYCLES - 1).then(|| self.sample(c, irq, trace))
    }

    pub fn read(&self, off: u32) -> u16 {
        let off = off & 0x3FE;
        match off {
            0x000..=0x17F if off & 0xF == 0xC => self.voices[off as usize / 16].adsr.level as u16,
            ENDX => self.endx as u16,
            o if o == ENDX + 2 => (self.endx >> 16) as u16,
            MAIN_NOW => self.main[0].level as u16,
            o if o == MAIN_NOW + 2 => self.main[1].level as u16,
            VOL_NOW..=0x25E => self.voices[(off - VOL_NOW) as usize / 4].vol[(off as usize / 2) & 1].level as u16,
            STAT => self.stat(),
            _ => self.regs[off as usize / 2],
        }
    }

    /// SPUSTAT: SPUCNT's low 6 bits, the IRQ flag and the capture half (bit 11, which psx-spx says
    /// works only with bit 2 or 3 of the transfer control, 1ACh, set).
    pub fn stat(&self) -> u16 {
        let cnt = self.cnt();
        let half = self.capture >= 0x100 && self.capture_on();
        (cnt & 0x3F) | (self.irq_flag as u16) << 6 | (half as u16) << 11 | self.transfer_stat()
    }

    /// Bits 2-3 of the transfer control (1ACh): without them neither SPUSTAT bit 11 nor the
    /// capture IRQs work (psx-spx, "Capture Interrupt").
    fn capture_on(&self) -> bool {
        self.regs[TRANSFER_CTRL as usize / 2] & 0xC != 0
    }

    /// The transfer bits of SPUSTAT: busy, the DMA read and write requests, and the DMA request
    /// bit (SPUCNT bit 5).
    fn transfer_stat(&self) -> u16 {
        let mode = (self.cnt() >> 4) & 3;
        let req = self.transfer.dma_request(mode);
        (self.transfer.busy(mode) as u16) << 10
            | ((req && mode == 3) as u16) << 9
            | ((req && mode == 2) as u16) << 8
            | ((self.cnt() >> 5) & 1) << 7
    }

    pub fn write(&mut self, off: u32, v: u16, c: u64, trace: &mut Trace) {
        let off = off & 0x3FE;
        let old_mode = (self.cnt() >> 4) & 3;
        self.regs[off as usize / 2] = v;
        match off {
            0x000..=0x17F if off & 0xF == 0xC => self.voices[off as usize / 16].adsr.level = v as i16,
            0x188 | 0x18A | 0x18C | 0x18E => {
                let base = if off & 2 != 0 { 16 } else { 0 };
                let on = off < 0x18C;
                let bits = (v as u32) << base & 0xFF_FFFF;
                if on {
                    self.kon |= bits;
                } else {
                    self.koff |= bits;
                }
                for b in 0..16 {
                    if v & (1 << b) != 0 {
                        let n = base + b;
                        let (pitch, start) = (self.regs[n * 8 + 2], self.regs[n * 8 + 3] as u32 * 8);
                        trace.point(Lane::Spu, c, if on { "keyon" } else { "keyoff" }, || {
                            if on {
                                format!("key on voice {n} (pitch {pitch:X}h, start {start:05X}h)")
                            } else {
                                format!("key off voice {n}")
                            }
                        });
                    }
                }
            }
            REVERB_BASE => self.reverb.cur = v as u32 * 8,
            0x1A6 => {
                if old_mode == 3 {
                    self.transfer.flush(); // what a DMA read prefetched belongs to the old address
                }
                self.transfer.addr = v as u32 * 8;
            }
            0x1A8 => self.transfer.push(v),
            0x1AA => {
                if old_mode == 3 && (v >> 4) & 3 != 3 {
                    self.transfer.flush(); // the end of a DMA read: its prefetch is dropped
                }
                if v & 0x40 == 0 {
                    self.irq_flag = false;
                }
                trace.point(Lane::Spu, c, "control", || {
                    let mode = ["off", "manual", "DMA write", "DMA read"][((v >> 4) & 3) as usize];
                    format!("SPU control {v:04X}h: transfer {mode}")
                });
            }
            _ => {}
        }
    }

    /// SPUCNT.
    pub fn cnt(&self) -> u16 {
        self.regs[CNT as usize / 2]
    }

    /// The SPU for the debugger's state JSON: control and status (with the set bits by name),
    /// volumes, transfer, masks and the 24 voices.
    pub fn state_json(&self) -> String {
        const CNT_BITS: [&str; 16] = [
            "CD in", "ext in", "CD reverb", "ext reverb", "transfer 0", "transfer 1", "irq", "reverb", "", "", "", "",
            "", "", "unmute", "enable",
        ];
        const STAT_BITS: [&str; 12] = [
            "CD in", "ext in", "CD reverb", "ext reverb", "transfer 0", "transfer 1", "irq", "dma", "dma write",
            "dma read", "busy", "second half",
        ];
        let bits = |v: u16, names: &[&str]| {
            arr((0..16)
                .rev()
                .filter(|&b| v & (1 << b) != 0 && names.get(b).is_some_and(|n| !n.is_empty()))
                .map(|b| str(names[b])))
        };
        let pair = |off: u32| {
            arr([hex(self.regs[off as usize / 2] as u32), hex(self.regs[off as usize / 2 + 1] as u32)])
        };
        let (cnt, stat) = (self.cnt(), self.stat());
        let voices = arr(self.voices.iter().enumerate().map(|(n, v)| {
            let r = Regs::of(&self.regs, n);
            obj(&[
                ("on", (v.adsr.phase != Phase::Off).to_string()),
                ("pitch", hex(r.pitch as u32)),
                ("start", hex(r.start as u32 * 8)),
                ("addr", hex(v.addr)),
                ("repeat", hex(r.repeat as u32 * 8)),
                ("phase", str(v.adsr.phase.name())),
                ("level", v.adsr.level.to_string()),
                ("vol", arr([v.vol[0].level.to_string(), v.vol[1].level.to_string()])),
                ("out", v.out.to_string()),
            ])
        }));
        obj(&[
            ("cnt", hex(cnt as u32)),
            ("stat", hex(stat as u32)),
            ("cntbits", bits(cnt, &CNT_BITS)),
            ("statbits", bits(stat, &STAT_BITS)),
            (
                "main",
                obj(&[
                    ("set", pair(MAIN_VOL)),
                    ("now", arr([self.main[0].level.to_string(), self.main[1].level.to_string()])),
                ]),
            ),
            ("reverbvol", pair(REVERB_VOL)),
            ("cdvol", pair(CD_VOL)),
            (
                "transfer",
                obj(&[
                    ("addr", hex(self.transfer.addr)),
                    ("mode", ((cnt >> 4) & 3).to_string()),
                    ("fifo", self.transfer.fifo.len().to_string()),
                ]),
            ),
            ("irqaddr", hex(self.regs[IRQ_ADDR as usize / 2] as u32 * 8)),
            ("reverbbase", hex(self.regs[REVERB_BASE as usize / 2] as u32 * 8)),
            ("endx", hex(self.endx)),
            ("noise", hex(self.mask(NOISE))),
            ("fm", hex(self.mask(FM))),
            ("reverbon", hex(self.mask(REVERB_ON))),
            ("capture", self.capture.to_string()),
            ("out", arr([self.out.0.to_string(), self.out.1.to_string()])),
            ("voices", voices),
        ])
    }

    /// A 32-bit voice mask in two registers.
    fn mask(&self, off: u32) -> u32 {
        self.regs[off as usize / 2] as u32 | (self.regs[off as usize / 2 + 1] as u32) << 16
    }

    /// Raises the SPU IRQ if the IRQ address is in `addr..addr+len` (8-byte units).
    pub fn hit_irq(&mut self, addr: u32, len: u32, c: u64, irq: &mut Irq, trace: &mut Trace) {
        let at = self.regs[IRQ_ADDR as usize / 2] as u32 * 8;
        let cnt = self.cnt();
        let hit = if len <= 8 { addr & !7 == at } else { (addr..addr + len).contains(&at) };
        if cnt & 0x8040 == 0x8040 && !self.irq_flag && hit {
            self.irq_flag = true;
            self.happened.irq = true;
            trace.point(Lane::Spu, c, "spuirq", || format!("SPU IRQ: {at:05X}h touched"));
            irq.raise(super::irq::SPU, c, trace);
        }
    }

    fn sample(&mut self, c: u64, irq: &mut Irq, trace: &mut Trace) -> (i16, i16) {
        let cnt = self.cnt();
        let (kon, koff) = (std::mem::take(&mut self.kon), std::mem::take(&mut self.koff));
        for n in 0..24 {
            if koff & (1 << n) != 0 {
                self.voices[n].key_off();
            }
            if kon & (1 << n) != 0 {
                self.voices[n].key_on(&Regs::of(&self.regs, n));
                self.endx &= !(1 << n);
                self.happened.keyon |= 1 << n;
            }
        }
        let (mut dry, mut wet) = ((0i32, 0i32), (0i32, 0i32));
        if cnt & 0x8000 != 0 {
            self.noise.tick(cnt);
            let (fm, non, eon) = (self.mask(FM) & !1, self.mask(NOISE), self.mask(REVERB_ON));
            for n in 0..24 {
                let r = Regs::of(&self.regs, n);
                let prev = if n > 0 { Some(self.voices[n - 1].out) } else { None };
                let fm_in = if fm & (1 << n) != 0 { prev } else { None };
                let noise_in = (non & (1 << n) != 0).then_some(self.noise.level);
                let ((l, rr), f) = self.voices[n].tick(&r, &self.ram, fm_in, noise_in);
                if let Some(a) = f.repeat {
                    self.regs[n * 8 + 7] = a;
                }
                if f.endx {
                    self.endx |= 1 << n;
                    self.happened.endx |= 1 << n;
                    trace.point(Lane::Spu, c, "endx", || format!("voice {n} loop end"));
                }
                if let Some(a) = f.irq_block {
                    self.hit_irq(a, 16, c, irq, trace);
                }
                dry = (dry.0 + l, dry.1 + rr);
                if eon & (1 << n) != 0 {
                    wet = (wet.0 + l, wet.1 + rr);
                }
            }
        } else {
            for v in &mut self.voices {
                v.out = 0;
            }
        }
        self.write_capture(c, irq, trace);
        let rev = self.reverb_step(wet, c, irq, trace);
        self.main[0].tick(self.regs[MAIN_VOL as usize / 2]);
        self.main[1].tick(self.regs[MAIN_VOL as usize / 2 + 1]);
        let mix = |d: i32, m: i16, r: i32| {
            let d = d.clamp(-0x8000, 0x7FFF);
            (((d * m as i32) >> 15) + r).clamp(-0x8000, 0x7FFF) as i16
        };
        let out = if cnt & 0xC000 == 0xC000 {
            (mix(dry.0, self.main[0].level, rev.0), mix(dry.1, self.main[1].level, rev.1))
        } else {
            (0, 0)
        };
        self.out = out;
        out
    }

    /// One halfword into each capture buffer: CD left and right (silence), voice 1, voice 3.
    fn write_capture(&mut self, c: u64, irq: &mut Irq, trace: &mut Trace) {
        let at = self.capture as u32 * 2;
        let v1 = self.voices[1].out as u16;
        let v3 = self.voices[3].out as u16;
        for (base, v) in [(0x000, 0), (0x400, 0), (0x800, v1), (0xC00, v3)] {
            self.ram.write16((base + at) as usize, v);
            if self.capture_on() {
                self.hit_irq(base + at, 2, c, irq, trace);
            }
        }
        self.capture = (self.capture + 1) & 0x1FF;
    }

    /// Runs the reverb on the wet mix, checking its sound RAM accesses against the SPU IRQ address.
    fn reverb_step(&mut self, wet: (i32, i32), c: u64, irq: &mut Irq, trace: &mut Trace) -> (i32, i32) {
        let mut touched = std::mem::take(&mut self.touched);
        touched.clear();
        let writes = self.cnt() & 0x80 != 0;
        self.reverb.step(&self.regs, &mut self.ram, wet, writes, &mut touched);
        for &a in &touched {
            self.hit_irq(a, 2, c, irq, trace);
        }
        self.touched = touched;
        self.reverb.out
    }

    /// Whether DMA 4's request line is up.
    pub fn dma_request(&self) -> bool {
        self.transfer.dma_request((self.cnt() >> 4) & 3)
    }

    /// A word from DMA 4 into the FIFO.
    pub fn dma_write(&mut self, w: u32) {
        self.transfer.push(w as u16);
        self.transfer.push((w >> 16) as u16);
    }

    /// A word for DMA 4 out of the FIFO.
    pub fn dma_read(&mut self) -> u32 {
        let lo = self.transfer.pop() as u32;
        lo | (self.transfer.pop() as u32) << 16
    }
}

impl Component for Spu {
    fn save(&self, w: &mut Writer) {
        self.regs.iter().for_each(|&v| w.u16(v));
        w.u32(self.kon);
        w.u32(self.koff);
        w.u32(self.endx);
        w.u16(self.capture);
        w.bool(self.irq_flag);
        w.u16(self.out.0 as u16);
        w.u16(self.out.1 as u16);
        self.voices.iter().for_each(|v| v.save(w));
        self.main[0].save(w);
        self.main[1].save(w);
        self.noise.save(w);
        self.reverb.save(w);
        self.transfer.save(w);
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.regs {
            *v = r.u16();
        }
        self.kon = r.u32();
        self.koff = r.u32();
        self.endx = r.u32();
        self.capture = r.u16();
        self.irq_flag = r.bool();
        self.out = (r.u16() as i16, r.u16() as i16);
        for v in &mut self.voices {
            v.restore(r);
        }
        self.main[0].restore(r);
        self.main[1].restore(r);
        self.noise.restore(r);
        self.reverb.restore(r);
        self.transfer.restore(r);
    }
}

#[cfg(test)]
mod tests {
    use super::envelope::Phase;
    use super::*;
    use crate::Trace;

    /// An SPU with a looping block of nibble `n` at 1000h, voice `v` set to play it.
    fn playing(v: usize, n: u8) -> (Spu, Irq, Trace) {
        let mut s = Spu::new();
        let mut t = Trace::default();
        s.ram.write8(0x1001, 0x07); // loop start + end + repeat
        for k in 2..16 {
            s.ram.write8(0x1000 + k, n | n << 4);
        }
        s.write(CNT, 0xC000, 0, &mut t); // enable, unmute
        s.write(0x180, 0x3FFF, 0, &mut t); // main volume L
        s.write(0x182, 0x3FFF, 0, &mut t);
        let b = v as u32 * 16;
        s.write(b, 0x3FFF, 0, &mut t);
        s.write(b + 2, 0x3FFF, 0, &mut t);
        s.write(b + 4, 0x1000, 0, &mut t);
        s.write(b + 6, 0x1000 / 8, 0, &mut t);
        (s, Irq::default(), t)
    }
    fn samples(s: &mut Spu, irq: &mut Irq, t: &mut Trace, n: u64) -> Vec<(i16, i16)> {
        (0..n * SAMPLE_CYCLES).filter_map(|c| s.tick(c, irq, t)).collect()
    }

    #[test]
    fn key_on_acts_at_the_next_sample_and_sound_comes_out() {
        let (mut s, mut irq, mut t) = playing(3, 1);
        s.write(0x188, 1 << 3, 0, &mut t);
        assert_eq!(s.voices[3].adsr.phase, Phase::Off, "not before the sample");
        let out = samples(&mut s, &mut irq, &mut t, 50);
        assert_ne!(s.voices[3].adsr.phase, Phase::Off);
        assert!(out.iter().any(|&(l, r)| l > 0 && r > 0));
        assert_ne!(s.read(3 * 16 + 12), 0, "ENVX reads the level");
        assert_ne!(s.read(0x200 + 3 * 4), 0, "current volume L at 1E00h + 4n");
    }

    #[test]
    fn endx_is_set_at_loop_end_and_cleared_by_key_on() {
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x188, 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 30);
        assert_eq!(s.read(0x19C) & 1, 1);
        s.write(0x188, 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 1);
        assert_eq!(s.read(0x19C) & 1, 0);
    }

    #[test]
    fn mute_and_disable_silence_the_output() {
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x188, 1, 0, &mut t);
        s.write(CNT, 0x8000, 0, &mut t); // enabled, muted
        assert!(samples(&mut s, &mut irq, &mut t, 40).iter().all(|&o| o == (0, 0)));
        assert_ne!(s.voices[0].adsr.level, 0, "the voice runs while muted");
    }

    #[test]
    fn voices_1_and_3_are_captured_sample_by_sample() {
        let (mut s, mut irq, mut t) = playing(1, 2);
        s.write(TRANSFER_CTRL, 4, 0, &mut t);
        s.write(0x188, 1 << 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 20);
        // capture position 20: the last write went to entry 19
        assert_eq!(s.ram.read16(0x800 + 19 * 2) as i16, s.voices[1].out);
        assert_eq!(s.read(STAT) & 0x800, 0, "first half");
        samples(&mut s, &mut irq, &mut t, 0x100);
        assert_ne!(s.read(STAT) & 0x800, 0, "second half");
    }

    #[test]
    fn the_capture_half_and_capture_irqs_need_transfer_control_bit_2_or_3() {
        let (mut s, mut irq, mut t) = playing(1, 2);
        s.write(REVERB_BASE, 0xFE00, 0, &mut t); // 7F000h: the reverb's accesses out of the way
        s.write(0x1A4, 0x0810 / 8, 0, &mut t); // IRQ on voice 1's capture entry 8
        s.write(CNT, 0xC04C, 0, &mut t); // SPUCNT bits 2-3 (CD and external reverb) don't count
        samples(&mut s, &mut irq, &mut t, 0x110);
        assert_eq!(s.read(STAT) & 0x800, 0, "bit 11 stays 0 with 1ACh bits 2-3 clear");
        assert_eq!(irq.stat & (1 << 9), 0, "no capture IRQ either");
        s.write(TRANSFER_CTRL, 4, 0, &mut t);
        assert_ne!(s.read(STAT) & 0x800, 0, "second half");
        samples(&mut s, &mut irq, &mut t, 0x100);
        assert_ne!(irq.stat & (1 << 9), 0, "the capture write at 810h raised it");
    }

    #[test]
    fn a_voice_fetching_the_irq_address_raises_irq_9() {
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x1A4, 0x1000 / 8, 0, &mut t);
        s.write(CNT, 0xC040, 0, &mut t);
        s.write(0x188, 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 1);
        assert_ne!(irq.stat & (1 << 9), 0);
        assert_ne!(s.read(STAT) & 0x40, 0);
        s.write(CNT, 0xC000, 0, &mut t);
        assert_eq!(s.read(STAT) & 0x40, 0, "bit 6 off acknowledges");
    }

    #[test]
    fn a_released_voice_still_raises_irq_9_passing_the_irq_address() {
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x188, 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 10);
        s.write(0x18C, 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 200);
        assert_eq!(s.voices[0].adsr.phase, Phase::Off, "the release has ended");
        assert_eq!(s.read(12), 0, "ENVX 0");
        s.write(0x1A4, 0x1000 / 8, 0, &mut t);
        s.write(CNT, 0xC040, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 30);
        assert_ne!(irq.stat & (1 << 9), 0, "the silent voice fetched its block again");
    }

    #[test]
    fn the_main_volume_scales_the_mix() {
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x188, 1, 0, &mut t);
        let full = samples(&mut s, &mut irq, &mut t, 20).last().copied().unwrap();
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x180, 0x1FFF, 0, &mut t); // half
        s.write(0x188, 1, 0, &mut t);
        let half = samples(&mut s, &mut irq, &mut t, 20).last().copied().unwrap();
        assert!((half.0 as i32 - full.0 as i32 / 2).abs() <= 2, "{half:?} {full:?}");
        assert_eq!(half.1, full.1);
    }

    #[test]
    fn save_and_restore_in_the_middle_of_a_note() {
        let (mut s, mut irq, mut t) = playing(0, 1);
        s.write(0x188, 1, 0, &mut t);
        samples(&mut s, &mut irq, &mut t, 10);
        let mut w = Writer::new();
        s.save(&mut w);
        let mut copy = Spu::new();
        copy.ram = s.ram.clone();
        copy.restore(&mut Reader::new(&w.buf));
        let a = samples(&mut s, &mut irq, &mut t, 30);
        let b = samples(&mut copy, &mut Irq::default(), &mut Trace::default(), 30);
        assert_eq!(a, b);
    }

    #[test]
    fn key_on_names_voices_and_transfers_reach_sound_ram() {
        let mut s = Spu::new();
        let mut t = Trace::on();
        s.write(3 * 16 + 4, 0x1000, 0, &mut t); // voice 3 pitch
        s.write(3 * 16 + 6, 0x0202, 0, &mut t); // voice 3 start address / 8
        s.write(0x188, 1 << 3, 1, &mut t);
        assert_eq!(t.points.last().unwrap().text, "key on voice 3 (pitch 1000h, start 01010h)");
        s.write(0x1A6, 0x0200, 2, &mut t); // transfer address / 8
        s.write(0x1A8, 0xBEEF, 2, &mut t);
        s.write(0x1AA, 0x0010, 3, &mut t); // manual write
        let mut irq = Irq::default();
        for c in 3..3 + transfer::FIFO_HALFWORD {
            s.tick(c, &mut irq, &mut t);
        }
        assert_eq!(s.ram.read16(0x1000), 0xBEEF);
        s.write(0x1AA, 0x0020, 40, &mut t);
        assert_eq!(s.read(0x1AE) & 0x3F, 0x20, "SPUSTAT follows SPUCNT");
    }

    /// Runs the transfer alone for `n` cycles from cycle `c`.
    fn transfer_cycles(s: &mut Spu, c: u64, n: u64) {
        let (mut irq, mut t) = (Irq::default(), Trace::default());
        for c in c..c + n {
            s.tick(c, &mut irq, &mut t);
        }
    }

    /// An SPU whose sound RAM holds 1000h + k at halfword k from 2000h, after a DMA read of 4
    /// halfwords there; the FIFO has refilled since (the read mode is still on).
    fn after_a_dma_read() -> Spu {
        let mut s = Spu::new();
        let mut t = Trace::default();
        for k in 0..64 {
            s.ram.write16(0x2000 + 2 * k, 0x1000 + k as u16);
        }
        s.write(0x1A6, 0x2000 / 8, 0, &mut t);
        s.write(CNT, 0x0030, 0, &mut t); // DMA read
        transfer_cycles(&mut s, 0, 40 * transfer::FIFO_HALFWORD);
        assert_eq!(s.dma_read(), 0x1001_1000);
        assert_eq!(s.dma_read(), 0x1003_1002);
        transfer_cycles(&mut s, 1000, 40 * transfer::FIFO_HALFWORD);
        assert!(!s.transfer.fifo.is_empty(), "the read mode keeps fetching");
        s
    }

    #[test]
    fn a_manual_write_after_a_dma_read_writes_only_its_own_data() {
        let mut s = after_a_dma_read();
        let mut t = Trace::default();
        s.write(CNT, 0x0000, 2000, &mut t); // stop
        s.write(0x1A6, 0x3000 / 8, 2000, &mut t);
        for k in 0..32 {
            s.write(0x1A8, 0xA000 + k, 2000, &mut t);
        }
        s.write(CNT, 0x0010, 2000, &mut t); // manual write
        transfer_cycles(&mut s, 2000, 40 * transfer::FIFO_HALFWORD);
        let got: Vec<u16> = (0..33).map(|k| s.ram.read16(0x3000 + 2 * k)).collect();
        let want: Vec<u16> = (0..32).map(|k| 0xA000 + k).chain([0]).collect();
        assert_eq!(got, want, "all 32 halfwords, none of the read's");
    }

    #[test]
    fn a_dma_read_at_a_new_address_starts_with_its_own_data() {
        let mut s = after_a_dma_read();
        let mut t = Trace::default();
        s.write(0x1A6, 0x2040 / 8, 2000, &mut t); // still in read mode: a new address
        transfer_cycles(&mut s, 2000, 40 * transfer::FIFO_HALFWORD);
        assert_eq!(s.dma_read(), 0x1021_1020);
        s.write(CNT, 0x0000, 3000, &mut t); // stop, then read again from 2000h
        s.write(0x1A6, 0x2000 / 8, 3000, &mut t);
        s.write(CNT, 0x0030, 3000, &mut t);
        transfer_cycles(&mut s, 3000, 40 * transfer::FIFO_HALFWORD);
        assert_eq!(s.dma_read(), 0x1001_1000);
    }

    #[test]
    fn a_sample_comes_every_768_cycles() {
        let mut s = Spu::new();
        let (mut irq, mut t) = (Irq::default(), Trace::default());
        let made: Vec<u64> = (0..2000).filter(|&c| s.tick(c, &mut irq, &mut t).is_some()).collect();
        assert_eq!(made, vec![767, 1535]);
    }
}
