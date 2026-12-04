//! Sega Master System / Game Gear.
//!
//! `.cartridge` enables the "TMR SEGA" header at $7FF0 (ROMs of 32 KiB or more); the checksum,
//! region and size code are filled in at the end. `.tiles` converts indexed images to 4bpp
//! planar tiles.

use crate::asm::Ctx;
use crate::cpu::{z80::Z80, Cpu};
use crate::diag::{Result, Span};
use crate::image::{tile_directive, TileLayout};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct MasterSystem;

const SYMBOLS: &[(&str, i64)] = &[
    ("RAM", 0xC000),
    ("JOY1", 0xDC),
    ("JOY2", 0xDD),
    ("PSG", 0x7F),
    ("VCOUNTER", 0x7E),
    ("HCOUNTER", 0x7F),
    ("VDPDATA", 0xBE),
    ("VDPADDR", 0xBF),
    ("VDPCTRL", 0xBF),
    ("CMD_VRAM", 0x40),
    ("CMD_REG", 0x80),
    ("CMD_CRAM", 0xC0),
    ("MAPPER_CTRL", 0xFFFC),
    ("MAPPER_SLOT0", 0xFFFD),
    ("MAPPER_SLOT1", 0xFFFE),
    ("MAPPER_SLOT2", 0xFFFF),
];

const HEADER: usize = 0x7FF0;

impl Platform for MasterSystem {
    fn name(&self) -> &'static str {
        "sms"
    }

    fn description(&self) -> &'static str {
        "Sega Master System / Game Gear (TMR SEGA header, 4bpp tiles)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &Z80
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        let key = match name {
            "cartridge" => {
                if !args.is_empty() {
                    return Some(Err(ctx.error(span, "'.cartridge' takes no arguments")));
                }
                ctx.flags.insert("sms_header", 1);
                return Some(Ok(()));
            }
            "tiles" => return Some(tile_directive(ctx, args, span, 4, TileLayout::RowInterleaved)),
            "cartridge_region" => "sms_region",
            "cartridge_product" => "sms_product",
            "cartridge_version" => "sms_version",
            _ => return None,
        };
        Some((|| {
            if args.len() != 1 {
                return Err(ctx.error(span, "expected one value"));
            }
            let v = ctx.value(&args[0])?;
            let max = match key {
                "sms_product" => 0x2_FFFF,
                _ => 15,
            };
            let v = ctx.check_range(v, 0, max, args[0].span)?;
            ctx.flags.insert(key, v);
            Ok(())
        })())
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if !ctx.flags.contains_key("sms_header") {
            return Ok(());
        }
        let len = ctx.bytes.len();
        let size_code: u8 = match len {
            0x8000 => 0xC,
            0xC000 => 0xD,
            0x10000 => 0xE,
            0x20000 => 0xF,
            0x40000 => 0x0,
            0x80000 => 0x1,
            0x100000 => 0x2,
            _ if !ctx.final_pass => 0xC,
            _ => {
                let span = Span::default();
                return Err(ctx.error(span, format!(
                    "the ROM is {} bytes; a Master System ROM with a header must be 32, 48, 64, 128, 256, 512 or 1024 KiB (use .org $0 $7FFF)",
                    len
                )));
            }
        };
        let product = ctx.flags.get("sms_product").copied().unwrap_or(0);
        let version = ctx.flags.get("sms_version").copied().unwrap_or(0) as u8;
        let region = ctx.flags.get("sms_region").copied().unwrap_or(4) as u8;
        let bcd = to_bcd(product);
        let mut h = [0u8; 16];
        h[..8].copy_from_slice(b"TMR SEGA");
        h[12] = (bcd & 0xFF) as u8;
        h[13] = ((bcd >> 8) & 0xFF) as u8;
        h[14] = (((bcd >> 16) & 0x0F) as u8) << 4 | (version & 0x0F);
        h[15] = region << 4 | size_code;
        ctx.bytes[HEADER..HEADER + 16].copy_from_slice(&h);
        let mut sum: u16 = 0;
        for (i, b) in ctx.bytes.iter().enumerate() {
            if !(HEADER..HEADER + 16).contains(&i) {
                sum = sum.wrapping_add(*b as u16);
            }
        }
        ctx.bytes[HEADER + 10..HEADER + 12].copy_from_slice(&sum.to_le_bytes());
        Ok(())
    }
}

fn to_bcd(mut v: i64) -> u32 {
    let mut out = 0u32;
    let mut shift = 0;
    while v > 0 && shift < 20 {
        out |= ((v % 10) as u32) << shift;
        v /= 10;
        shift += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header() {
        let src = ".org $0 $7FFF\n.cartridge\n.cartridge_product 1234\n.cartridge_version 1\ndi\nloop: jr loop";
        let out = assemble_str(src, "sms", &NoFs).unwrap().bytes;
        assert_eq!(out.len(), 0x8000);
        assert_eq!(&out[0x7FF0..0x7FF8], b"TMR SEGA");
        let sum = out[..0x7FF0].iter().fold(0u16, |a, b| a.wrapping_add(*b as u16));
        assert_eq!(u16::from_le_bytes([out[0x7FFA], out[0x7FFB]]), sum);
        assert_eq!(&out[0x7FFC..], &[0x34, 0x12, 0x01, 0x4C]);
    }
}
