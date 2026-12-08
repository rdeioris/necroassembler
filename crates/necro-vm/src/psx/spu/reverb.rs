//! The SPU's reverb (psx-spx, "SPU Reverb Formula"), run every other sample (22.05 kHz) on
//! that sample's input, left and right together, its output held for the next sample. It works
//! in sound RAM from the base (1A2h x 8) to the end, as a ring buffer whose position `cur`
//! moves 2 bytes a step. Every address register (x8) is relative to `cur`; `[-2]` is the
//! halfword before. Values stored are saturated to 16 bits; products are >> 15. SPUCNT bit 7
//! off turns the writes into nothing (the reads and the output still happen).
//!
//! Known gap: psx-spx's 39-tap FIR that resamples the reverb's input and output is not modelled.

use crate::{PagedMem, Reader, Writer};

/// The reverb's ring-buffer position, held output and sample parity.
#[derive(Clone, Copy, Default, Debug)]
pub struct Reverb {
    /// Current byte address in the ring buffer.
    pub cur: u32,
    /// The last output, left and right.
    pub out: (i32, i32),
    odd: bool,
}

const fn r(off: u32) -> usize {
    (off / 2) as usize
}

fn sat(v: i32) -> i16 {
    v.clamp(-0x8000, 0x7FFF) as i16
}

/// One reflection: `((input + (delay * wall >> 15) - prev) * iir >> 15) + prev`, saturated. The
/// product can pass 32 bits (full-scale values), so it is computed in i64.
fn reflect(input: i32, delay: i32, wall: i32, prev: i32, iir: i32) -> i16 {
    let sum = (input + ((delay * wall) >> 15) - prev) as i64;
    let v = ((sum * iir as i64) >> 15) + prev as i64;
    v.clamp(-0x8000, 0x7FFF) as i16
}

impl Reverb {
    /// One sample's step; computes on every other call. `touched` collects the byte addresses accessed.
    pub fn step(
        &mut self,
        regs: &[u16],
        ram: &mut PagedMem,
        input: (i32, i32),
        writes: bool,
        touched: &mut Vec<u32>,
    ) {
        self.odd = !self.odd;
        if !self.odd {
            return;
        }
        let base = (regs[r(0x1A2)] as u32 * 8).min(0x7_FFFE);
        let size = 0x80000 - base;
        let cur = self.cur.clamp(base, 0x7_FFFE);
        let addr = |off: i64| -> u32 { base + ((cur - base) as i64 + off).rem_euclid(size as i64) as u32 };
        let g = |k: u32| regs[r(k)] as i16 as i32;
        let a = |k: u32| (regs[r(k)] as u32 * 8) as i64;
        // Reads come first (psx-spx's computation order), then the writes.
        let (lapf1, rapf1, lapf2, rapf2, lsame, rsame, ldiff, rdiff, lo, ro);
        {
            let ram: &PagedMem = ram;
            let rd = |off: i64, touched: &mut Vec<u32>| -> i32 {
                let at = addr(off) & !1;
                touched.push(at);
                ram.read16(at as usize) as i16 as i32
            };
            let (lin, rin) = ((g(0x1FC) * sat(input.0) as i32) >> 15, (g(0x1FE) * sat(input.1) as i32) >> 15);
            let (wall, iir) = (g(0x1CE), g(0x1C4));
            let d_lsame = rd(a(0x1E0), touched);
            let d_rsame = rd(a(0x1E2), touched);
            let m_lsame_1 = rd(a(0x1D4) - 2, touched);
            let m_rsame_1 = rd(a(0x1D6) - 2, touched);
            let d_rdiff = rd(a(0x1F2), touched);
            let d_ldiff = rd(a(0x1F0), touched);
            let m_ldiff_1 = rd(a(0x1E4) - 2, touched);
            let m_rdiff_1 = rd(a(0x1E6) - 2, touched);
            lsame = reflect(lin, d_lsame, wall, m_lsame_1, iir);
            rsame = reflect(rin, d_rsame, wall, m_rsame_1, iir);
            ldiff = reflect(lin, d_rdiff, wall, m_ldiff_1, iir);
            rdiff = reflect(rin, d_ldiff, wall, m_rdiff_1, iir);
            let mut comb = |l: [u32; 4], touched: &mut Vec<u32>| -> i32 {
                [0x1C6, 0x1C8, 0x1CA, 0x1CC].iter().zip(l).map(|(&v, m)| (g(v) * rd(a(m), touched)) >> 15).sum()
            };
            let lout = comb([0x1D8, 0x1DC, 0x1E8, 0x1EC], touched);
            let rout = comb([0x1DA, 0x1DE, 0x1EA, 0x1EE], touched);
            let (apf1, apf2) = (a(0x1C0), a(0x1C2));
            let (v1, v2) = (g(0x1D0), g(0x1D2));
            let l1 = rd(a(0x1F4) - apf1, touched);
            let r1 = rd(a(0x1F6) - apf1, touched);
            let l2 = rd(a(0x1F8) - apf2, touched);
            let r2 = rd(a(0x1FA) - apf2, touched);
            lapf1 = sat(lout - ((v1 * l1) >> 15));
            rapf1 = sat(rout - ((v1 * r1) >> 15));
            let (lo1, ro1) = (((lapf1 as i32 * v1) >> 15) + l1, ((rapf1 as i32 * v1) >> 15) + r1);
            lapf2 = sat(lo1 - ((v2 * l2) >> 15));
            rapf2 = sat(ro1 - ((v2 * r2) >> 15));
            lo = ((lapf2 as i32 * v2) >> 15) + l2;
            ro = ((rapf2 as i32 * v2) >> 15) + r2;
        }
        let stores = [
            (a(0x1D4), lsame),
            (a(0x1D6), rsame),
            (a(0x1E4), ldiff),
            (a(0x1E6), rdiff),
            (a(0x1F4), lapf1),
            (a(0x1F6), rapf1),
            (a(0x1F8), lapf2),
            (a(0x1FA), rapf2),
        ];
        for (off, v) in stores {
            let at = addr(off) & !1;
            touched.push(at);
            if writes {
                ram.write16(at as usize, v as u16);
            }
        }
        self.out = ((sat(lo) as i32 * g(0x184)) >> 15, (sat(ro) as i32 * g(0x186)) >> 15);
        self.cur = (cur + 2).max(base);
        if self.cur >= 0x80000 {
            self.cur = base;
        }
    }

