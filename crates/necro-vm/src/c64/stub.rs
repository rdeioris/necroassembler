//! The stub ROMs: what the C64 runs when it isn't given Commodore's. They were written for this
//! project. Only the KERNAL ($E000-$FFFF) has code; the BASIC ROM ($A000-$BFFF) is 8 KB of $00;
//! the character ROM is font8x8 laid out in the C64's screen codes (`chargen`).
//!
//! **The KERNAL stub** sets the hardware up as the KERNAL leaves it when BASIC runs a program, then
//! jumps to the program: the 6510's port ($01 = $37, then $00 = $2F: the data first, so the ROMs
//! stay in when the lines become outputs), the CIAs (no NMI; CIA 1's timer A
//! at $4025, continuous, its IRQ on: about 60 IRQs a second, the keyboard's ports; CIA 2's port A
//! with the VIC's bank 0), the VIC-II's registers (the KERNAL's values: screen at $0400, the upper
//! case characters, light blue border, blue background), a silent SID, the screen cleared to light
//! blue spaces, and the RAM vectors CINV, CBINV and NMINV ($0314-$0319). Then CLI and a `JMP` to
//! the program's start, which the machine patches in (`kernal`): the `SYS` address of the BASIC
//! line at $0801, or the load address.
//!
//! The interrupt entries do what the KERNAL's are documented to do: IRQ and BRK push A, X and Y,
//! look at the pushed B flag and go through CBINV (BRK) or CINV (IRQ); NMI goes through NMINV. So a
//! program's handler ends as the KERNAL's own ($EA81) does, pulling Y, X and A before its RTI. The
//! default CINV handler acknowledges CIA 1 and returns that way; CBINV's returns (a BRK goes on
//! after its padding byte); NMINV's acknowledges CIA 2 and returns. The KERNAL's jump table
//! ($FF81-$FFF5) is all RTS: a program calling a KERNAL routine gets nothing done, but goes on. The
//! rest of the 8 KB is $00. Its source, in necroassembler's syntax (`necro -t 6502`):
//!
//! ```text
//! .org $FE00
//! reset:
//!     SEI
//!     CLD
//!     LDX #$FF
//!     TXS                     ; S = $FF
//!     LDA #$37
//!     STA $01                 ; BASIC, the I/O and the KERNAL in; the cassette's motor off...
//!     LDA #$2F
//!     STA $00                 ; ...once bits 0-3 and 5 of the 6510's port are outputs
//!     LDA #$7F
//!     STA $DC0D               ; no CIA 1 interrupt...
//!     STA $DD0D               ; ...nor CIA 2 NMI
//!     LDA $DC0D               ; and none pending
//!     LDA $DD0D
//!     LDA #$08
//!     STA $DC0F               ; the timers stopped (one-shot), but CIA 1's timer A
//!     STA $DD0E
//!     STA $DD0F
//!     LDX #$00
//!     STX $DC03               ; CIA 1 port B: inputs (the keyboard's rows)
//!     STX $DD03               ; CIA 2 port B: inputs (the user port)
//!     DEX
//!     STX $DC02               ; CIA 1 port A: outputs (the keyboard's columns)
//!     LDA #$7F
//!     STA $DC00               ; column 7 driven low
//!     LDA #$07
//!     STA $DD00               ; VIC bank 0, RS-232 TXD high, the serial lines released
//!     LDA #$3F
//!     STA $DD02
//!     LDA #$25
//!     STA $DC04
//!     LDA #$40
//!     STA $DC05               ; CIA 1 timer A: $4025, about 60 IRQs a second
//!     LDA #$81
//!     STA $DC0D               ; its IRQ on
//!     LDA #$11
//!     STA $DC0E               ; loaded and started, continuous
//!     LDX #$2E
//! vic:
//!     LDA vic_regs,X          ; the VIC-II's registers $D000-$D02E
//!     STA $D000,X
//!     DEX
//!     BPL vic
//!     LDA #$00
//!     LDX #$18
//! sid:
//!     STA $D400,X             ; the SID's registers: silent
//!     DEX
//!     BPL sid
//!     INX                     ; X = 0
//! clear:
//!     LDA #$20                ; the screen: spaces...
//!     STA $0400,X
//!     STA $0500,X
//!     STA $0600,X
//!     STA $06E8,X
//!     LDA #$0E                ; ...in light blue
//!     STA $D800,X
//!     STA $D900,X
//!     STA $DA00,X
//!     STA $DAE8,X
//!     INX
//!     BNE clear
//!     LDX #$05
//! vectors:
//!     LDA ram_vectors,X       ; CINV, CBINV and NMINV
//!     STA $0314,X
//!     DEX
//!     BPL vectors
//!     CLI
//!     JMP $0801               ; the program's start, patched in
//! irq_entry:
//!     PHA                     ; A, X and Y pushed, as the KERNAL does
//!     TXA
//!     PHA
//!     TYA
//!     PHA
//!     TSX
//!     LDA $0104,X             ; the P the interrupt pushed
//!     AND #$10
//!     BEQ irq                 ; B clear: an IRQ
//!     JMP ($0316)             ; B set: BRK, through CBINV
//! irq:
//!     JMP ($0314)             ; through CINV
//! irq_default:
//!     LDA $DC0D               ; CIA 1's interrupt acknowledged
//! irq_return:
//!     PLA                     ; Y, X and A pulled back
//!     TAY
//!     PLA
//!     TAX
//!     PLA
//!     RTI
//! nmi_entry:
//!     SEI
//!     JMP ($0318)             ; through NMINV
//! nmi_default:
//!     PHA
//!     LDA $DD0D               ; CIA 2's interrupt acknowledged
//!     PLA
//!     RTI
//! ram_vectors:
//!     .dw irq_default, irq_return, nmi_default
//! vic_regs:
//!     .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
//!     .db $00, $1B, $00, $00, $00, $00, $08, $00, $14, $0F, $00, $00, $00, $00, $00, $00
//!     .db $0E, $06, $01, $02, $03, $04, $00, $01, $02, $03, $04, $05, $06, $07, $0C
//! .org $FFFA
//!     .dw nmi_entry, reset, irq_entry   ; NMI, RESET, IRQ/BRK
//! ```
//!
//! (The jump table's RTSs are filled in by `kernal`; `tests` checks the bytes against the listing.)
//!
//! **The character ROM** (4 KB, a glyph's 8 rows top first, bit 7 the leftmost dot) holds the two
//! sets, each 128 glyphs and their reverse (all bits inverted) at +128:
//! - the upper case set ($000-$7FF): screen code 0 `@`, 1-26 `A`-`Z`, 27 `[`, 28 a pound sign, 29
//!   `]`, 30 an up arrow, 31 a left arrow, 32-63 the ASCII characters of the same codes (space,
//!   punctuation, the digits); 64-127 are the graphics characters;
//! - the lower case set ($800-$FFF): 1-26 `a`-`z` and 65-90 `A`-`Z`, the rest as the first set.
//!
//! The letters, digits and punctuation are font8x8's (`chips::font`). Of the graphics characters
//! only a few simple ones are drawn: $40 a horizontal line, $42 and $5D a vertical line, $51 a disc,
//! $57 a circle, $5B a cross, $61 the left half, $62 the lower half, $66 a checkerboard. The others
//! are blank.

