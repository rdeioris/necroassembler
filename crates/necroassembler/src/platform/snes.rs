//! Super Nintendo cartridges (LoROM by default, HiROM with `.cartridge_hirom`).
//!
//! Assembly starts at $008000, where the first 32 KiB of a LoROM cartridge appear. The bytes
//! go into the ROM in source order, so each bank is filled to its end with
//! `.org $008000 $00FFFF`, `.org $018000 $01FFFF` and so on. `.cartridge` asks for the internal
//! header at $00FFC0 (ROM offset $7FC0, or $FFC0 for HiROM): when assembly ends the ROM is
//! padded to a power of two, and the title, map mode, sizes, interrupt vectors and checksum are
//! filled in. That area of the bank must be left free.
//!
//! The SPC700 code for the sound CPU goes in the same source, after `.spc700` (`.p816` switches
//! back), usually inside `.logical $0200` … `.endlogical` so that it is assembled for the address
//! the boot ROM will copy it to.

use crate::asm::Ctx;
use crate::cpu::{wdc65816::W65816, Cpu};
use crate::diag::{Result, Span};
use crate::directives::bytes_args;
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Snes;

const LOAD: i64 = 0x00_8000;

const SYMBOLS: &[(&str, i64)] = &[
    // PPU
    ("INIDISP", 0x2100),
    ("OBSEL", 0x2101),
    ("OAMADDL", 0x2102),
    ("OAMADDH", 0x2103),
    ("OAMDATA", 0x2104),
    ("BGMODE", 0x2105),
    ("MOSAIC", 0x2106),
    ("BG1SC", 0x2107),
    ("BG2SC", 0x2108),
    ("BG3SC", 0x2109),
    ("BG4SC", 0x210A),
    ("BG12NBA", 0x210B),
    ("BG34NBA", 0x210C),
    ("BG1HOFS", 0x210D),
    ("BG1VOFS", 0x210E),
    ("BG2HOFS", 0x210F),
    ("BG2VOFS", 0x2110),
    ("BG3HOFS", 0x2111),
    ("BG3VOFS", 0x2112),
    ("BG4HOFS", 0x2113),
    ("BG4VOFS", 0x2114),
    ("VMAIN", 0x2115),
    ("VMADDL", 0x2116),
    ("VMADDH", 0x2117),
    ("VMDATAL", 0x2118),
    ("VMDATAH", 0x2119),
    ("M7SEL", 0x211A),
    ("M7A", 0x211B),
    ("M7B", 0x211C),
    ("M7C", 0x211D),
    ("M7D", 0x211E),
    ("M7X", 0x211F),
    ("M7Y", 0x2120),
    ("CGADD", 0x2121),
    ("CGDATA", 0x2122),
    ("W12SEL", 0x2123),
    ("W34SEL", 0x2124),
    ("WOBJSEL", 0x2125),
    ("TM", 0x212C),
    ("TS", 0x212D),
    ("TMW", 0x212E),
    ("TSW", 0x212F),
    ("CGWSEL", 0x2130),
    ("CGADSUB", 0x2131),
    ("COLDATA", 0x2132),
    ("SETINI", 0x2133),
    ("MPYL", 0x2134),
    ("MPYM", 0x2135),
    ("MPYH", 0x2136),
    ("SLHV", 0x2137),
    ("RDOAM", 0x2138),
    ("RDVRAML", 0x2139),
    ("RDVRAMH", 0x213A),
    ("RDCGRAM", 0x213B),
    ("OPHCT", 0x213C),
    ("OPVCT", 0x213D),
    ("STAT77", 0x213E),
    ("STAT78", 0x213F),
    // sound CPU ports, work RAM port
    ("APUIO0", 0x2140),
    ("APUIO1", 0x2141),
    ("APUIO2", 0x2142),
    ("APUIO3", 0x2143),
    ("WMDATA", 0x2180),
    ("WMADDL", 0x2181),
    ("WMADDM", 0x2182),
    ("WMADDH", 0x2183),
    // CPU
    ("JOYSER0", 0x4016),
    ("JOYSER1", 0x4017),
    ("NMITIMEN", 0x4200),
    ("WRIO", 0x4201),
    ("WRMPYA", 0x4202),
    ("WRMPYB", 0x4203),
    ("WRDIVL", 0x4204),
    ("WRDIVH", 0x4205),
    ("WRDIVB", 0x4206),
    ("HTIMEL", 0x4207),
    ("HTIMEH", 0x4208),
    ("VTIMEL", 0x4209),
    ("VTIMEH", 0x420A),
    ("MDMAEN", 0x420B),
    ("HDMAEN", 0x420C),
    ("MEMSEL", 0x420D),
    ("RDNMI", 0x4210),
    ("TIMEUP", 0x4211),
    ("HVBJOY", 0x4212),
    ("RDIO", 0x4213),
    ("RDDIVL", 0x4214),
    ("RDDIVH", 0x4215),
    ("RDMPYL", 0x4216),
    ("RDMPYH", 0x4217),
    ("JOY1L", 0x4218),
    ("JOY1H", 0x4219),
    ("JOY2L", 0x421A),
    ("JOY2H", 0x421B),
    // DMA channel 0 (channel n: + n * $10)
    ("DMAP0", 0x4300),
    ("BBAD0", 0x4301),
    ("A1T0L", 0x4302),
    ("A1T0H", 0x4303),
    ("A1B0", 0x4304),
    ("DAS0L", 0x4305),
    ("DAS0H", 0x4306),
    ("DASB0", 0x4307),
    ("A2A0L", 0x4308),
    ("A2A0H", 0x4309),
    ("NLTR0", 0x430A),
    // memory
    ("WRAM", 0x7E_0000),
];

