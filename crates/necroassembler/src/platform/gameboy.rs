//! Nintendo Game Boy / Game Boy Color cartridges.
//!
//! `.cartridge [entry]` at ROM offset $100 writes the header (entry jump, logo, fields); the
//! `.cartridge_*` directives fill header fields; the header and global checksums and the ROM
//! size byte are computed automatically.

use crate::asm::Ctx;
use crate::cpu::{lr35902::Lr35902, Cpu};
use crate::diag::{Result, Span};
use crate::directives::bytes_args;
use crate::image::{tile_directive, TileLayout};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct GameBoy;

pub const LOGO: [u8; 48] = [
    0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0C, 0x00, 0x0D, 0x00, 0x08, 0x11, 0x1F,
    0x88, 0x89, 0x00, 0x0E, 0xDC, 0xCC, 0x6E, 0xE6, 0xDD, 0xDD, 0xD9, 0x99, 0xBB, 0xBB, 0x67, 0x63, 0x6E, 0x0E, 0xEC, 0xCC,
    0xDD, 0xDC, 0x99, 0x9F, 0xBB, 0xB9, 0x33, 0x3E,
];

const HEADER: usize = 0x100;

const SYMBOLS: &[(&str, i64)] = &[
    ("VRAM", 0x8000),
    ("TMAP0", 0x9800),
    ("TMAP1", 0x9C00),
    ("WRAM", 0xC000),
    ("WRAM0", 0xC000),
    ("WRAM1", 0xD000),
    ("OAM", 0xFE00),
    ("HRAM", 0xFF80),
    ("P1", 0xFF00),
    ("JOYP", 0xFF00),
    ("SB", 0xFF01),
    ("SC", 0xFF02),
    ("DIV", 0xFF04),
    ("TIMA", 0xFF05),
    ("TMA", 0xFF06),
    ("TAC", 0xFF07),
    ("IF", 0xFF0F),
    ("NR10", 0xFF10),
    ("NR11", 0xFF11),
    ("NR12", 0xFF12),
    ("NR13", 0xFF13),
    ("NR14", 0xFF14),
    ("NR50", 0xFF24),
    ("NR51", 0xFF25),
    ("NR52", 0xFF26),
    ("LCDC", 0xFF40),
    ("STAT", 0xFF41),
    ("SCY", 0xFF42),
    ("SCX", 0xFF43),
    ("LY", 0xFF44),
    ("LYC", 0xFF45),
    ("DMA", 0xFF46),
    ("BGP", 0xFF47),
    ("OBP0", 0xFF48),
    ("OBP1", 0xFF49),
    ("WY", 0xFF4A),
    ("WX", 0xFF4B),
    ("KEY1", 0xFF4D),
    ("VBK", 0xFF4F),
    ("HDMA1", 0xFF51),
    ("HDMA2", 0xFF52),
    ("HDMA3", 0xFF53),
    ("HDMA4", 0xFF54),
    ("HDMA5", 0xFF55),
    ("BCPS", 0xFF68),
    ("BCPD", 0xFF69),
    ("OCPS", 0xFF6A),
    ("OCPD", 0xFF6B),
    ("SVBK", 0xFF70),
    ("IE", 0xFFFF),
];

/// Header fields: directive suffix → (offset, max length)
const FIELDS: &[(&str, usize, usize)] = &[
    ("title", 0x134, 16),
    ("manufacturer", 0x13F, 4),
    ("cgb", 0x143, 1),
    ("license", 0x144, 2),
    ("sgb", 0x146, 1),
    ("type", 0x147, 1),
    ("rom_size", 0x148, 1),
    ("ram_size", 0x149, 1),
    ("destination", 0x14A, 1),
    ("old_license", 0x14B, 1),
    ("version", 0x14C, 1),
];