use crate::chips::font;

/// The ROMs' sizes.
pub const KERNAL_SIZE: usize = 0x2000;
pub const BASIC_SIZE: usize = 0x2000;
pub const CHARGEN_SIZE: usize = 0x1000;

/// Where the code starts, from $E000.
const CODE: usize = 0x1E00;
/// The JMP to the program's start: its operand, from $E000.
const START_OPERAND: usize = CODE + 0x97;
/// The KERNAL's jump table, from $E000: $FF81-$FFF5.
const JUMP_TABLE: std::ops::Range<usize> = 0x1F81..0x1FF6;

/// The entries, for the tests and the debugger.
pub const RESET: u16 = 0xFE00;
pub const IRQ_ENTRY: u16 = 0xFE99;
pub const IRQ_DEFAULT: u16 = 0xFEAC;
pub const IRQ_RETURN: u16 = 0xFEAF;
pub const NMI_ENTRY: u16 = 0xFEB5;
pub const NMI_DEFAULT: u16 = 0xFEB9;
/// The address the program's start is jumped to from.
pub const START_JUMP: u16 = 0xFE96;

/// The code at $FE00, up to the vectors.
const BYTES: [u8; 0xF4] = [
    0x78, 0xD8, 0xA2, 0xFF, 0x9A, 0xA9, 0x37, 0x85, 0x01, 0xA9, 0x2F, 0x85, 0x00, 0xA9, 0x7F, 0x8D,
    0x0D, 0xDC, 0x8D, 0x0D, 0xDD, 0xAD, 0x0D, 0xDC, 0xAD, 0x0D, 0xDD, 0xA9, 0x08, 0x8D, 0x0F, 0xDC,
    0x8D, 0x0E, 0xDD, 0x8D, 0x0F, 0xDD, 0xA2, 0x00, 0x8E, 0x03, 0xDC, 0x8E, 0x03, 0xDD, 0xCA, 0x8E,
    0x02, 0xDC, 0xA9, 0x7F, 0x8D, 0x00, 0xDC, 0xA9, 0x07, 0x8D, 0x00, 0xDD, 0xA9, 0x3F, 0x8D, 0x02,
    0xDD, 0xA9, 0x25, 0x8D, 0x04, 0xDC, 0xA9, 0x40, 0x8D, 0x05, 0xDC, 0xA9, 0x81, 0x8D, 0x0D, 0xDC,
    0xA9, 0x11, 0x8D, 0x0E, 0xDC, 0xA2, 0x2E, 0xBD, 0xC5, 0xFE, 0x9D, 0x00, 0xD0, 0xCA, 0x10, 0xF7,
    0xA9, 0x00, 0xA2, 0x18, 0x9D, 0x00, 0xD4, 0xCA, 0x10, 0xFA, 0xE8, 0xA9, 0x20, 0x9D, 0x00, 0x04,
    0x9D, 0x00, 0x05, 0x9D, 0x00, 0x06, 0x9D, 0xE8, 0x06, 0xA9, 0x0E, 0x9D, 0x00, 0xD8, 0x9D, 0x00,
    0xD9, 0x9D, 0x00, 0xDA, 0x9D, 0xE8, 0xDA, 0xE8, 0xD0, 0xE1, 0xA2, 0x05, 0xBD, 0xBF, 0xFE, 0x9D,
    0x14, 0x03, 0xCA, 0x10, 0xF7, 0x58, 0x4C, 0x01, 0x08, 0x48, 0x8A, 0x48, 0x98, 0x48, 0xBA, 0xBD,
    0x04, 0x01, 0x29, 0x10, 0xF0, 0x03, 0x6C, 0x16, 0x03, 0x6C, 0x14, 0x03, 0xAD, 0x0D, 0xDC, 0x68,
    0xA8, 0x68, 0xAA, 0x68, 0x40, 0x78, 0x6C, 0x18, 0x03, 0x48, 0xAD, 0x0D, 0xDD, 0x68, 0x40, 0xAC,
    0xFE, 0xAF, 0xFE, 0xB9, 0xFE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1B, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x14, 0x0F, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x0E, 0x06, 0x01, 0x02, 0x03, 0x04, 0x00, 0x01, 0x02, 0x03, 0x04,
    0x05, 0x06, 0x07, 0x0C,
];