/// Interrupt vectors: directive, offset in the header bank.
const VECTORS: [(&str, usize); 10] = [
    ("cartridge_cop", 0xFFE4),
    ("cartridge_brk", 0xFFE6),
    ("cartridge_abort", 0xFFE8),
    ("cartridge_nmi", 0xFFEA),
    ("cartridge_irq", 0xFFEE),
    ("cartridge_emu_cop", 0xFFF4),
    ("cartridge_emu_abort", 0xFFF8),
    ("cartridge_emu_nmi", 0xFFFA),
    ("cartridge_reset", 0xFFFC),
    ("cartridge_emu_irq", 0xFFFE),
];

fn arg(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str, max: i64) -> Result<i64> {
    let [a] = args else { return Err(ctx.error(span, format!("'.{}' takes one value", name))) };
    let v = ctx.value(a)?;
    ctx.check_range(v, 0, max, a.span)
}

impl Platform for Snes {
    fn name(&self) -> &'static str {
        "snes"
    }

    fn description(&self) -> &'static str {
        "Super Nintendo / Super Famicom (65C816 + SPC700, LoROM or HiROM header, checksum)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &W65816
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(LOAD, None, Span::default()).expect("no region is open yet");
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        if let Some((_, off)) = VECTORS.iter().find(|(n, _)| *n == name) {
            return Some(arg(ctx, args, span, name, 0xff_ffff).map(|v| {
                ctx.flags.insert(vector_key(*off), (v & 0xffff) | 0x1_0000);
            }));
        }
        Some(match name {
            "cartridge" => {
                if !args.is_empty() {
                    return Some(Err(ctx.error(span, "'.cartridge' takes no arguments (use the .cartridge_* directives)")));
                }
                ctx.flags.insert("snes_header", 1);
                Ok(())
            }
            "cartridge_hirom" => {
                ctx.flags.insert("snes_hirom", 1);
                Ok(())
            }
            "cartridge_fastrom" => {
                ctx.flags.insert("snes_fastrom", 1);
                Ok(())
            }
            "cartridge_title" => bytes_args(ctx, args).and_then(|b| {
                if b.len() > 21 {
                    return Err(ctx.error(span, "the title is at most 21 characters"));
                }
                let mut t = [b' '; 21];
                t[..b.len()].copy_from_slice(&b);
                for (i, c) in t.chunks(8).enumerate() {
                    let mut w = [0u8; 8];
                    w[..c.len()].copy_from_slice(c);
                    ctx.flags.insert(TITLE_KEYS[i], i64::from_le_bytes(w));
                }
                Ok(())
            }),
            "cartridge_region" => arg(ctx, args, span, name, 0xff).map(|v| {
                ctx.flags.insert("snes_region", v);
            }),
            "cartridge_version" => arg(ctx, args, span, name, 0xff).map(|v| {
                ctx.flags.insert("snes_version", v);
            }),
            "cartridge_sram" => arg(ctx, args, span, name, 1024).map(|v| {
                ctx.flags.insert("snes_sram", v);
            }),
            _ => return None,
        })
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if !ctx.flags.contains_key("snes_header") {
            return Ok(());
        }
        let hirom = ctx.flags.contains_key("snes_hirom");
        let header = if hirom { 0xFFC0 } else { 0x7FC0 };
        let fill = ctx.flags.get("fill").copied().unwrap_or(0) as u8;
        if ctx.final_pass && ctx.bytes.len() > header && ctx.bytes[header..ctx.bytes.len().min(header + 64)].iter().any(|b| *b != fill) {
            return Err(ctx.error(Span::default(), format!(
                "code overlaps the cartridge header at {} (ROM offset ${:X}): end the bank before it",
                if hirom { "$C0FFC0" } else { "$00FFC0" },
                header
            )));
        }
        // a power of two, at least the bank with the header
        let mut size = header + 64;
        size = size.max(ctx.bytes.len()).next_power_of_two();
        ctx.bytes.resize(size, fill);

        let h = &mut ctx.bytes[header..header + 64];
        let mut title = [b' '; 21];
        for (i, k) in TITLE_KEYS.iter().enumerate() {
            if let Some(v) = ctx.flags.get(k) {
                let w = v.to_le_bytes();
                let n = (21 - i * 8).min(8);
                title[i * 8..i * 8 + n].copy_from_slice(&w[..n]);
            }
        }
        h[..21].copy_from_slice(&title);
        h[0x15] = if hirom { 0x21 } else { 0x20 } | if ctx.flags.contains_key("snes_fastrom") { 0x10 } else { 0 };
        let sram = ctx.flags.get("snes_sram").copied().unwrap_or(0);
        h[0x16] = if sram > 0 { 0x02 } else { 0x00 };
        h[0x17] = (size / 1024).trailing_zeros() as u8;
        h[0x18] = if sram > 0 { (sram as u64).next_power_of_two().trailing_zeros() as u8 } else { 0 };
        h[0x19] = ctx.flags.get("snes_region").copied().unwrap_or(1) as u8;
        h[0x1A] = 0x00;
        h[0x1B] = ctx.flags.get("snes_version").copied().unwrap_or(0) as u8;
        h[0x1C..0x20].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
        for (_, off) in VECTORS {
            let v = ctx.flags.get(vector_key(off)).copied().unwrap_or(0) as u16;
            let at = off - 0xFFC0;
            h[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        let sum = ctx.bytes.iter().fold(0u16, |a, b| a.wrapping_add(*b as u16));
        let h = &mut ctx.bytes[header..header + 64];
        h[0x1C..0x1E].copy_from_slice(&(!sum).to_le_bytes());
        h[0x1E..0x20].copy_from_slice(&sum.to_le_bytes());
        Ok(())
    }
}

