//! The board's ROMs written for this project. `system.bin` and `sound.bin` are built from
//! `tests/emulator/support/neogeo_system.s` and `neogeo_sound.s` (a test checks them, and says how to rebuild
//! them); the fix tiles are font8x8's glyphs; the shrink table follows a rule.

use crate::chips::font::FONT8X8_BASIC;

/// The system ROM, from its first byte to its last used one, in the 68000's order.
pub const SYSTEM: &[u8] = include_bytes!("system.bin");
/// The MVS board's sound program.
pub const SOUND: &[u8] = include_bytes!("sound.bin");

/// The calls a program can make, and their places in the ROM's jump table (NeoGeo Development Wiki, BIOS
/// calls).
pub const CALLS: &[(&str, u32)] = &[
    ("SYSTEM_INT1", 0xC0_0438),
    ("SYSTEM_INT2", 0xC0_043E),
    ("SYSTEM_RETURN", 0xC0_0444),
    ("SYSTEM_IO", 0xC0_044A),
    ("CREDIT_CHECK", 0xC0_0450),
    ("CREDIT_DOWN", 0xC0_0456),
    ("READ_CALENDAR", 0xC0_045C),
    ("SETUP_CALENDAR", 0xC0_0462),
    ("CARD", 0xC0_0468),
    ("CARD_ERROR", 0xC0_046E),
    ("HOW_TO_PLAY", 0xC0_0474),
    ("FIX_CLEAR", 0xC0_04C2),
    ("LSP_1ST", 0xC0_04C8),
    ("MESS_OUT", 0xC0_04CE),
    ("CONTROLLER_SETUP", 0xC0_04D4),
];

/// The MVS board's fix tiles: the font, tile number = character code, in colour 1.
pub fn fix_tiles() -> Vec<u8> {
    let mut out = Vec::with_capacity(FONT8X8_BASIC.len() * 32);
    for glyph in FONT8X8_BASIC {
        for left in [4, 6, 0, 2] {
            out.extend(glyph.map(|row| (row >> left & 1) | (row >> (left + 1) & 1) << 4));
        }
    }
    out
}

/// `n`'s 4 bits the other way round: 0, 8, 4, 12, 2, ...
fn reversed(n: u8) -> u8 {
    n.reverse_bits() >> 4
}

/// The sprites' vertical shrink table: for each value `s`, the `s + 1` of 256 lines (a tile in the high half,
/// a row in the low) a sprite keeps, then $FF. SNK's isn't ours to ship and its rows aren't documented; ours
/// adds lines one at a time, a row to each tile in turn, the tiles in the order 0, 8, 4, 12, ... and the rows
/// from 8, 0, 12, 4, ... That gives every line of the wiki's one example (L0 ROM, $1B). ESTIMATE: a shrunk
/// sprite may show other rows on a console.
pub fn shrink_table() -> Vec<u8> {
    let line = |k: usize| reversed(k as u8 & 15) << 4 | reversed((k >> 4) as u8) ^ 8;
    let mut out = vec![0xFF; 0x1_0000];
    let mut kept: Vec<u8> = Vec::with_capacity(256);
    for s in 0..256 {
        let l = line(s);
        kept.insert(kept.partition_point(|&k| k < l), l);
        out[s << 8..][..kept.len()].copy_from_slice(&kept);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shrink_table_gives_the_wikis_example() {
        let t = shrink_table();
        let t = &t[0x1B00..0x1C00];
        assert_eq!(t[..3], [0x00, 0x08, 0x10]);
        assert_eq!(t[26..30], [0xE8, 0xF8, 0xFF, 0xFF]);
    }

    #[test]
    fn each_value_keeps_one_line_more() {
        let t = shrink_table();
        for (s, table) in t.chunks(256).enumerate() {
            assert!(table[..=s].is_sorted_by(|a, b| a < b), "{s:02X}: in order, each once");
            assert!(table[s + 1..].iter().all(|&b| b == 0xFF), "{s:02X}: padded");
        }
        assert!((0..=255).eq(t[0xFF00..].iter().copied()), "full size keeps them all");
    }

    #[test]
    fn the_fix_tiles_are_the_cartridges_own_font() {
        assert_eq!(fix_tiles(), include_bytes!("../../../../necroassembler/src/platform/neogeo_font.bin"));
    }
}