/// The 8 KB KERNAL image for a program that starts at `start`.
pub fn kernal(start: u16) -> Vec<u8> {
    let mut r = vec![0; KERNAL_SIZE];
    r[CODE..CODE + BYTES.len()].copy_from_slice(&BYTES);
    r[START_OPERAND..START_OPERAND + 2].copy_from_slice(&start.to_le_bytes());
    r[JUMP_TABLE].fill(0x60);
    for (i, v) in [NMI_ENTRY, RESET, IRQ_ENTRY].into_iter().enumerate() {
        r[KERNAL_SIZE - 6 + 2 * i..][..2].copy_from_slice(&v.to_le_bytes());
    }
    r
}

/// The empty BASIC ROM.
pub fn basic() -> Vec<u8> {
    vec![0; BASIC_SIZE]
}

/// A font8x8 glyph (bit 0 leftmost) in the C64's order (bit 7 leftmost).
fn ascii(c: u8) -> [u8; 8] {
    font::glyph(c).map(u8::reverse_bits)
}

/// The glyphs font8x8 hasn't, and the graphics characters drawn.
fn drawn(code: u8) -> [u8; 8] {
    match code {
        28 => [0x1C, 0x22, 0x20, 0x78, 0x20, 0x20, 0x7E, 0x00], // pound
        30 => [0x10, 0x38, 0x54, 0x10, 0x10, 0x10, 0x10, 0x00], // up arrow
        31 => [0x00, 0x20, 0x40, 0xFE, 0x40, 0x20, 0x00, 0x00], // left arrow
        0x40 => [0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00],
        0x42 | 0x5D => [0x18; 8],
        0x51 => [0x3C, 0x7E, 0xFF, 0xFF, 0xFF, 0xFF, 0x7E, 0x3C],
        0x57 => [0x3C, 0x42, 0x81, 0x81, 0x81, 0x81, 0x42, 0x3C],
        0x5B => [0x18, 0x18, 0x18, 0xFF, 0x18, 0x18, 0x18, 0x18],
        0x61 => [0xF0; 8],
        0x62 => [0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF],
        0x66 => [0xCC, 0xCC, 0x33, 0x33, 0xCC, 0xCC, 0x33, 0x33],
        _ => [0; 8],
    }
}