const TITLE_KEYS: [&str; 3] = ["snes_title0", "snes_title1", "snes_title2"];

fn vector_key(off: usize) -> &'static str {
    match off {
        0xFFE4 => "snes_v_cop",
        0xFFE6 => "snes_v_brk",
        0xFFE8 => "snes_v_abort",
        0xFFEA => "snes_v_nmi",
        0xFFEE => "snes_v_irq",
        0xFFF4 => "snes_v_ecop",
        0xFFF8 => "snes_v_eabort",
        0xFFFA => "snes_v_enmi",
        0xFFFC => "snes_v_reset",
        _ => "snes_v_eirq",
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header() {
        let src = ".cartridge\n.cartridge_title \"NECRO\"\n.cartridge_reset start\n.cartridge_nmi nmi\n\
                   start: sei\nclc\nxce\nforever: bra forever\nnmi: rti";
        let out = assemble_str(src, "snes", &NoFs).unwrap();
        let b = &out.bytes;
        assert_eq!(b.len(), 0x8000);
        assert_eq!(&b[..6], &[0x78, 0x18, 0xFB, 0x80, 0xFE, 0x40]);
        assert_eq!(&b[0x7FC0..0x7FD5], b"NECRO                ");
        assert_eq!(b[0x7FD5], 0x20);
        assert_eq!(b[0x7FD7], 5); // 32 KiB
        assert_eq!(&b[0x7FFC..0x7FFE], &[0x00, 0x80]);
        assert_eq!(&b[0x7FEA..0x7FEC], &[0x05, 0x80]);
        let sum = u16::from_le_bytes([b[0x7FDE], b[0x7FDF]]);
        let comp = u16::from_le_bytes([b[0x7FDC], b[0x7FDD]]);
        assert_eq!(sum ^ comp, 0xFFFF);
        assert_eq!(b.iter().fold(0u16, |a, x| a.wrapping_add(*x as u16)), sum);
        assert!(out.symbols.contains(&("start".to_string(), 0x8000)));
    }

    #[test]
    fn banks_and_overlap() {
        let src = ".cartridge\n.org $008000 $00FFBF\nnop\n.org $00FFC0 $00FFFF\n.org $018000\nlda $018000";
        let out = assemble_str(src, "snes", &NoFs).unwrap();
        assert_eq!(out.bytes.len(), 0x10000);
        assert_eq!(&out.bytes[0x8000..0x8004], &[0xAF, 0x00, 0x80, 0x01]);
        assert_eq!(out.bytes[0x7FD7], 6); // 64 KiB
        assert!(assemble_str(".cartridge\n.goto $00FFD0\nnop", "snes", &NoFs).is_err());
    }
}
