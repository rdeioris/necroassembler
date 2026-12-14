//! The stub ROM: what the Apple II runs at $D000-$FFFF when it isn't given Apple's ROM. It was
//! written for this project and does the least a program loaded by `BLOAD` expects of the Monitor:
//! the text mode with page 1, a blank text page, the stack at $01FF, then a jump to the program's
//! load address, which the machine patches in (`rom`). Every interrupt vector (IRQ/BRK, NMI) leads
//! to a `JMP *` trap, so a stray BRK stops in a loop the debugger shows. The rest of the 12 KB is
//! $00. Its source, in necroassembler's syntax (`necro -t 6502`):
//!
//!     .org $FF00
//!     reset:
//!         CLD
//!         LDX #$FF
//!         TXS                     ; S = $FF
//!         BIT $C051               ; TXTSET: text...
//!         BIT $C052               ; MIXCLR: ...the whole screen...
//!         BIT $C054               ; LOWSCR: ...page 1
//!         BIT $C056               ; LORES
//!         LDA #$A0                ; a normal space
//!         INX                     ; X = 0
//!     clear:
//!         STA $0400,X
//!         STA $0500,X
//!         STA $0600,X
//!         STA $0700,X
//!         INX
//!         BNE clear
//!         JMP $0803               ; the load address, patched in
//!     trap:
//!         JMP trap
//!     .org $FFFA
//!         .dw trap, reset, trap   ; NMI, RESET, IRQ/BRK
//!
//! (The listing ends at the vectors; `tests` checks the bytes against it.)

/// The ROM's size: $D000-$FFFF.
pub const ROM_SIZE: usize = 0x3000;
/// Where the code starts, from $D000.
const CODE: usize = 0x2F00;
/// The JMP's operand, from $D000.
const LOAD_OPERAND: usize = CODE + 0x23;
/// The trap's address.
pub const TRAP: u16 = 0xFF25;
/// RESET's entry.
pub const RESET: u16 = 0xFF00;

/// The code at $FF00, the JMP to $0803.
const BYTES: [u8; 0x28] = [
    0xD8, // CLD
    0xA2, 0xFF, // LDX #$FF
    0x9A, // TXS
    0x2C, 0x51, 0xC0, // BIT $C051
    0x2C, 0x52, 0xC0, // BIT $C052
    0x2C, 0x54, 0xC0, // BIT $C054
    0x2C, 0x56, 0xC0, // BIT $C056
    0xA9, 0xA0, // LDA #$A0
    0xE8, // INX
    0x9D, 0x00, 0x04, // clear: STA $0400,X
    0x9D, 0x00, 0x05, // STA $0500,X
    0x9D, 0x00, 0x06, // STA $0600,X
    0x9D, 0x00, 0x07, // STA $0700,X
    0xE8, // INX
    0xD0, 0xF1, // BNE clear
    0x4C, 0x03, 0x08, // JMP $0803
    0x4C, 0x25, 0xFF, // trap: JMP trap
];

/// The 12 KB image for a program loaded at `load`.
pub fn rom(load: u16) -> Vec<u8> {
    let mut r = vec![0; ROM_SIZE];
    r[CODE..CODE + BYTES.len()].copy_from_slice(&BYTES);
    r[LOAD_OPERAND..LOAD_OPERAND + 2].copy_from_slice(&load.to_le_bytes());
    let [tl, th] = TRAP.to_le_bytes();
    let [rl, rh] = RESET.to_le_bytes();
    r[ROM_SIZE - 6..].copy_from_slice(&[tl, th, rl, rh, tl, th]);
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
            .take_while(|l| !l.starts_with("//! (The listing"))
            .filter_map(|l| l.strip_prefix("//!     "))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(src.starts_with(".org $FF00\n"), "{src}");
        let out = assemble_str(&src, "6502", &NoFs).unwrap_or_else(|f| panic!("{}", f.render()));
        let r = rom(0x0803);
        let code = &out.bytes[..BYTES.len()];
        assert_eq!(code, &r[CODE..CODE + BYTES.len()]);
        assert_eq!(&out.bytes[out.bytes.len() - 6..], &r[ROM_SIZE - 6..]);
    }

    #[test]
    fn the_load_address_is_patched_in() {
        let r = rom(0x6000);
        assert_eq!(&r[CODE + 0x22..CODE + 0x25], &[0x4C, 0x00, 0x60]);
        assert_eq!(r.len(), ROM_SIZE);
        assert_eq!(&r[ROM_SIZE - 4..ROM_SIZE - 2], &[0x00, 0xFF], "RESET");
    }
}
