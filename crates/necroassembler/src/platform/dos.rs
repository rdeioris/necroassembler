//! MS-DOS .COM programs.
//!
//! A .COM file is the raw image of one 64 KiB segment: DOS loads it at offset $100, after the
//! Program Segment Prefix, with CS = DS = ES = SS and SP at the top of the segment. Assembly
//! starts at $100, so NASM sources that begin with `org 100h` assemble unchanged. The program
//! ends with `int 20h`, `ret` (the PSP starts with `int 20h`) or `int 21h` function $4C.

use crate::asm::Ctx;
use crate::cpu::{i8086::I8086, Cpu};
use crate::diag::{Result, Span};
use crate::platform::Platform;

pub struct Dos;

const LOAD: i64 = 0x100;
/// The image and the PSP share the segment with the stack: leave it at least 256 bytes.
const MAX: usize = 0x1_0000 - LOAD as usize - 0x100;

const SYMBOLS: &[(&str, i64)] = &[
    ("PSP_CMDLINE_LEN", 0x80),
    ("PSP_CMDLINE", 0x81),
    ("PSP_ENVIRONMENT", 0x2C),
];

impl Platform for Dos {
    fn name(&self) -> &'static str {
        "dos"
    }

    fn description(&self) -> &'static str {
        "MS-DOS .COM program (8086, loaded at offset $100)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &I8086
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(LOAD, None, Span::default()).expect("no region is open yet");
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if ctx.bytes.len() > MAX {
            return Err(ctx.error(
                Span::default(),
                format!("a .COM program can be at most {} bytes, this one is {}", MAX, ctx.bytes.len()),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn com() {
        let src = "org 100h\nstart: mov dx, msg\nmov ah, 9\nint 21h\nret\nmsg: db 'hi$'";
        let out = assemble_str(src, "dos", &NoFs).unwrap();
        assert_eq!(out.bytes, [0xBA, 0x08, 0x01, 0xB4, 0x09, 0xCD, 0x21, 0xC3, b'h', b'i', b'$']);
        assert!(out.symbols.contains(&("start".to_string(), 0x100)));
        // the same without org
        let out = assemble_str("mov dx, msg\nmsg: db 0", "dos", &NoFs).unwrap();
        assert_eq!(out.bytes, [0xBA, 0x03, 0x01, 0]);
    }

    #[test]
    fn too_big() {
        assert!(assemble_str("times 0xff00 nop", "dos", &NoFs).is_err());
    }
}
