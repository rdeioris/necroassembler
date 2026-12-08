//! One SPU voice (psx-spx, "SPU Voice Flags" and "SPU Pitch"): it plays ADPCM blocks from its
//! start address. A 4.12 pitch counter steps by PITCH (at most 4000h, scaled by the previous
//! voice's output with FM: step = PITCH * (prev + 8000h) >> 15, kept to 16 bits); bits 12+ index
//! the block's 28 samples and bits 4-11 weight the Gaussian interpolation of the last 4. At the
//! end of a block the flags act: loop start copied the block's address to LSAX when it was
//! fetched; loop end jumps to LSAX and sets ENDX, and without repeat also releases the voice at
//! level 0. With its noise bit, the voice plays the noise level instead (blocks still advance).
//! The result is scaled by the ADSR level, then by the left and right volumes (which may sweep).
//!
//! A voice never stops: psx-spx ("SPU Interrupt") says every voice keeps reading sound RAM
//! permanently. Once its release has ended (phase off, level 0) it is silent, but it still steps
//! its pitch counter, fetches blocks and follows their flags. So a finished one-shot goes on
//! looping at LSAX, setting ENDX each time round, and a silent voice passing the IRQ address
//! raises the SPU IRQ. From reset every voice sits at address 0 with pitch 0: it fetches block 0
//! once and stays there.

use super::adpcm::{decode_block, interpolate, FLAG_END, FLAG_REPEAT, FLAG_START};
use super::envelope::{Adsr, Phase, Sweep};
use crate::{PagedMem, Reader, Writer};

/// The registers of one voice, as the SPU's register file holds them.
pub struct Regs {
    pub vol: [u16; 2],
    pub pitch: u16,
    pub start: u16,
    pub adsr1: u16,
    pub adsr2: u16,
    pub repeat: u16,
}

impl Regs {
    /// Voice n's registers from the SPU's register file (16-bit words, voice n at n*8).
    pub fn of(regs: &[u16], n: usize) -> Regs {
        let r = &regs[n * 8..n * 8 + 8];
        Regs { vol: [r[0], r[1]], pitch: r[2], start: r[3], adsr1: r[4], adsr2: r[5], repeat: r[7] }
    }
}

/// The playing state of one voice.
#[derive(Clone, Default, Debug)]
pub struct Voice {
    /// Current block, in bytes.
    pub addr: u32,
    /// Pitch counter, 12 fraction bits; bits 12+ index the block's samples.
    pub counter: u32,
    pub samples: [i16; 28],
    pub hist: [i16; 2],
    /// The last 3 samples of the previous block.
    pub prev: [i16; 3],
    pub adsr: Adsr,
    pub vol: [Sweep; 2],
    /// The last sample after ADSR (what capture and FM see).
    pub out: i16,
    /// The current block is decoded.
    pub fetched: bool,
    flags: u8,
}

/// What happened to the block during a tick.
#[derive(Default, Debug)]
pub struct Fetched {
    pub endx: bool,
    /// A new LSAX (8-byte units) from a loop-start block.
    pub repeat: Option<u16>,
    /// The address of a block fetched this tick, for the IRQ check.
    pub irq_block: Option<u32>,
}

impl Voice {
    /// Starts the voice at its start address.
    pub fn key_on(&mut self, r: &Regs) {
        self.addr = (r.start as u32 * 8) & 0x7_FFF0;
        self.counter = 0;
        self.hist = [0, 0];
        self.prev = [0; 3];
        self.fetched = false;
        self.adsr.key_on();
    }

    /// Releases the voice.
    pub fn key_off(&mut self) {
        self.adsr.key_off();
    }

    fn fetch(&mut self, ram: &PagedMem, f: &mut Fetched) {
        let mut b = [0u8; 16];
        for (k, x) in b.iter_mut().enumerate() {
            *x = ram.read8((self.addr as usize + k) & 0x7_FFFF);
        }
        self.samples = decode_block(&b, &mut self.hist);
        self.flags = b[1];
        if self.flags & FLAG_START != 0 {
            f.repeat = Some((self.addr / 8) as u16);
        }
        f.irq_block = Some(self.addr);
        self.fetched = true;
    }

