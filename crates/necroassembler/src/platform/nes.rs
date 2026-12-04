//! Nintendo Entertainment System (iNES 1.0 header, CHR tiles).
//!
//! `.cartridge` at offset 0 writes a 16-byte iNES header. The header is not part of the CPU
//! address space, so the address is unchanged by it: follow it with `.org $8000` (or `$C000`).

use crate::asm::Ctx;
use crate::cpu::{mos6502::Mos6502, Cpu};
use crate::diag::{Result, Span};
use crate::image::{tile_directive, TileLayout};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Nes;

const SYMBOLS: &[(&str, i64)] = &[
    ("PPUCTRL", 0x2000),
    ("PPUMASK", 0x2001),
    ("PPUSTATUS", 0x2002),
    ("OAMADDR", 0x2003),
    ("OAMDATA", 0x2004),
    ("PPUSCROLL", 0x2005),
    ("PPUADDR", 0x2006),
    ("PPUDATA", 0x2007),
    ("SQ1_VOL", 0x4000),
    ("SQ1_SWEEP", 0x4001),
    ("SQ1_LO", 0x4002),
    ("SQ1_HI", 0x4003),
    ("SQ2_VOL", 0x4004),
    ("SQ2_SWEEP", 0x4005),
    ("SQ2_LO", 0x4006),
    ("SQ2_HI", 0x4007),
    ("TRI_LINEAR", 0x4008),
    ("TRI_LO", 0x400A),
    ("TRI_HI", 0x400B),
    ("NOISE_VOL", 0x400C),
    ("NOISE_LO", 0x400E),
    ("NOISE_HI", 0x400F),
    ("DMC_FREQ", 0x4010),
    ("DMC_RAW", 0x4011),
    ("DMC_START", 0x4012),
    ("DMC_LEN", 0x4013),
    ("OAMDMA", 0x4014),
    ("SND_CHN", 0x4015),
    ("JOY1", 0x4016),
    ("JOY2", 0x4017),
];

impl Platform for Nes {
    fn name(&self) -> &'static str {
        "nes"
    }

    fn description(&self) -> &'static str {
        "Nintendo Entertainment System (iNES header, CHR tiles)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &Mos6502
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "cartridge" => {
                if !ctx.bytes.is_empty() {
                    return Some(Err(ctx.error(span, "'.cartridge' must be the first thing in the ROM")));
                }
                if !args.is_empty() {
                    return Some(Err(ctx.error(span, "'.cartridge' takes no arguments")));
                }
                let mut h = b"NES\x1A".to_vec();
                h.extend_from_slice(&[2, 0]); // 2 x 16 KiB PRG, 0 x 8 KiB CHR
                h.extend_from_slice(&[0; 10]);
                let pc = ctx.cursor();
                ctx.emit(&h);
                // the header is not mapped in CPU memory
                ctx.skip(pc - ctx.cursor());
                ctx.flags.insert("nes_header", 1);
                Ok(())
            }
            "cartridge_prg_roms" => field(ctx, args, span, 4, |v, _| v as u8),
            "cartridge_chr_roms" => field(ctx, args, span, 5, |v, _| v as u8),
            // mapper number: low nibble in byte 6 bits 4-7, high nibble in byte 7 bits 4-7
            "cartridge_mapper" => field(ctx, args, span, 6, |v, old| (old & 0x0F) | ((v as u8) << 4))
                .and_then(|_| field(ctx, args, span, 7, |v, old| (old & 0x0F) | (v as u8 & 0xF0))),
            "cartridge_mirroring" => {
                // 0 = horizontal, 1 = vertical, 2 = four-screen
                field(ctx, args, span, 6, |v, old| match v {
                    1 => (old & !0x09) | 0x01,
                    2 => (old & !0x09) | 0x08,
                    _ => old & !0x09,
                })
            }
            "cartridge_battery" => field(ctx, args, span, 6, |v, old| if v != 0 { old | 0x02 } else { old & !0x02 }),
            "chr_pattern_table" | "chr" | "tiles" => tile_directive(ctx, args, span, 2, TileLayout::PlaneSequential),
            _ => return None,
        })
    }
}

/// Sets a header byte from one numeric argument.
fn field(ctx: &mut Ctx, args: &[Operand], span: Span, offset: usize, f: impl Fn(i64, u8) -> u8) -> Result<()> {
    if !ctx.flags.contains_key("nes_header") {
        return Err(ctx.error(span, "this directive must come after '.cartridge'"));
    }
    if args.len() != 1 {
        return Err(ctx.error(span, "expected one value"));
    }
    let v = ctx.value(&args[0])?;
    let v = ctx.check_range(v, 0, 255, args[0].span)?;
    let old = ctx.bytes[offset];
    ctx.bytes[offset] = f(v, old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header() {
        let src = ".cartridge\n.cartridge_prg_roms 1\n.cartridge_chr_roms 1\n.cartridge_mirroring 1\n.org $C000\nreset: JMP reset";
        let out = assemble_str(src, "nes", &NoFs).unwrap().bytes;
        assert_eq!(&out[..8], b"NES\x1A\x01\x01\x01\x00");
        assert_eq!(&out[16..19], &[0x4C, 0x00, 0xC0]);
    }
}
