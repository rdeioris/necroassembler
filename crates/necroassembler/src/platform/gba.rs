//! Game Boy Advance cartridges.
//!
//! Assembly starts at $08000000, where the cartridge ROM is mapped, in ARM mode. `.cartridge`
//! (at the start of the ROM) writes the 192-byte header: an ARM branch to the code that follows
//! it, the logo area, the title, game code, maker code, the fixed byte $96 and the version;
//! `.cartridge_*` directives change its fields and the complement check is computed when
//! assembly ends.
//!
//! The real BIOS refuses to start a cartridge without Nintendo's logo bitmap at offset 4. It is
//! not included: `.cartridge_logo "file"` copies it from a 156-byte file. Emulators that skip the
//! BIOS do not check it.
//!
//! `.tiles` converts a 16-colour image to 4bpp tiles, `.tiles8` a 256-colour image to 8bpp tiles.

use crate::asm::Ctx;
use crate::cpu::{arm::ARM, Cpu};
use crate::diag::{Result, Span};
use crate::directives::bytes_args;
use crate::image::{tile_directive, TileLayout};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Gba;

pub const ROM: i64 = 0x0800_0000;
const HEADER_LEN: usize = 0xC0;
const LOGO_LEN: usize = 156;

const SYMBOLS: &[(&str, i64)] = &[
    ("EWRAM", 0x0200_0000),
    ("IWRAM", 0x0300_0000),
    ("IO", 0x0400_0000),
    ("PALRAM", 0x0500_0000),
    ("VRAM", 0x0600_0000),
    ("OAM", 0x0700_0000),
    ("ROM", ROM),
    ("SRAM", 0x0E00_0000),
    ("INTR_VECTOR", 0x0300_7FFC),
    ("REG_DISPCNT", 0x0400_0000),
    ("REG_DISPSTAT", 0x0400_0004),
    ("REG_VCOUNT", 0x0400_0006),
    ("REG_BG0CNT", 0x0400_0008),
    ("REG_BG1CNT", 0x0400_000A),
    ("REG_BG2CNT", 0x0400_000C),
    ("REG_BG3CNT", 0x0400_000E),
    ("REG_BG0HOFS", 0x0400_0010),
    ("REG_BG0VOFS", 0x0400_0012),
    ("REG_BG1HOFS", 0x0400_0014),
    ("REG_BG1VOFS", 0x0400_0016),
    ("REG_BG2HOFS", 0x0400_0018),
    ("REG_BG2VOFS", 0x0400_001A),
    ("REG_BG3HOFS", 0x0400_001C),
    ("REG_BG3VOFS", 0x0400_001E),
    ("REG_MOSAIC", 0x0400_004C),
    ("REG_BLDCNT", 0x0400_0050),
    ("REG_BLDALPHA", 0x0400_0052),
    ("REG_BLDY", 0x0400_0054),
    ("REG_SOUND1CNT_L", 0x0400_0060),
    ("REG_SOUND1CNT_H", 0x0400_0062),
    ("REG_SOUND1CNT_X", 0x0400_0064),
    ("REG_SOUND2CNT_L", 0x0400_0068),
    ("REG_SOUND2CNT_H", 0x0400_006C),
    ("REG_SOUNDCNT_L", 0x0400_0080),
    ("REG_SOUNDCNT_H", 0x0400_0082),
    ("REG_SOUNDCNT_X", 0x0400_0084),
    ("REG_DMA0SAD", 0x0400_00B0),
    ("REG_DMA0DAD", 0x0400_00B4),
    ("REG_DMA0CNT", 0x0400_00B8),
    ("REG_DMA3SAD", 0x0400_00D4),
    ("REG_DMA3DAD", 0x0400_00D8),
    ("REG_DMA3CNT", 0x0400_00DC),
    ("REG_TM0CNT_L", 0x0400_0100),
    ("REG_TM0CNT_H", 0x0400_0102),
    ("REG_TM1CNT_L", 0x0400_0104),
    ("REG_TM1CNT_H", 0x0400_0106),
    ("REG_KEYINPUT", 0x0400_0130),
    ("REG_KEYCNT", 0x0400_0132),
    ("REG_IE", 0x0400_0200),
    ("REG_IF", 0x0400_0202),
    ("REG_WAITCNT", 0x0400_0204),
    ("REG_IME", 0x0400_0208),
];

/// Header fields: directive suffix → (offset, length). Shorter values are padded with zeros.
const FIELDS: &[(&str, usize, usize)] = &[("title", 0xA0, 12), ("game_code", 0xAC, 4), ("maker", 0xB0, 2)];