    /// Sample `i` of the 4 interpolated: indexes below 0 reach into the previous block.
    fn at(&self, i: i32) -> i16 {
        if i >= 0 {
            self.samples[i as usize]
        } else {
            self.prev[(3 + i) as usize]
        }
    }

    /// One sample. `ram` is sound RAM; `fm` the previous voice's `out` when this voice's FM bit
    /// is set; `noise` the noise level when its noise bit is set. Returns (left, right) and what
    /// happened to the block (ENDX, a new LSAX, the block fetched for the IRQ check).
    pub fn tick(&mut self, r: &Regs, ram: &PagedMem, fm: Option<i16>, noise: Option<i16>) -> ((i32, i32), Fetched) {
        let mut f = Fetched::default();
        if !self.fetched {
            self.fetch(ram, &mut f);
        }
        let idx = (self.counter >> 12) as i32;
        let raw = match noise {
            Some(n) => n,
            None => interpolate(
                [self.at(idx - 3), self.at(idx - 2), self.at(idx - 1), self.at(idx)],
                ((self.counter >> 4) & 0xFF) as u8,
            ),
        };
        self.adsr.tick(r.adsr1, r.adsr2);
        self.out = ((raw as i32 * self.adsr.level as i32) >> 15) as i16;
        self.vol[0].tick(r.vol[0]);
        self.vol[1].tick(r.vol[1]);
        let l = (self.out as i32 * self.vol[0].level as i32) >> 15;
        let rr = (self.out as i32 * self.vol[1].level as i32) >> 15;

        let mut step = r.pitch as u32;
        if let Some(p) = fm {
            let factor = (p as i32 + 0x8000) as i64;
            step = (((r.pitch as i16 as i64) * factor) >> 15) as u32 & 0xFFFF;
        }
        self.counter += step.min(0x4000);
        while self.counter >> 12 >= 28 {
            self.counter -= 28 << 12;
            self.prev = [self.samples[25], self.samples[26], self.samples[27]];
            if self.flags & FLAG_END != 0 {
                f.endx = true;
                self.addr = (r.repeat as u32 * 8) & 0x7_FFF0;
                if self.flags & FLAG_REPEAT == 0 {
                    self.adsr.phase = Phase::Release;
                    self.adsr.level = 0;
                }
            } else {
                self.addr = (self.addr + 16) & 0x7_FFF0;
            }
            self.fetch(ram, &mut f);
        }
        ((l, rr), f)
    }

    /// Writes the state to a save state.
    pub fn save(&self, w: &mut Writer) {
        w.u32(self.addr);
        w.u32(self.counter);
        for s in self.samples.iter().chain(&self.hist).chain(&self.prev) {
            w.u16(*s as u16);
        }
        self.adsr.save(w);
        self.vol[0].save(w);
        self.vol[1].save(w);
        w.u16(self.out as u16);
        w.bool(self.fetched);
        w.u8(self.flags);
    }

