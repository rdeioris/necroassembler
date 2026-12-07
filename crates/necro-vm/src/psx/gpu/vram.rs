//! VRAM: 1024x512 16-bit pixels (bit 15 is the mask bit, then 5 bits each of blue, green, red),
//! kept in a PagedMem so a snapshot stores only the pages drawing touched. Coordinates wrap, as
//! on the hardware: x at 1024, y at 512.

use crate::PagedMem;

pub const WIDTH: i32 = 1024;
pub const HEIGHT: i32 = 512;

/// The byte offset of pixel (x, y), wrapped.
pub fn at(x: i32, y: i32) -> usize {
    (((y & (HEIGHT - 1)) * WIDTH + (x & (WIDTH - 1))) * 2) as usize
}

pub fn get(v: &PagedMem, x: i32, y: i32) -> u16 {
    v.read16(at(x, y))
}

pub fn set(v: &mut PagedMem, x: i32, y: i32, p: u16) {
    v.write16(at(x, y), p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_wrap() {
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(1024, 512), 0);
        assert_eq!(at(-1, 0), 1023 * 2);
        assert_eq!(at(3, 2), (2 * 1024 + 3) * 2);
    }
}