    /// Appends the state to a snapshot.
    pub fn save(&self, w: &mut Writer) {
        w.u32(self.cur);
        w.u32(self.out.0 as u32);
        w.u32(self.out.1 as u32);
        w.bool(self.odd);
    }

    /// Reads the state back from a snapshot.
    pub fn restore(&mut self, rd: &mut Reader) {
        self.cur = rd.u32();
        self.out = (rd.u32() as i32, rd.u32() as i32);
        self.odd = rd.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u16 = ((0x80000u32 - 0x1000) / 8) as u16; // a 4 KiB work area at the top of sound RAM

    fn regs() -> Vec<u16> {
        let mut r = vec![0u16; 512];
        r[0x1A2 / 2] = BASE;
        r[0x1C4 / 2] = 0x4000; // vIIR 1/2
        r[0x1CE / 2] = 0; // vWALL
        r[0x1C6 / 2] = 0x7FFF; // vCOMB1
        r[0x1D4 / 2] = 0x10; // mLSAME = 128 bytes on
        r[0x1D6 / 2] = 0x110; // mRSAME
        r[0x1D8 / 2] = 0x10; // mLCOMB1 reads where mLSAME writes
        r[0x1DA / 2] = 0x110;
        r[0x1FC / 2] = 0x7FFF; // vLIN
        r[0x1FE / 2] = 0x7FFF;
        r[0x184 / 2] = 0x7FFF; // EVOL L (register 184h)
        r[0x186 / 2] = 0x7FFF;
        r
    }

    #[test]
    fn reverb_writes_its_same_side_reflection_into_sound_ram() {
        let mut ram = PagedMem::new(512 * 1024);
        let mut rv = Reverb::default();
        let regs = regs();
        rv.cur = BASE as u32 * 8;
        rv.step(&regs, &mut ram, (0x4000, 0), true, &mut vec![]);
        // mLSAME = (Lin + 0 - 0) * vIIR >> 15 + 0 = (0x4000*0x7FFF>>15)*0x4000>>15
        let lin = (0x4000 * 0x7FFF) >> 15;
        assert_eq!(ram.read16(BASE as usize * 8 + 0x80) as i16 as i32, (lin * 0x4000) >> 15);
    }

    #[test]
    fn with_writes_off_sound_ram_is_untouched_and_the_buffer_still_moves() {
        let mut ram = PagedMem::new(512 * 1024);
        let mut rv = Reverb::default();
        rv.cur = BASE as u32 * 8;
        rv.step(&regs(), &mut ram, (0x4000, 0x4000), false, &mut vec![]);
        assert!(ram.bytes().iter().all(|&b| b == 0));
        assert_eq!(rv.cur, BASE as u32 * 8 + 2);
    }

    #[test]
    fn a_full_scale_reflection_saturates_instead_of_overflowing() {
        let mut ram = PagedMem::new(512 * 1024);
        let mut r = regs();
        let b = BASE as usize * 8;
        r[0x1CE / 2] = 0x8000; // vWALL = -1.0
        r[0x1C4 / 2] = 0x7FFF; // vIIR
        r[0x1E0 / 2] = 0x20; // dLSAME at +0x100
        ram.write16(b + 0x100, 0x8000); // the delay sample, -0x8000
        ram.write16(b + 0x80 - 2, 0x8000); // mLSAME[-2], -0x8000
        let mut rv = Reverb { cur: b as u32, ..Default::default() };
        rv.step(&r, &mut ram, (0x7FFF, 0), true, &mut vec![]);
        assert_eq!(ram.read16(b + 0x80), 0x7FFF);
    }

    #[test]
    fn the_buffer_wraps_back_to_the_base() {
        let mut ram = PagedMem::new(512 * 1024);
        let mut rv = Reverb { cur: 0x7FFFE, ..Default::default() };
        rv.step(&regs(), &mut ram, (0, 0), true, &mut vec![]);
        assert_eq!(rv.cur, BASE as u32 * 8);
    }

    #[test]
    fn touched_addresses_include_the_writes() {
        let mut ram = PagedMem::new(512 * 1024);
        let mut rv = Reverb { cur: BASE as u32 * 8, ..Default::default() };
        let mut t = vec![];
        rv.step(&regs(), &mut ram, (0, 0), true, &mut t);
        assert!(t.contains(&(BASE as u32 * 8 + 0x80)));
    }
}
