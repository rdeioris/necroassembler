//! Memory kept in 4 KB pages with a dirty bit each, so a snapshot only stores the pages written
//! since the previous one. Little-endian; callers mask addresses into range. The 68000's machines
//! (the Mega Drive, the Amiga) keep their memories in address order too, so their words go through
//! `be16` and `set_be16`.

pub const PAGE: usize = 4096;

#[derive(Clone)]
pub struct PagedMem {
    data: Vec<u8>,
    dirty: Vec<bool>,
}

impl PagedMem {
    pub fn new(len: usize) -> Self {
        PagedMem { data: vec![0; len], dirty: vec![false; len.div_ceil(PAGE)] }
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn pages(&self) -> usize {
        self.dirty.len()
    }
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
    pub fn read8(&self, a: usize) -> u8 {
        self.data[a]
    }
    pub fn read16(&self, a: usize) -> u16 {
        u16::from_le_bytes([self.data[a], self.data[a + 1]])
    }
    pub fn read32(&self, a: usize) -> u32 {
        u32::from_le_bytes(self.data[a..a + 4].try_into().unwrap())
    }
    pub fn write8(&mut self, a: usize, v: u8) {
        self.data[a] = v;
        self.dirty[a / PAGE] = true;
    }
    pub fn write16(&mut self, a: usize, v: u16) {
        self.write_slice(a, &v.to_le_bytes());
    }
    pub fn write32(&mut self, a: usize, v: u32) {
        self.write_slice(a, &v.to_le_bytes());
    }
    pub fn write_slice(&mut self, a: usize, v: &[u8]) {
        if v.is_empty() {
            return;
        }
        self.data[a..a + v.len()].copy_from_slice(v);
        for p in a / PAGE..=(a + v.len() - 1) / PAGE {
            self.dirty[p] = true;
        }
    }
    pub fn dirty_pages(&self) -> Vec<usize> {
        (0..self.dirty.len()).filter(|&p| self.dirty[p]).collect()
    }
    pub fn page(&self, i: usize) -> &[u8] {
        &self.data[i * PAGE..((i + 1) * PAGE).min(self.data.len())]
    }
    /// Puts a page back from a snapshot; it is not marked dirty.
    pub fn set_page(&mut self, i: usize, v: &[u8]) {
        let end = ((i + 1) * PAGE).min(self.data.len());
        self.data[i * PAGE..end].copy_from_slice(&v[..end - i * PAGE]);
    }
    pub fn clear_dirty(&mut self) {
        self.dirty.iter_mut().for_each(|d| *d = false);
    }
}

/// The big-endian word at `a` (even): the 68000's view of memory.
pub fn be16(m: &PagedMem, a: usize) -> u16 {
    (m.read8(a) as u16) << 8 | m.read8(a + 1) as u16
}

/// Writes a big-endian word at `a` (even), the high byte first.
pub fn set_be16(m: &mut PagedMem, a: usize, v: u16) {
    m.write8(a, (v >> 8) as u8);
    m.write8(a + 1, v as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_mark_their_page_dirty() {
        let mut m = PagedMem::new(3 * PAGE);
        m.write32(PAGE + 8, 0x1122_3344);
        assert_eq!(m.read32(PAGE + 8), 0x1122_3344);
        assert_eq!(m.read16(PAGE + 10), 0x1122);
        assert_eq!(m.read8(PAGE + 8), 0x44);
        assert_eq!(m.dirty_pages(), vec![1]);
        m.clear_dirty();
        assert!(m.dirty_pages().is_empty());
    }

    #[test]
    fn set_page_restores_without_dirtying() {
        let mut m = PagedMem::new(2 * PAGE);
        m.set_page(1, &vec![9u8; PAGE]);
        assert_eq!(m.read8(PAGE + 100), 9);
        assert!(m.dirty_pages().is_empty());
    }

    #[test]
    fn a_short_memory_has_one_short_page() {
        let mut m = PagedMem::new(1024);
        assert_eq!(m.pages(), 1);
        assert_eq!(m.page(0).len(), 1024);
        m.write_slice(1000, &[1, 2, 3]);
        assert_eq!(m.dirty_pages(), vec![0]);
    }

    #[test]
    fn be16_is_big_endian_in_address_order() {
        let mut m = PagedMem::new(16);
        set_be16(&mut m, 4, 0x1234);
        assert_eq!(m.read8(4), 0x12);
        assert_eq!(m.read8(5), 0x34);
        assert_eq!(be16(&m, 4), 0x1234);
    }
}
