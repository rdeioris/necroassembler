//! Sega Mega Drive / Genesis cartridges.
//!
//! The 68000 vector table comes first (`dc.l stack, start, ...`). `.cartridge` at ROM offset
//! $100 writes the 256-byte header with defaults; `.cartridge_*` directives change its text
//! fields; the ROM end address and checksum are filled in when assembly ends. `.tiles` converts
//! a 16-colour image to VDP tiles (4 bits per pixel, packed).

use crate::asm::Ctx;
use crate::cpu::{m68k::M68k, Cpu};
use crate::diag::{Result, Span};
use crate::directives::bytes_args;
use crate::image::{tile_directive, TileLayout};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Genesis;

const HEADER: usize = 0x100;

const SYMBOLS: &[(&str, i64)] = &[
    ("Z80_RAM", 0xA00000),
    ("YM2612", 0xA04000),
    ("IO_VERSION", 0xA10001),
    ("IO_DATA1", 0xA10003),
    ("IO_DATA2", 0xA10005),
    ("IO_DATA3", 0xA10007),
    ("IO_CTRL1", 0xA10009),
    ("IO_CTRL2", 0xA1000B),
    ("IO_CTRL3", 0xA1000D),
    ("Z80_BUSREQ", 0xA11100),
    ("Z80_RESET", 0xA11200),
    ("TMSS", 0xA14000),
    ("VDP_DATA", 0xC00000),
    ("VDP_CTRL", 0xC00004),
    ("VDP_HV", 0xC00008),
    ("PSG", 0xC00011),
    ("RAM", 0xFF0000),
];

/// Text fields: directive suffix → (offset, length). Shorter values are padded with spaces.
const FIELDS: &[(&str, usize, usize)] = &[
    ("system", 0x100, 16),
    ("copyright", 0x110, 16),
    ("domestic_name", 0x120, 48),
    ("overseas_name", 0x150, 48),
    ("serial", 0x180, 14),
    ("io", 0x190, 16),
    ("sram", 0x1B0, 12),
    ("modem", 0x1BC, 12),
    ("notes", 0x1C8, 40),
    ("region", 0x1F0, 16),
];

impl Platform for Genesis {
    fn name(&self) -> &'static str {
        "genesis"
    }

    fn description(&self) -> &'static str {
        "Sega Mega Drive / Genesis (ROM header, checksum, 4bpp tiles)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &M68k
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            // the Z80's program is copied whole to its RAM, so its bytes are all in the file
            "org" if ctx.in_z80() => crate::directives::rom_org(ctx, args, span),
            "cartridge" => cartridge(ctx, args, span),
            "tiles" => tile_directive(ctx, args, span, 4, TileLayout::Packed),
            "cartridge_title" => set_field(ctx, args, span, "domestic_name").and_then(|_| set_field(ctx, args, span, "overseas_name")),
            _ => {
                let field = name.strip_prefix("cartridge_")?;
                FIELDS.iter().find(|f| f.0 == field)?;
                set_field(ctx, args, span, field)
            }
        })
    }

    fn has_z80(&self) -> bool {
        true
    }

    fn z80_start(&self, address: Option<i64>, _ctx: &Ctx) -> std::result::Result<i64, String> {
        // the 68000 copies the program to the Z80's RAM, which it runs from its start
        address.map_or(Ok(0), |_| Err("'.z80' takes only a file name here: the Z80's program is at $0000".into()))
    }

    fn z80_check(&self, _start: i64, len: i64) -> std::result::Result<(), String> {
        if len > 0x2000 {
            return Err(format!("the Z80 code is {len} bytes; the Z80's RAM holds 8192"));
        }
        Ok(())
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if !ctx.flags.contains_key("md_header") || ctx.bytes.len() < 0x200 {
            return Ok(());
        }
        if ctx.bytes.len() % 2 == 1 {
            ctx.bytes.push(0);
        }
        let end = (ctx.bytes.len() - 1) as u32;
        ctx.bytes[0x1A4..0x1A8].copy_from_slice(&end.to_be_bytes());
        let sum = ctx.bytes[0x200..].chunks(2).fold(0u16, |a, w| a.wrapping_add(u16::from_be_bytes([w[0], w[1]])));
        ctx.bytes[0x18E..0x190].copy_from_slice(&sum.to_be_bytes());
        Ok(())
    }
}