impl Platform for GameBoy {
    fn name(&self) -> &'static str {
        "gameboy"
    }

    fn description(&self) -> &'static str {
        "Nintendo Game Boy / Color (header, logo, checksums, 2bpp tiles)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &Lr35902
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "cartridge" => cartridge(ctx, args, span),
            "tiles" => tile_directive(ctx, args, span, 2, TileLayout::RowInterleaved),
            _ => {
                let field = name.strip_prefix("cartridge_")?;
                let (_, offset, max) = FIELDS.iter().find(|f| f.0 == field)?;
                set_field(ctx, args, span, *offset, *max, field)
            }
        })
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if !ctx.flags.contains_key("gb_header") || ctx.bytes.len() < 0x150 {
            return Ok(());
        }
        if !ctx.flags.contains_key("gb_rom_size") {
            // 32 KiB << n
            let mut n = 0;
            while (0x8000usize << n) < ctx.bytes.len() && n < 8 {
                n += 1;
            }
            ctx.bytes[0x148] = n as u8;
        }
        let mut hc: u8 = 0;
        for b in &ctx.bytes[0x134..0x14D] {
            hc = hc.wrapping_sub(*b).wrapping_sub(1);
        }
        ctx.bytes[0x14D] = hc;
        ctx.bytes[0x14E] = 0;
        ctx.bytes[0x14F] = 0;
        let gc: u16 = ctx.bytes.iter().fold(0u16, |a, b| a.wrapping_add(*b as u16));
        ctx.bytes[0x14E..0x150].copy_from_slice(&gc.to_be_bytes());
        Ok(())
    }
}

fn cartridge(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    if ctx.bytes.len() != HEADER {
        return Err(ctx.error(span, format!("'.cartridge' must be at ROM offset $100 (it is at ${:X})", ctx.bytes.len())));
    }
    if args.len() > 1 {
        return Err(ctx.error(span, "'.cartridge' takes at most one argument (the entry point)"));
    }
    let entry = match args.first() {
        Some(a) => {
            let v = ctx.value(a)?;
            ctx.word(v, a.span)?
        }
        None => 0x150,
    };
    let mut h = vec![0x00, 0xC3];
    h.extend_from_slice(&entry.to_le_bytes());
    h.extend_from_slice(&LOGO);
    h.extend_from_slice(&[0; 16]); // title / manufacturer / cgb
    h.extend_from_slice(&[0; 2]); // new license
    h.push(0); // sgb
    h.push(0); // cartridge type (ROM only)
    h.push(0); // ROM size (computed)
    h.push(0); // RAM size
    h.push(0x01); // destination: non-Japanese
    h.push(0x33); // old license: use new license code
    h.push(0); // version
    h.extend_from_slice(&[0; 3]); // checksums
    debug_assert_eq!(h.len(), 0x50);
    ctx.emit(&h);
    ctx.flags.insert("gb_header", 1);
    Ok(())
}

fn set_field(ctx: &mut Ctx, args: &[Operand], span: Span, offset: usize, max: usize, field: &str) -> Result<()> {
    if !ctx.flags.contains_key("gb_header") {
        return Err(ctx.error(span, format!("'.cartridge_{}' must come after '.cartridge'", field)));
    }
    let data = bytes_args(ctx, args)?;
    if data.is_empty() || data.len() > max {
        return Err(ctx.error(span, format!("'.cartridge_{}' takes 1 to {} bytes", field, max)));
    }
    ctx.bytes[offset..offset + data.len()].copy_from_slice(&data);
    if field == "rom_size" {
        ctx.flags.insert("gb_rom_size", 1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header_and_checksums() {
        let src = ".org $0 $7FFF\n.goto $100\n.cartridge\n.cartridge_title \"NECROBOY\"\nmain: JR main";
        let out = assemble_str(src, "gameboy", &NoFs).unwrap().bytes;
        assert_eq!(out.len(), 0x8000);
        assert_eq!(&out[0x100..0x104], &[0x00, 0xC3, 0x50, 0x01]);
        assert_eq!(&out[0x134..0x13C], b"NECROBOY");
        let mut hc: u8 = 0;
        for b in &out[0x134..0x14D] {
            hc = hc.wrapping_sub(*b).wrapping_sub(1);
        }
        assert_eq!(out[0x14D], hc);
        let gc = out.iter().enumerate().filter(|(i, _)| *i != 0x14E && *i != 0x14F).fold(0u16, |a, (_, b)| a.wrapping_add(*b as u16));
        assert_eq!(u16::from_be_bytes([out[0x14E], out[0x14F]]), gc);
        assert_eq!(&out[0x150..0x152], &[0x18, 0xFE]);
    }

    #[test]
    fn no_header_no_checksum() {
        let out = assemble_str(".org $0 $7FFF\nNOP", "gameboy", &NoFs).unwrap().bytes;
        assert!(out[1..].iter().all(|b| *b == 0));
        assert_eq!(assemble_str("NOP", "gameboy", &NoFs).unwrap().bytes, [0]);
        assert_eq!(assemble_str("LD A,(LY)", "gameboy", &NoFs).unwrap().bytes, [0xFA, 0x44, 0xFF]);
    }
}
