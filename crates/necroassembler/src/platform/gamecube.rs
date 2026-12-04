//! Nintendo GameCube executables (DOL). Wii DOLs use the same format.
//!
//! The code is assembled from $80003100 (`.org` can move it before the first instruction) and
//! written after the 256-byte header as one text section, padded to a multiple of 32 bytes.
//! The program starts at its first byte unless `.dol_entry label` says otherwise;
//! `.dol_bss start, size` describes memory the loader clears before starting it.
//!
//! Hardware registers (`VI`, `PI`, `GX_FIFO`, `VI_TFBL`...) and the special purpose registers
//! of the Gekko (`HID0`, `HID2`, `GQR0`..`GQR7`...) are predefined.

use crate::asm::Ctx;
use crate::cpu::{ppc::PPC, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct GameCube;

pub const LOAD: i64 = 0x8000_3100;
const HEADER_LEN: usize = 0x100;

const SYMBOLS: &[(&str, i64)] = &[
    ("MEM1", 0x8000_0000),
    ("MEM1_UNCACHED", 0xC000_0000),
    ("CP", 0xCC00_0000),
    ("PE", 0xCC00_1000),
    ("VI", 0xCC00_2000),
    ("PI", 0xCC00_3000),
    ("MI", 0xCC00_4000),
    ("DSP", 0xCC00_5000),
    ("DI", 0xCC00_6000),
    ("SI", 0xCC00_6400),
    ("EXI", 0xCC00_6800),
    ("AI", 0xCC00_6C00),
    ("GX_FIFO", 0xCC00_8000),
    // video interface
    ("VI_VTR", 0xCC00_2000),
    ("VI_DCR", 0xCC00_2002),
    ("VI_HTR0", 0xCC00_2004),
    ("VI_HTR1", 0xCC00_2008),
    ("VI_VTO", 0xCC00_200C),
    ("VI_VTE", 0xCC00_2010),
    ("VI_BBEI", 0xCC00_2014),
    ("VI_BBOI", 0xCC00_2018),
    ("VI_TFBL", 0xCC00_201C),
    ("VI_TFBR", 0xCC00_2020),
    ("VI_BFBL", 0xCC00_2024),
    ("VI_BFBR", 0xCC00_2028),
    ("VI_DPV", 0xCC00_202C),
    ("VI_DPH", 0xCC00_202E),
    ("VI_DI0", 0xCC00_2030),
    ("VI_DI1", 0xCC00_2034),
    ("VI_DI2", 0xCC00_2038),
    ("VI_DI3", 0xCC00_203C),
    ("VI_HSW", 0xCC00_2048),
    ("VI_HSR", 0xCC00_204A),
    ("VI_VISEL", 0xCC00_206E),
    // processor interface
    ("PI_INTSR", 0xCC00_3000),
    ("PI_INTMR", 0xCC00_3004),
    ("PI_FIFO_BASE", 0xCC00_300C),
    ("PI_FIFO_END", 0xCC00_3010),
    ("PI_FIFO_WP", 0xCC00_3014),
    // audio
    ("DSP_AR_DMA_MMADDR", 0xCC00_5020),
    ("DSP_AR_DMA_ARADDR", 0xCC00_5024),
    ("DSP_AR_DMA_CNT", 0xCC00_5028),
    ("DSP_AI_DMA_START", 0xCC00_5030),
    ("DSP_AI_DMA_CNT", 0xCC00_5036),
    ("AI_CR", 0xCC00_6C00),
    ("AI_VR", 0xCC00_6C04),
    // special purpose registers of the Gekko and Broadway
    ("GQR0", 912),
    ("GQR1", 913),
    ("GQR2", 914),
    ("GQR3", 915),
    ("GQR4", 916),
    ("GQR5", 917),
    ("GQR6", 918),
    ("GQR7", 919),
    ("HID2", 920),
    ("WPAR", 921),
    ("DMA_U", 922),
    ("DMA_L", 923),
    ("HID0", 1008),
    ("HID1", 1009),
    ("IABR", 1010),
    ("HID4", 1011),
    ("DABR", 1013),
    ("L2CR", 1017),
    ("ICTC", 1019),
];

impl Platform for GameCube {
    fn name(&self) -> &'static str {
        "gamecube"
    }

    fn description(&self) -> &'static str {
        "Nintendo GameCube and Wii (DOL executable, hardware register symbols)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &PPC
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(LOAD, None, Span::default()).expect("no region is open yet");
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "dol_entry" => {
                let [a] = args else { return Some(Err(ctx.error(span, "'.dol_entry' takes an address"))) };
                address(ctx, a).map(|v| {
                    ctx.flags.insert("dol_entry", v);
                })
            }
            "dol_bss" => {
                let [a, b] = args else { return Some(Err(ctx.error(span, "'.dol_bss' takes a start address and a size"))) };
                address(ctx, a).and_then(|start| {
                    let size = address(ctx, b)?;
                    ctx.flags.insert("dol_bss_start", start);
                    ctx.flags.insert("dol_bss_size", size);
                    Ok(())
                })
            }
            "org" if !ctx.bytes.is_empty() => Err(ctx.error(span, "a DOL is loaded in one piece here: .org can only come before the code")),
            _ => return None,
        })
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if ctx.bytes.is_empty() {
            return Ok(());
        }
        let start = ctx.cursor() - ctx.bytes.len() as i64;
        let pad = (32 - ctx.bytes.len() % 32) % 32;
        ctx.bytes.resize(ctx.bytes.len() + pad, 0);
        let flag = |k: &str, default: i64| ctx.flags.get(k).copied().unwrap_or(default) as u32;
        let mut h = vec![0u8; HEADER_LEN];
        let mut put = |at: usize, v: u32| h[at..at + 4].copy_from_slice(&v.to_be_bytes());
        // text section 0: file offset, load address, size
        put(0x00, HEADER_LEN as u32);
        put(0x48, start as u32);
        put(0x90, ctx.bytes.len() as u32);
        put(0xD8, flag("dol_bss_start", 0));
        put(0xDC, flag("dol_bss_size", 0));
        put(0xE0, flag("dol_entry", start));
        ctx.bytes.splice(0..0, h);
        for l in ctx.listing.iter_mut() {
            l.offset += HEADER_LEN;
        }
        Ok(())
    }
}