impl Platform for Gba {
    fn name(&self) -> &'static str {
        "gba"
    }

    fn description(&self) -> &'static str {
        "Nintendo Game Boy Advance (ROM header and complement check, 4bpp/8bpp tiles)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &ARM
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(ROM, None, Span::default()).expect("no region is open yet");
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "cartridge" => cartridge(ctx, args, span),
            "tiles" => tile_directive(ctx, args, span, 4, TileLayout::PackedLowFirst),
            "tiles8" => tile_directive(ctx, args, span, 8, TileLayout::PackedLowFirst),
            "cartridge_version" => header_byte(ctx, args, span, 0xBC, name),
            "cartridge_logo" => logo(ctx, args, span),
            _ => {
                let field = name.strip_prefix("cartridge_")?;
                FIELDS.iter().find(|f| f.0 == field)?;
                set_field(ctx, args, span, field)
            }
        })
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if !ctx.flags.contains_key("gba_header") || ctx.bytes.len() < HEADER_LEN {
            return Ok(());
        }
        let sum = ctx.bytes[0xA0..0xBD].iter().fold(0u8, |a, b| a.wrapping_sub(*b));
        ctx.bytes[0xBD] = sum.wrapping_sub(0x19);
        Ok(())
    }
}

fn needs_header(ctx: &Ctx, span: Span, name: &str) -> Result<()> {
    if !ctx.flags.contains_key("gba_header") {
        return Err(ctx.error(span, format!("'.{}' must come after '.cartridge'", name)));
    }
    Ok(())
}

fn cartridge(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    if !ctx.bytes.is_empty() {
        return Err(ctx.error(span, "'.cartridge' must be at the start of the ROM"));
    }
    if !args.is_empty() {
        return Err(ctx.error(span, "'.cartridge' takes no arguments (use the .cartridge_* directives)"));
    }
    let mut h = vec![0u8; HEADER_LEN];
    // b ROM+0xC0: the code right after the header
    let branch = 0xEA00_0000u32 | ((HEADER_LEN as u32 - 8) >> 2);
    h[0..4].copy_from_slice(&branch.to_le_bytes());
    h[0xB2] = 0x96;
    ctx.emit(&h);
    ctx.flags.insert("gba_header", 1);
    Ok(())
}

fn set_field(ctx: &mut Ctx, args: &[Operand], span: Span, field: &str) -> Result<()> {
    needs_header(ctx, span, &format!("cartridge_{}", field))?;
    let (_, offset, len) = *FIELDS.iter().find(|f| f.0 == field).expect("known field");
    let data = bytes_args(ctx, args)?;
    if data.len() > len {
        return Err(ctx.error(span, format!("'.cartridge_{}' is at most {} bytes", field, len)));
    }
    ctx.bytes[offset..offset + len].fill(0);
    ctx.bytes[offset..offset + data.len()].copy_from_slice(&data);
    Ok(())
}

fn header_byte(ctx: &mut Ctx, args: &[Operand], span: Span, offset: usize, name: &str) -> Result<()> {
    needs_header(ctx, span, name)?;
    let [a] = args else { return Err(ctx.error(span, format!("'.{}' takes one value", name))) };
    let v = ctx.value(a)?;
    ctx.bytes[offset] = ctx.byte(v, a.span)?;
    Ok(())
}

fn logo(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    needs_header(ctx, span, "cartridge_logo")?;
    let Some(path) = args.first().and_then(|a| a.string()) else {
        return Err(ctx.error(span, "'.cartridge_logo' takes a file name"));
    };
    let path = String::from_utf8_lossy(path).into_owned();
    let data = ctx.read_file(&path, span)?;
    if data.len() != LOGO_LEN {
        return Err(ctx.error(span, format!("the logo file must be {} bytes (it is {})", LOGO_LEN, data.len())));
    }
    ctx.bytes[4..4 + LOGO_LEN].copy_from_slice(&data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header() {
        let src = ".cartridge\n.cartridge_title \"NECRO\"\n.cartridge_game_code \"ANEE\"\n.cartridge_maker \"01\"\n\
                   start: b start\n.thumb\nnop";
        let out = assemble_str(src, "gba", &NoFs).unwrap();
        let b = &out.bytes;
        assert_eq!(b.len(), 0xC6);
        assert_eq!(&b[0..4], &[0x2E, 0, 0, 0xEA]);
        assert_eq!(&b[0xA0..0xA6], b"NECRO\0");
        assert_eq!(&b[0xAC..0xB2], b"ANEE01");
        assert_eq!(b[0xB2], 0x96);
        let sum = b[0xA0..0xBD].iter().fold(0u8, |a, x| a.wrapping_sub(*x)).wrapping_sub(0x19);
        assert_eq!(b[0xBD], sum);
        assert_eq!(&b[0xC0..0xC4], &[0xFE, 0xFF, 0xFF, 0xEA]);
        assert!(out.symbols.contains(&("start".to_string(), 0x0800_00C0)));
    }

    #[test]
    fn symbols_and_pool() {
        let out = assemble_str("ldr r0, =REG_DISPCNT\nldr r1, =0x0403\nstrh r1, [r0]", "gba", &NoFs).unwrap().bytes;
        // mov r0, #0x04000000; ldr r1, [pc, #0]; strh r1, [r0]; pool
        assert_eq!(out, [0x01, 0x03, 0xA0, 0xE3, 0x00, 0x10, 0x9F, 0xE5, 0xB0, 0x10, 0xC0, 0xE1, 0x03, 0x04, 0, 0]);
    }
}
