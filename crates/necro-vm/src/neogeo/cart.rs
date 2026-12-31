//! The cartridge: a `.neo` file (a 4 KB header, then the P, S, M, V1, V2 and C ROMs) taken apart. The ROMs
//! are shared, not copied, and no snapshot has them; which P bank is at $200000 is the only state.

use crate::{Component, Reader, Writer};
use std::sync::Arc;

const HEADER: usize = 0x1000;
const MB: usize = 0x10_0000;
/// The program's own header, in P.
const NEO_GEO: usize = 0x100;
const USER: usize = 0x122;

#[derive(Clone)]
pub struct Cart {
    /// The 68000's program, in its byte order.
    pub p: Arc<[u8]>,
    pub s: Arc<[u8]>,
    pub m: Arc<[u8]>,
    /// ADPCM-A's samples, and ADPCM-B's (the same ROM when the file has no V2).
    pub v1: Arc<[u8]>,
    pub v2: Arc<[u8]>,
    /// The sprite tiles, C1's and C2's bytes alternating.
    pub c: Arc<[u8]>,
    pub name: String,
    pub maker: String,
    /// The 1 MB bank of P at $200000, 0 the one after the first MB.
    pub bank: u8,
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

impl Cart {
    pub fn new(neo: &[u8]) -> Result<Cart, String> {
        if neo.len() < HEADER || &neo[..3] != b"NEO" {
            return Err("this isn't a .neo file".into());
        }
        let size = |n: usize| u32::from_le_bytes(neo[4 + n * 4..8 + n * 4].try_into().unwrap()) as usize;
        let sizes: [usize; 6] = std::array::from_fn(size);
        let total = sizes.iter().fold(HEADER as u64, |t, &s| t + s as u64);
        if (neo.len() as u64) < total {
            return Err(format!(
                "the .neo file is cut short: its header adds up to {total} bytes, it has {}",
                neo.len()
            ));
        }
        let mut at = HEADER;
        let mut area = |n: usize| {
            at += sizes[n];
            &neo[at - sizes[n]..at]
        };
        let [p, s, m, v1, v2, c]: [&[u8]; 6] = std::array::from_fn(&mut area);
        let p: Vec<u8> = p.as_chunks().0.iter().flat_map(|[a, b]| [*b, *a]).collect();
        if p.get(NEO_GEO..NEO_GEO + 7) != Some(b"NEO-GEO") {
            return Err("the P ROM has no Neo Geo header at $100 (.cartridge writes it)".into());
        }
        if p.get(USER..USER + 2) != Some(&[0x4E, 0xF9]) {
            return Err("the header has no USER entry: a jmp at $122".into());
        }
        let v1: Arc<[u8]> = v1.into();
        Ok(Cart {
            p: p.into(),
            s: s.into(),
            m: m.into(),
            v2: if v2.is_empty() { v1.clone() } else { v2.into() },
            v1,
            c: c.into(),
            name: text(&neo[0x2C..0x4D]),
            maker: text(&neo[0x4D..0x5E]),
            bank: 0,
        })
    }

    /// The banks P has after its first MB.
    pub fn banks(&self) -> usize {
        self.p.len().saturating_sub(MB).div_ceil(MB)
    }

    /// The offset in P of the 68000's address `addr`, in either of P's areas.
    pub fn offset(&self, addr: u32) -> Option<usize> {
        let o = match addr {
            0..=0x0F_FFFF => addr as usize,
            0x20_0000..=0x2F_FFFF if self.banks() > 0 => (1 + self.bank as usize) * MB + (addr as usize & (MB - 1)),
            _ => return None,
        };
        (o < self.p.len()).then_some(o)
    }

