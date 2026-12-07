//! The 4 KB instruction cache: 256 lines of 4 words, direct-mapped, with a tag per line and a
//! valid bit per word. A miss fills the line from the missed word to its end. KUSEG and KSEG0
//! are cached when the cache control register (FFFE0130h) has bit 11 set; KSEG1 never is.
//! Stores with Status.IsC set (cache isolation, used by the BIOS to flush) invalidate the line.

use crate::{Component, Reader, Writer};

pub fn cached(pc: u32, cache_ctrl: u32) -> bool {
    pc < 0xA000_0000 && cache_ctrl & (1 << 11) != 0
}

pub struct ICache {
    tags: Vec<u32>,
    valid: Vec<u8>,
    data: Vec<u32>,
}

fn split(pc: u32) -> (usize, u32, usize) {
    let p = pc & 0x1FFF_FFFF;
    (((p >> 4) & 0xFF) as usize, p >> 12, ((p >> 2) & 3) as usize)
}

impl ICache {
    pub fn new() -> ICache {
        ICache { tags: vec![0; 256], valid: vec![0; 256], data: vec![0; 1024] }
    }
    pub fn hit(&self, pc: u32) -> bool {
        let (l, t, w) = split(pc);
        self.tags[l] == t && self.valid[l] & (1 << w) != 0
    }
    pub fn word(&self, pc: u32) -> u32 {
        let (l, _, w) = split(pc);
        self.data[l * 4 + w]
    }
    /// Stores `words` from `pc` on, within its line.
    pub fn fill(&mut self, pc: u32, words: &[u32]) {
        let (l, t, w) = split(pc);
        if self.tags[l] != t {
            self.tags[l] = t;
            self.valid[l] = 0;
        }
        for (k, &v) in words.iter().enumerate().take(4 - w) {
            self.data[l * 4 + w + k] = v;
            self.valid[l] |= 1 << (w + k);
        }
    }
    pub fn invalidate(&mut self, addr: u32) {
        let (l, _, _) = split(addr);
        self.valid[l] = 0;
    }
}

impl Component for ICache {
    fn save(&self, w: &mut Writer) {
        self.tags.iter().for_each(|&v| w.u32(v));
        w.bytes(&self.valid);
        self.data.iter().for_each(|&v| w.u32(v));
    }
    fn restore(&mut self, r: &mut Reader) {
        for v in &mut self.tags {
            *v = r.u32();
        }
        self.valid = r.bytes().to_vec();
        for v in &mut self.data {
            *v = r.u32();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_fill_from_the_missed_word_to_the_end() {
        let mut c = ICache::new();
        assert!(!c.hit(0x8001_0004));
        c.fill(0x8001_0004, &[11, 22, 33]);
        assert!(c.hit(0x8001_0004) && c.hit(0x8001_000C));
        assert!(!c.hit(0x8001_0000), "the word before the miss is not filled");
        assert_eq!(c.word(0x8001_0008), 22);
        assert!(!c.hit(0x8002_0004), "same line, other tag");
        c.invalidate(0x8001_0000);
        assert!(!c.hit(0x8001_0004));
    }

    #[test]
    fn only_kuseg_and_kseg0_are_cached_when_enabled() {
        assert!(cached(0x8001_0000, 1 << 11));
        assert!(cached(0x0001_0000, 1 << 11));
        assert!(!cached(0xA001_0000, 1 << 11));
        assert!(!cached(0x8001_0000, 0));
    }
}