    /// Reads the state back from a save state.
    pub fn restore(&mut self, r: &mut Reader) {
        self.addr = r.u32();
        self.counter = r.u32();
        for s in self.samples.iter_mut().chain(self.hist.iter_mut()).chain(self.prev.iter_mut()) {
            *s = r.u16() as i16;
        }
        self.adsr.restore(r);
        self.vol[0].restore(r);
        self.vol[1].restore(r);
        self.out = r.u16() as i16;
        self.fetched = r.bool();
        self.flags = r.u8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::spu::adpcm::{FLAG_END, FLAG_REPEAT, FLAG_START};

    /// Sound RAM with a block at `at`: shift 0, filter 0, every nibble `n`, flags `f`.
    fn ram_with(blocks: &[(u32, u8, u8)]) -> PagedMem {
        let mut m = PagedMem::new(512 * 1024);
        for &(at, n, f) in blocks {
            m.write8(at as usize + 1, f);
            for k in 2..16 {
                m.write8(at as usize + k, n | n << 4);
            }
        }
        m
    }
    fn regs(start: u32) -> Regs {
        Regs { vol: [0x3FFF, 0x3FFF], pitch: 0x1000, start: (start / 8) as u16, adsr1: 0x0000, adsr2: 0x0000, repeat: 0 }
    }

    #[test]
    fn a_voice_plays_its_block_at_pitch_1000h_one_sample_a_tick() {
        let ram = ram_with(&[(0x1000, 1, 0), (0x1010, 1, 0)]);
        let mut v = Voice::default();
        let r = regs(0x1000);
        v.key_on(&r);
        for _ in 0..28 {
            v.tick(&r, &ram, None, None);
        }
        assert_eq!(v.addr, 0x1010, "the next block after 28 samples");
        assert!(v.out > 0, "sound once the attack has risen");
    }

    #[test]
    fn loop_end_with_repeat_jumps_to_lsax_and_sets_endx() {
        let ram = ram_with(&[(0x1000, 1, FLAG_START), (0x1010, 1, FLAG_END | FLAG_REPEAT)]);
        let mut v = Voice::default();
        let mut r = regs(0x1000);
        v.key_on(&r);
        let mut endx = false;
        for _ in 0..56 {
            let (_, f) = v.tick(&r, &ram, None, None);
            if let Some(a) = f.repeat {
                r.repeat = a;
            }
            endx |= f.endx;
        }
        assert_eq!(r.repeat, 0x1000 / 8, "loop start set LSAX");
        assert!(endx);
        assert_eq!(v.addr, 0x1000, "back to the loop");
        assert_ne!(v.adsr.phase, Phase::Off);
    }

    #[test]
    fn loop_end_without_repeat_mutes_the_voice() {
        let ram = ram_with(&[(0x1000, 1, FLAG_END)]);
        let mut v = Voice::default();
        let r = regs(0x1000);
        v.key_on(&r);
        for _ in 0..28 {
            v.tick(&r, &ram, None, None);
        }
        assert_eq!(v.adsr.phase, Phase::Release);
        assert_eq!(v.adsr.level, 0);
    }

    #[test]
    fn a_finished_voice_keeps_reading_sound_ram_in_silence() {
        // a one-shot: its end block jumps to LSAX (here the block itself) and releases at level 0;
        // psx-spx: every voice keeps reading sound RAM, so it goes on looping there, unheard
        let ram = ram_with(&[(0x1000, 1, FLAG_END)]);
        let mut v = Voice::default();
        let mut r = regs(0x1000);
        r.repeat = 0x1000 / 8;
        v.key_on(&r);
        for _ in 0..30 {
            v.tick(&r, &ram, None, None);
        }
        assert_eq!(v.adsr.phase, Phase::Off, "released and finished");
        let (mut endx, mut fetched) = (0, 0);
        for _ in 0..56 {
            let (lr, f) = v.tick(&r, &ram, None, None);
            assert_eq!(lr, (0, 0), "silent");
            endx += f.endx as u32;
            fetched += f.irq_block.is_some() as u32;
        }
        assert_eq!(v.out, 0);
        assert_eq!((endx, fetched), (2, 2), "it still reaches its end block and fetches the next");
    }

    #[test]
    fn pitch_2000h_plays_two_samples_a_tick_and_4000h_is_the_most() {
        let ram = ram_with(&[(0x1000, 1, 0)]);
        let (mut v, mut r) = (Voice::default(), regs(0x1000));
        r.pitch = 0x2000;
        v.key_on(&r);
        v.tick(&r, &ram, None, None);
        assert_eq!(v.counter, 0x2000);
        r.pitch = 0xFFFF;
        v.tick(&r, &ram, None, None);
        assert_eq!(v.counter, 0x6000);
    }

    #[test]
    fn fm_scales_the_step_by_the_previous_voice() {
        let ram = ram_with(&[(0x1000, 1, 0)]);
        let (mut v, r) = (Voice::default(), regs(0x1000));
        v.key_on(&r);
        v.tick(&r, &ram, Some(0), None); // factor 8000h: step = 1000h * 8000h >> 15 = 1000h
        assert_eq!(v.counter, 0x1000);
        v.tick(&r, &ram, Some(-0x8000), None); // factor 0: no step
        assert_eq!(v.counter, 0x1000);
    }

    #[test]
    fn noise_replaces_the_sample_but_blocks_still_play() {
        let ram = ram_with(&[(0x1000, 0, 0)]);
        let (mut v, mut r) = (Voice::default(), regs(0x1000));
        r.adsr1 = 0x0000;
        v.key_on(&r);
        for _ in 0..8 {
            v.tick(&r, &ram, None, Some(0x4000));
        }
        assert!(v.out > 0, "noise level × envelope");
    }
}
