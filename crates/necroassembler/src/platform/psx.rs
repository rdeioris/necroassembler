//! Sony PlayStation executables (PS-X EXE).
//!
//! The code is assembled from $80010000 (`.org` can move it before the first instruction) and
//! written after the 2048-byte header the BIOS and CD loaders expect; the code is padded to a
//! multiple of 2048 bytes. By default the program starts at its first byte with the stack at
//! $801FFFF0:
//!
//! - `.psx_entry label` sets the start address,
//! - `.psx_stack address` the initial stack pointer (0: keep the loader's),
//! - `.psx_gp address` the initial `$gp`,
//! - `.psx_bss start, size` an area the BIOS clears before starting the program,
//! - `.psx_region na|eu|jp` the region text in the header (North America by default).
//!
//! Hardware registers are predefined (`GP0`, `GP1`, `GPUSTAT`, `I_STAT`, `D2_MADR`...).

use crate::asm::Ctx;
use crate::cpu::{mips::MIPS, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Psx;

pub const LOAD: i64 = 0x8001_0000;
const HEADER_LEN: usize = 0x800;
const STACK: i64 = 0x801F_FFF0;

const REGIONS: &[(&[&str], &str)] = &[
    (&["na", "us", "usa", "america", "north_america"], "Sony Computer Entertainment Inc. for North America area"),
    (&["eu", "europe", "pal"], "Sony Computer Entertainment Inc. for Europe area"),
    (&["jp", "japan"], "Sony Computer Entertainment Inc. for Japan area"),
];

const SYMBOLS: &[(&str, i64)] = &[
    ("RAM", 0x8000_0000),
    ("RAM_UNCACHED", 0xA000_0000),
    ("SCRATCHPAD", 0x1F80_0000),
    ("IO", 0x1F80_1000),
    ("BIOS", 0xBFC0_0000),
    ("JOY_DATA", 0x1F80_1040),
    ("JOY_STAT", 0x1F80_1044),
    ("JOY_MODE", 0x1F80_1048),
    ("JOY_CTRL", 0x1F80_104A),
    ("JOY_BAUD", 0x1F80_104E),
    ("I_STAT", 0x1F80_1070),
    ("I_MASK", 0x1F80_1074),
    ("D0_MADR", 0x1F80_1080),
    ("D0_BCR", 0x1F80_1084),
    ("D0_CHCR", 0x1F80_1088),
    ("D1_MADR", 0x1F80_1090),
    ("D1_BCR", 0x1F80_1094),
    ("D1_CHCR", 0x1F80_1098),
    ("D2_MADR", 0x1F80_10A0),
    ("D2_BCR", 0x1F80_10A4),
    ("D2_CHCR", 0x1F80_10A8),
    ("D3_MADR", 0x1F80_10B0),
    ("D3_BCR", 0x1F80_10B4),
    ("D3_CHCR", 0x1F80_10B8),
    ("D4_MADR", 0x1F80_10C0),
    ("D4_BCR", 0x1F80_10C4),
    ("D4_CHCR", 0x1F80_10C8),
    ("D6_MADR", 0x1F80_10E0),
    ("D6_BCR", 0x1F80_10E4),
    ("D6_CHCR", 0x1F80_10E8),
    ("DPCR", 0x1F80_10F0),
    ("DICR", 0x1F80_10F4),
    ("T0_COUNT", 0x1F80_1100),
    ("T0_MODE", 0x1F80_1104),
    ("T0_TARGET", 0x1F80_1108),
    ("T1_COUNT", 0x1F80_1110),
    ("T1_MODE", 0x1F80_1114),
    ("T1_TARGET", 0x1F80_1118),
    ("T2_COUNT", 0x1F80_1120),
    ("T2_MODE", 0x1F80_1124),
    ("T2_TARGET", 0x1F80_1128),
    ("CDROM", 0x1F80_1800),
    ("GP0", 0x1F80_1810),
    ("GP1", 0x1F80_1814),
    ("GPUREAD", 0x1F80_1810),
    ("GPUSTAT", 0x1F80_1814),
    ("MDEC_CMD", 0x1F80_1820),
    ("MDEC_CTRL", 0x1F80_1824),
    ("SPU", 0x1F80_1C00),
    ("SPU_MAIN_VOL_L", 0x1F80_1D80),
    ("SPU_MAIN_VOL_R", 0x1F80_1D82),
    ("SPU_KEY_ON", 0x1F80_1D88),
    ("SPU_KEY_OFF", 0x1F80_1D8C),
    ("SPU_CNT", 0x1F80_1DAA),
    ("SPU_STAT", 0x1F80_1DAE),
];

impl Platform for Psx {
    fn name(&self) -> &'static str {
        "psx"
    }

    fn description(&self) -> &'static str {
        "Sony PlayStation (PS-X EXE executable, hardware register symbols)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &MIPS
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(LOAD, None, Span::default()).expect("no region is open yet");
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "psx_entry" => set(ctx, args, span, "psx_entry"),
            "psx_stack" => set(ctx, args, span, "psx_stack"),
            "psx_gp" => set(ctx, args, span, "psx_gp"),
            "psx_bss" => bss(ctx, args, span),
            "psx_region" => region(ctx, args, span),
            "org" if !ctx.bytes.is_empty() => Err(ctx.error(span, "a PS-X EXE is loaded in one piece: .org can only come before the code")),
            _ => return None,
        })
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if ctx.bytes.is_empty() {
            return Ok(());
        }
        let start = ctx.cursor() - ctx.bytes.len() as i64;
        let pad = (HEADER_LEN - ctx.bytes.len() % HEADER_LEN) % HEADER_LEN;
        ctx.bytes.resize(ctx.bytes.len() + pad, 0);
        let flag = |k: &str, default: i64| ctx.flags.get(k).copied().unwrap_or(default) as u32;
        let mut h = vec![0u8; HEADER_LEN];
        h[..8].copy_from_slice(b"PS-X EXE");
        let mut put = |at: usize, v: u32| h[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0x10, flag("psx_entry", start));
        put(0x14, flag("psx_gp", 0));
        put(0x18, start as u32);
        put(0x1C, ctx.bytes.len() as u32);
        put(0x28, flag("psx_bss_start", 0));
        put(0x2C, flag("psx_bss_size", 0));
        put(0x30, flag("psx_stack", STACK));
        let marker = REGIONS[flag("psx_region", 0) as usize].1.as_bytes();
        h[0x4C..0x4C + marker.len()].copy_from_slice(marker);
        ctx.bytes.splice(0..0, h);
        for l in ctx.listing.iter_mut() {
            l.offset += HEADER_LEN;
        }
        Ok(())
    }
}