/// Screen code `code` (0-127) of the upper case set (`lower` false) or the lower case one.
fn glyph(code: u8, lower: bool) -> [u8; 8] {
    match code {
        0 => ascii(b'@'),
        1..=26 if lower => ascii(b'a' + code - 1),
        1..=26 => ascii(b'A' + code - 1),
        27 => ascii(b'['),
        29 => ascii(b']'),
        32..=63 => ascii(code),
        65..=90 if lower => ascii(b'A' + code - 65),
        _ => drawn(code),
    }
}

/// The 4 KB character ROM.
pub fn chargen() -> Vec<u8> {
    let mut r = Vec::with_capacity(CHARGEN_SIZE);
    for lower in [false, true] {
        for reverse in [0x00, 0xFF] {
            for code in 0..128 {
                r.extend(glyph(code, lower).map(|b| b ^ reverse));
            }
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use necroassembler::assemble_str;
    use necroassembler::source::NoFs;

    /// The source in the module doc, assembled for the plain 6502, is the image's code and vectors.
    #[test]
    fn the_bytes_are_the_documented_source() {
        let src: String = include_str!("stub.rs")
            .lines()
            .skip_while(|l| *l != "//! ```text")
            .skip(1)
            .take_while(|l| *l != "//! ```")
            .filter_map(|l| l.strip_prefix("//! ").or(l.strip_prefix("//!")))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(src.starts_with(".org $FE00\n"), "{src}");
        let out = assemble_str(&src, "6502", &NoFs).unwrap_or_else(|f| panic!("{}", f.render()));
        let r = kernal(0x0801);
        assert_eq!(&out.bytes[..BYTES.len()], &r[CODE..CODE + BYTES.len()]);
        assert_eq!(&out.bytes[out.bytes.len() - 6..], &r[KERNAL_SIZE - 6..]);
        assert_eq!(out.bytes.len(), BYTES.len() + 6);
        // the code ends before the jump table
        assert!(CODE + BYTES.len() <= JUMP_TABLE.start);
    }

    #[test]
    fn the_start_is_patched_in_and_the_entries_are_where_named() {
        let r = kernal(0xC000);
        let at = |a: u16| r[a as usize - 0xE000];
        assert_eq!([at(START_JUMP), at(START_JUMP + 1), at(START_JUMP + 2)], [0x4C, 0x00, 0xC0]);
        assert_eq!(at(RESET), 0x78, "SEI");
        assert_eq!(at(IRQ_ENTRY), 0x48, "PHA");
        assert_eq!(at(IRQ_DEFAULT), 0xAD, "LDA $DC0D");
        assert_eq!(at(IRQ_RETURN), 0x68, "PLA");
        assert_eq!(at(NMI_ENTRY), 0x78, "SEI");
        assert_eq!(at(NMI_DEFAULT), 0x48, "PHA");
        assert_eq!((at(0xFFD2), at(0xFF81), at(0xFFF5), at(0xFFF6)), (0x60, 0x60, 0x60, 0x00));
        assert_eq!(&r[KERNAL_SIZE - 6..], &[0xB5, 0xFE, 0x00, 0xFE, 0x99, 0xFE]);
    }

    #[test]
    fn the_character_rom_is_in_screen_codes() {
        let c = chargen();
        assert_eq!(c.len(), CHARGEN_SIZE);
        let g = |set: usize, code: usize| &c[set * 0x800 + code * 8..][..8];
        // A, bit 7 leftmost: font8x8's rows reversed
        assert_eq!(g(0, 1), font::glyph(b'A').map(u8::reverse_bits));
        assert_eq!(g(0, 0x30), ascii(b'0'));
        assert_eq!(g(0, 0x20), [0; 8], "space");
        assert_eq!(g(0, 0xA0), [0xFF; 8], "reverse space");
        assert_eq!(g(0, 0x81), ascii(b'A').map(|b| !b));
        assert_eq!(g(1, 1), ascii(b'a'));
        assert_eq!(g(1, 65), ascii(b'A'));
        assert_eq!(g(0, 65), [0; 8], "a graphics character not drawn");
        assert_eq!(g(1, 0x5D), g(0, 0x5D));
        assert_eq!(g(1, 0x51), ascii(b'Q'));
    }
}