    /// A write to the bank register; the lines a board doesn't use are ignored.
    pub fn select(&mut self, v: u8) {
        let banks = self.banks();
        if banks > 0 {
            self.bank = (v as usize & (banks.next_power_of_two() - 1)) as u8;
        }
    }
}

impl Component for Cart {
    fn save(&self, w: &mut Writer) {
        w.u8(self.bank);
    }
    fn restore(&mut self, r: &mut Reader) {
        self.bank = r.u8();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A `.neo` file with this P ROM (in the 68000's order; its header added) and the other ROMs.
    pub fn neo(p: &[u8], s: &[u8], m: &[u8], v: &[u8], c: &[u8]) -> Vec<u8> {
        let mut p = p.to_vec();
        p.resize(p.len().max(0x200).next_multiple_of(2), 0);
        p[NEO_GEO..NEO_GEO + 7].copy_from_slice(b"NEO-GEO");
        if p[USER] == 0 {
            p[USER..USER + 6].copy_from_slice(&[0x4E, 0xF9, 0, 0, 2, 0]);
        }
        let mut out = vec![0u8; HEADER];
        out[..4].copy_from_slice(b"NEO\x01");
        for (n, len) in [p.len(), s.len(), m.len(), v.len(), 0, c.len()].into_iter().enumerate() {
            out[4 + n * 4..8 + n * 4].copy_from_slice(&(len as u32).to_le_bytes());
        }
        out[0x2C..0x30].copy_from_slice(b"Test");
        out.extend(p.chunks(2).flat_map(|w| [w[1], w[0]]));
        for area in [s, m, v, c] {
            out.extend_from_slice(area);
        }
        out
    }

    #[test]
    fn a_neo_file_is_taken_apart() {
        let mut p = vec![0u8; 0x400];
        p[0x200..0x204].copy_from_slice(&[1, 2, 3, 4]);
        let c = Cart::new(&neo(&p, &[5; 32], &[6; 16], &[7; 256], &[8; 128])).unwrap();
        assert_eq!(c.p[0x200..0x204], [1, 2, 3, 4], "P in the 68000's order");
        assert_eq!((c.s.len(), c.m.len(), c.v1.len(), c.c.len()), (32, 16, 256, 128));
        assert!(Arc::ptr_eq(&c.v1, &c.v2), "one V ROM for both ADPCMs");
        assert_eq!((c.name.as_str(), c.maker.as_str()), ("Test", ""));
    }

    #[test]
    fn a_damaged_file_says_what_is_wrong() {
        let good = neo(&[], &[0; 32], &[0; 16], &[], &[]);
        let bad = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut n = good.clone();
            f(&mut n);
            Cart::new(&n).err().expect("an error")
        };
        assert!(Cart::new(&good).is_ok());
        assert!(bad(&|n| n[0] = b'X').contains(".neo"));
        assert!(bad(&|n| n.truncate(100)).contains(".neo"));
        assert!(bad(&|n| n.truncate(n.len() - 1)).contains("cut short"));
        assert!(bad(&|n| n[4..8].fill(0xFF)).contains("cut short"));
        assert!(bad(&|n| n[HEADER + NEO_GEO] = 0).contains("$100"));
        assert!(bad(&|n| n[HEADER + USER] = 0).contains("USER"));
    }

    #[test]
    fn the_banks_follow_the_first_megabyte() {
        let mut c = Cart::new(&neo(&vec![0; 3 * MB], &[], &[], &[], &[])).unwrap();
        assert_eq!(c.banks(), 2);
        assert_eq!(c.offset(0x1234), Some(0x1234));
        assert_eq!(c.offset(0x20_0010), Some(0x10_0010));
        c.select(1);
        assert_eq!(c.offset(0x20_0010), Some(0x20_0010));
        c.select(2);
        assert_eq!(c.bank, 0, "the board has one bank line");
        assert_eq!(c.offset(0x10_0000), None);
        let mut small = Cart::new(&neo(&[], &[], &[], &[], &[])).unwrap();
        small.select(1);
        assert_eq!((small.banks(), small.bank, small.offset(0x20_0000)), (0, 0, None));
        assert_eq!(small.offset(0x200), None, "past its end");
    }
}