fn address(ctx: &mut Ctx, a: &Operand) -> Result<i64> {
    let v = ctx.value(a)?;
    ctx.check_range(v, 0, (1 << 32) - 1, a.span)
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn long(b: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn dol_header() {
        let out = assemble_str("nop\nmain: lis r3, VI@h\nb main\n.dol_entry main\n.dol_bss 0x80100000, 0x1000", "gamecube", &NoFs).unwrap().bytes;
        assert_eq!(out.len(), 0x100 + 32);
        assert_eq!(long(&out, 0x00), 0x100);
        assert_eq!(long(&out, 0x48), 0x8000_3100);
        assert_eq!(long(&out, 0x90), 32);
        assert_eq!(long(&out, 0xD8), 0x8010_0000);
        assert_eq!(long(&out, 0xDC), 0x1000);
        assert_eq!(long(&out, 0xE0), 0x8000_3104);
        assert_eq!(long(&out, 0x100), 0x6000_0000);
        assert_eq!(long(&out, 0x104), 0x3C60_CC00);
        assert_eq!(long(&out, 0x108), 0x4BFF_FFFC);
    }

    #[test]
    fn org_and_symbols() {
        let out = assemble_str(".org 0x80004000\nmtspr GQR0, r3", "gamecube", &NoFs).unwrap().bytes;
        assert_eq!(long(&out, 0x48), 0x8000_4000);
        assert_eq!(long(&out, 0xE0), 0x8000_4000);
        assert_eq!(long(&out, 0x100), 0x7C70_E3A6);
        assert!(assemble_str("nop\n.org 0x80100000\nnop", "gamecube", &NoFs).is_err());
    }

    #[test]
    fn floats() {
        let out = assemble_str("nop
.float 1.25, -0.5, 2, 1.5e-3
.double -111.5", "gamecube", &NoFs).unwrap().bytes;
        let mut want = Vec::new();
        for f in [1.25f32, -0.5, 2.0, 1.5e-3] {
            want.extend(f.to_be_bytes());
        }
        want.extend((-111.5f64).to_be_bytes());
        assert!(out.windows(want.len()).any(|w| w == &want[..]));
    }
}