fn cartridge(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    if ctx.bytes.len() != HEADER {
        return Err(ctx.error(span, format!("'.cartridge' must be at ROM offset $100, after the vector table (it is at ${:X})", ctx.bytes.len())));
    }
    if !args.is_empty() {
        return Err(ctx.error(span, "'.cartridge' takes no arguments (use the .cartridge_* directives)"));
    }
    let mut h = vec![b' '; 0x100];
    let mut put = |offset: usize, data: &[u8]| h[offset - HEADER..offset - HEADER + data.len()].copy_from_slice(data);
    put(0x100, b"SEGA MEGA DRIVE");
    put(0x110, b"(C)");
    put(0x180, b"GM 00000000-00");
    put(0x18E, &[0, 0]);
    put(0x190, b"J");
    put(0x1A0, &0u32.to_be_bytes());
    put(0x1A4, &0u32.to_be_bytes()); // ROM end (computed)
    put(0x1A8, &0xFF0000u32.to_be_bytes());
    put(0x1AC, &0xFFFFFFu32.to_be_bytes());
    put(0x1F0, b"JUE");
    ctx.emit(&h);
    ctx.flags.insert("md_header", 1);
    Ok(())
}

fn set_field(ctx: &mut Ctx, args: &[Operand], span: Span, field: &str) -> Result<()> {
    if !ctx.flags.contains_key("md_header") {
        return Err(ctx.error(span, format!("'.cartridge_{}' must come after '.cartridge'", field)));
    }
    let (_, offset, len) = *FIELDS.iter().find(|f| f.0 == field).expect("known field");
    let data = bytes_args(ctx, args)?;
    if data.len() > len {
        return Err(ctx.error(span, format!("'.cartridge_{}' is at most {} bytes", field, len)));
    }
    ctx.bytes[offset..offset + len].fill(b' ');
    ctx.bytes[offset..offset + data.len()].copy_from_slice(&data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header_and_checksum() {
        let src = "dc.l $FFFE00, start\n.goto $100\n.cartridge\n.cartridge_title \"NECRO\"\n.cartridge_region \"U\"\n\
                   start: move.w #$1234,d0\nbra.s start\ndc.b 1";
        let out = assemble_str(src, "genesis", &NoFs).unwrap().bytes;
        assert_eq!(out.len(), 0x208);
        assert_eq!(&out[0x100..0x110], b"SEGA MEGA DRIVE ");
        assert_eq!(&out[0x120..0x126], b"NECRO ");
        assert_eq!(&out[0x150..0x155], b"NECRO");
        assert_eq!(&out[0x1F0..0x1F2], b"U ");
        assert_eq!(&out[0x1A4..0x1A8], &[0, 0, 2, 7]);
        // 303C 1234 60FA 0100 summed as words
        let sum = 0x303Cu16.wrapping_add(0x1234).wrapping_add(0x60FA).wrapping_add(0x0100);
        assert_eq!(u16::from_be_bytes([out[0x18E], out[0x18F]]), sum);
        assert_eq!(&out[4..8], &[0, 0, 2, 0]);
    }

    fn files(main: &str, z80: &str) -> Result<crate::Output, crate::Failure> {
        let mut fs = crate::source::MemoryFs::default();
        fs.files.insert("sound.s".into(), z80.as_bytes().to_vec());
        assemble_str(main, "genesis", &fs)
    }

    #[test]
    fn z80_code_from_its_own_file() {
        let main = "STEPS equ 3\nstart: move.b $A00000+status,d0\ncode: .z80 \"sound.s\"\nafter: dc.w after-code\n moveq #1,d0";
        let z80 = "; the Z80's syntax\n JP go\n.dw STEPS\ngo: LD A,(status)\n.loop: JR .loop\nstatus: .db 0";
        let o = files(main, z80).unwrap();
        // move.b $A0000A,d0 (6 bytes); then the Z80 code, little-endian, at its own addresses
        assert_eq!(&o.bytes[..6], &[0x10, 0x39, 0, 0xA0, 0, 0x0A]);
        assert_eq!(&o.bytes[6..17], &[0xC3, 5, 0, 3, 0, 0x3A, 10, 0, 0x18, 0xFE, 0]);
        assert_eq!(&o.bytes[18..], &[0, 12, 0x70, 1], "the 68000 is back, aligned and big-endian");
        let sym = |n: &str| o.symbols.iter().find(|s| s.0 == n).unwrap().1;
        assert_eq!((sym("go"), sym("status"), sym("code"), sym("after")), (5, 10, 6, 18));
        let z: Vec<_> = o.listing.iter().filter(|l| l.cpu == Some("z80") && l.len > 0).map(|l| (l.span.line, l.address, l.offset)).collect();
        assert_eq!(z, [(2, 0, 6), (3, 3, 9), (4, 5, 11), (5, 8, 14), (6, 10, 16)]);
        assert!(o.listing.iter().filter(|l| l.span.file == 0).all(|l| l.cpu.is_none()));
    }

    #[test]
    fn org_in_a_z80_file_fills_up_to_it() {
        let o = files(".z80 \"sound.s\"\ndc.w irq", " JP irq\n .org $38\nirq: RETI").unwrap();
        assert_eq!((o.bytes.len(), &o.bytes[0x38..0x3C]), (0x3C, &[0xED, 0x4D, 0, 0x38][..]));
        assert!(files(".z80 \"sound.s\"", " NOP\n NOP\n .org 1").unwrap_err().render().contains("cannot go back to $1"));
        // a region ends with the file, filled, and the main CPU's own goes on after it
        let o = files(".z80 \"sound.s\"\n .fill 512,1", " .org 0,7\n NOP\n .org $10,$17\n RETI").unwrap();
        assert_eq!((o.bytes.len(), &o.bytes[0x10..0x1A]), (0x218, &[0xED, 0x4D, 0, 0, 0, 0, 0, 0, 1, 1][..]));
        let o = files(" .org 0,$3F\n .z80 \"sound.s\"\n .fill 1,1", " .org $10\n RETI").unwrap();
        assert_eq!((o.bytes.len(), &o.bytes[0x10..0x13]), (0x40, &[0xED, 0x4D, 1][..]));
        let e = files(".z80 \"sound.s\"", " .org 0,1\n .fill 3").unwrap_err().render();
        assert!(e.contains("overflows the .org region"), "{e}");
        assert!(files(".z80 \"sound.s\"", " .org $FFFFFFFFFF").unwrap_err().render().contains("is the address right?"));
    }

    #[test]
    fn z80_file_errors() {
        let first = |r: Result<crate::Output, crate::Failure>| r.unwrap_err().render();
        assert!(first(files("nop\n .z80 \"none.s\"", "")).contains("none.s"));
        assert!(first(files(" .z80 \"sound.s\"", " .z80 \"sound.s\"")).contains("'.z80' inside Z80 code"));
        assert!(first(files(" .z80 \"sound.s\"", " .fill 8193")).contains("the Z80 code is 8193 bytes; the Z80's RAM holds 8192"));
        assert!(first(files(" .z80 \"sound.s\",$100", " NOP")).contains("takes only a file name here"));
        assert!(first(files(" .z80", "")).contains("needs one file name"));
        let e = first(files("nop\n .z80 \"sound.s\"", " NOP\n LD A,(nothing)"));
        assert!(e.contains("sound.s:2") && e.contains("nothing"), "{e}");
        // the 68000's code after a failed file is still the 68000's: one error, not many
        let f = files(" .z80 \"sound.s\"\n moveq #1,d0\n rts", " BAD").unwrap_err();
        assert_eq!(f.diagnostics.len(), 1);
        // no other target has it
        assert!(assemble_str(".z80 \"sound.s\"", "sms", &NoFs).is_err());
        assert!(assemble_str(" .z80 \"sound.s\"", "68000", &NoFs).is_err());
    }

    #[test]
    fn symbols() {
        assert_eq!(assemble_str("move.w d0,VDP_DATA", "genesis", &NoFs).unwrap().bytes, [0x33, 0xC0, 0x00, 0xC0, 0x00, 0x00]);
    }
}