fn set(ctx: &mut Ctx, args: &[Operand], span: Span, key: &'static str) -> Result<()> {
    let [a] = args else { return Err(ctx.error(span, format!("'.{}' takes an address", key))) };
    let v = ctx.value(a)?;
    let v = ctx.check_range(v, -(1 << 31), (1 << 32) - 1, a.span)?;
    ctx.flags.insert(key, v);
    Ok(())
}

fn bss(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    let [a, b] = args else { return Err(ctx.error(span, "'.psx_bss' takes a start address and a size")) };
    let start = ctx.value(a)?;
    let start = ctx.check_range(start, 0, (1 << 32) - 1, a.span)?;
    let size = ctx.value(b)?;
    let size = ctx.check_range(size, 0, (1 << 32) - 1, b.span)?;
    ctx.flags.insert("psx_bss_start", start);
    ctx.flags.insert("psx_bss_size", size);
    Ok(())
}

fn region(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    let name = match args {
        [a] => a.string().map(|s| String::from_utf8_lossy(s).into_owned()).or_else(|| match a.tokens.as_slice() {
            [t] => t.ident().map(str::to_string),
            _ => None,
        }),
        _ => None,
    };
    let Some(name) = name else { return Err(ctx.error(span, "'.psx_region' takes na, eu or jp")) };
    let n = name.to_ascii_lowercase();
    match REGIONS.iter().position(|r| r.0.contains(&n.as_str())) {
        Some(i) => {
            ctx.flags.insert("psx_region", i as i64);
            Ok(())
        }
        None => Err(ctx.error(span, "'.psx_region' takes na, eu or jp")),
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn long(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn exe_header() {
        let out = assemble_str("nop\nmain: la $a0, GP0\nj main\nnop\n.psx_entry main\n.psx_region eu", "psx", &NoFs).unwrap().bytes;
        assert_eq!(out.len(), 0x1000);
        assert_eq!(&out[..8], b"PS-X EXE");
        assert_eq!(long(&out, 0x10), 0x8001_0004);
        assert_eq!(long(&out, 0x18), 0x8001_0000);
        assert_eq!(long(&out, 0x1C), 0x800);
        assert_eq!(long(&out, 0x30), 0x801F_FFF0);
        assert!(out[0x4C..].starts_with(b"Sony Computer Entertainment Inc. for Europe area\0"));
        // la of a constant: lui + ori
        assert_eq!(long(&out, 0x804), 0x3C04_1F80);
        assert_eq!(long(&out, 0x808), 0x3484_1810);
        assert_eq!(long(&out, 0x80C), 0x0800_4001);
    }

    #[test]
    fn org_and_errors() {
        let out = assemble_str(".org 0x80100000\nnop", "psx", &NoFs).unwrap().bytes;
        assert_eq!(long(&out, 0x18), 0x8010_0000);
        assert_eq!(long(&out, 0x10), 0x8010_0000);
        assert!(assemble_str("nop\n.org 0x80100000\nnop", "psx", &NoFs).is_err());
        assert!(assemble_str(".psx_region mars", "psx", &NoFs).is_err());
    }
}
