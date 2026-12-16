//! The Apple II+ keyboard (Apple II Reference Manual): a key press latches its 7-bit ASCII code
//! and sets the strobe. A read of $C000-$C00F (KBD) gives the code with the strobe in bit 7; any
//! access to $C010-$C01F (KBDSTRB) clears the strobe, the code staying. The II+ keyboard sends upper
//! case only, so `press` turns a-z into A-Z.

use crate::{Component, Reader, Writer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keyboard {
    /// The last key's ASCII code, 7 bits.
    pub code: u8,
    /// A key was pressed and not yet taken.
    pub strobe: bool,
}

impl Keyboard {
    /// A key press (`input(0, ascii)`): bit 7 ignored, lower case made upper case.
    pub fn press(&mut self, ascii: u8) {
        self.code = (ascii & 0x7F).to_ascii_uppercase();
        self.strobe = true;
    }

    /// What KBD reads.
    pub fn data(&self) -> u8 {
        self.code | (self.strobe as u8) << 7
    }

    /// KBDSTRB.
    pub fn clear(&mut self) {
        self.strobe = false;
    }
}

/// A key's code as text: the character, or its name for a control code.
pub fn key_text(code: u8) -> String {
    match code & 0x7F {
        0x0D => "RETURN".into(),
        0x08 => "left arrow".into(),
        0x15 => "right arrow".into(),
        0x1B => "ESC".into(),
        0x20 => "space".into(),
        c @ 0..=0x1F => format!("ctrl-{}", (c + 0x40) as char),
        0x7F => "DEL".into(),
        c => format!("'{}'", c as char),
    }
}

impl Component for Keyboard {
    fn save(&self, w: &mut Writer) {
        w.u8(self.code);
        w.bool(self.strobe);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.code = r.u8();
        self.strobe = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_latches_with_its_strobe_until_cleared() {
        let mut k = Keyboard::default();
        assert_eq!(k.data(), 0);
        k.press(b'a');
        assert_eq!(k.data(), 0xC1);
        k.clear();
        assert_eq!(k.data(), 0x41, "the code stays");
        k.press(0x8D);
        assert_eq!(k.data(), 0x8D);
        assert_eq!(key_text(0x8D), "RETURN");
        assert_eq!(key_text(0x41), "'A'");
        assert_eq!(key_text(0x03), "ctrl-C");
    }
}
