//! Sega Saturn programs for the master SH-2.
//!
//! The code is assembled from $06004000, in the high work RAM, and written after a 256-byte
//! header laid out like the IP.BIN of a Saturn disc: the system name, product number,
//! version, date, areas, title, the stacks and where the program goes (`1st read address`
//! and size). The output is a cartridge image: necroassembler's stand-in BIOS
//! (tests/emulator/support/saturn_bios.s) copies the program from the cartridge into the work
//! RAM and starts it, the way the real BIOS starts the first file of a disc. The image is
//! padded to a power of two, like a ROM cartridge.
//!
//! - `.saturn_title "text"` (up to 112 characters), `.saturn_product "text"` (10),
//!   `.saturn_version "V1.000"` (6), `.saturn_date "YYYYMMDD"`, `.saturn_area "JTUE"` (10),
//! - `.saturn_stack address` the master SH-2's stack (the default is the load address: the
//!   stack grows down from it), `.saturn_slave_stack address`.
//!
//! Hardware registers are predefined: VDP1, VDP2 (`TVMD`, `BGON`, `CHCTLA`...), the SCU
//! (`IMS`, `IST`, `D0R`...), the SMPC (`SMPC_COMREG`, `SMPC_SF`...), the sound RAM and the
//! SCSP, and the memory areas (`WRAM_LOW`, `WRAM_HIGH`, `VDP2_VRAM`, `VDP2_CRAM`...).

use crate::asm::Ctx;
use crate::cpu::{sh2::Sh2, Cpu};
use crate::diag::{Result, Span};
use crate::lexer::Tok;
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Saturn;

pub const LOAD: i64 = 0x0600_4000;
const HEADER_LEN: usize = 0x100;
/// High work RAM ends here.
const RAM_END: i64 = 0x0610_0000;

static SH2: Sh2 = Sh2;

/// Text fields of the header: (directive, offset, length, flag keys, default).
const FIELDS: &[(&str, usize, usize, &[&str], &str)] = &[
    ("saturn_product", 0x20, 10, &["sat_prod0", "sat_prod1"], "NECRO-0000"),
    ("saturn_version", 0x2A, 6, &["sat_ver"], "V1.000"),
    ("saturn_date", 0x30, 8, &["sat_date"], "20260101"),
    ("saturn_area", 0x40, 10, &["sat_area0", "sat_area1"], "JTUE"),
    (
        "saturn_title",
        0x60,
        112,
        &[
            "sat_t0", "sat_t1", "sat_t2", "sat_t3", "sat_t4", "sat_t5", "sat_t6", "sat_t7", "sat_t8", "sat_t9", "sat_t10", "sat_t11", "sat_t12",
            "sat_t13",
        ],
        "NECROASSEMBLER",
    ),
];

const SYMBOLS: &[(&str, i64)] = &[
    // memory
    ("BIOS", 0x0000_0000),
    ("SMPC", 0x0010_0000),
    ("BACKUP_RAM", 0x0018_0000),
    ("WRAM_LOW", 0x0020_0000),
    ("CART", 0x0200_0000),
    ("WRAM_HIGH", 0x0600_0000),
    ("CACHE_THROUGH", 0x2000_0000),
    ("SOUND_RAM", 0x25A0_0000),
    ("SCSP", 0x25B0_0000),
    ("SCSP_CONTROL", 0x25B0_0400),
    ("VDP1_VRAM", 0x25C0_0000),
    ("VDP1_FB", 0x25C8_0000),
    ("VDP2_VRAM", 0x25E0_0000),
    ("VDP2_CRAM", 0x25F0_0000),
    // SMPC
    ("SMPC_IREG0", 0x2010_0001),
    ("SMPC_IREG1", 0x2010_0003),
    ("SMPC_IREG2", 0x2010_0005),
    ("SMPC_COMREG", 0x2010_001F),
    ("SMPC_OREG0", 0x2010_0021),
    ("SMPC_SR", 0x2010_0061),
    ("SMPC_SF", 0x2010_0063),
    ("SMPC_PDR1", 0x2010_0075),
    ("SMPC_PDR2", 0x2010_0077),
    ("SMPC_DDR1", 0x2010_0079),
    ("SMPC_DDR2", 0x2010_007B),
    ("SMPC_IOSEL", 0x2010_007D),
    ("SMPC_EXLE", 0x2010_007F),
    // SCU
    ("D0R", 0x25FE_0000),
    ("D0W", 0x25FE_0004),
    ("D0C", 0x25FE_0008),
    ("D0AD", 0x25FE_000C),
    ("D0EN", 0x25FE_0010),
    ("D0MD", 0x25FE_0014),
    ("D1R", 0x25FE_0020),
    ("D1W", 0x25FE_0024),
    ("D1C", 0x25FE_0028),
    ("D1AD", 0x25FE_002C),
    ("D1EN", 0x25FE_0030),
    ("D1MD", 0x25FE_0034),
    ("DSTA", 0x25FE_007C),
    ("T0C", 0x25FE_0090),
    ("T1S", 0x25FE_0094),
    ("T1MD", 0x25FE_0098),
    ("IMS", 0x25FE_00A0),
    ("IST", 0x25FE_00A4),
    ("ASR0", 0x25FE_00B0),
    ("ASR1", 0x25FE_00B4),
    ("AREF", 0x25FE_00B8),
    ("RSEL", 0x25FE_00C4),
    // VDP1
    ("TVMR", 0x25D0_0000),
    ("FBCR", 0x25D0_0002),
    ("PTMR", 0x25D0_0004),
    ("EWDR", 0x25D0_0006),
    ("EWLR", 0x25D0_0008),
    ("EWRR", 0x25D0_000A),
    ("ENDR", 0x25D0_000C),
    ("EDSR", 0x25D0_0010),
    ("LOPR", 0x25D0_0012),
    ("COPR", 0x25D0_0014),
    ("MODR", 0x25D0_0016),
    // VDP2
    ("TVMD", 0x25F8_0000),
    ("EXTEN", 0x25F8_0002),
    ("TVSTAT", 0x25F8_0004),
    ("VRSIZE", 0x25F8_0006),
    ("HCNT", 0x25F8_0008),
    ("VCNT", 0x25F8_000A),
    ("RAMCTL", 0x25F8_000E),
    ("CYCA0L", 0x25F8_0010),
    ("CYCA0U", 0x25F8_0012),
    ("CYCA1L", 0x25F8_0014),
    ("CYCA1U", 0x25F8_0016),
    ("CYCB0L", 0x25F8_0018),
    ("CYCB0U", 0x25F8_001A),
    ("CYCB1L", 0x25F8_001C),
    ("CYCB1U", 0x25F8_001E),
    ("BGON", 0x25F8_0020),
    ("MZCTL", 0x25F8_0022),
    ("SFSEL", 0x25F8_0024),
    ("SFCODE", 0x25F8_0026),
    ("CHCTLA", 0x25F8_0028),
    ("CHCTLB", 0x25F8_002A),
    ("BMPNA", 0x25F8_002C),
    ("BMPNB", 0x25F8_002E),
    ("PNCN0", 0x25F8_0030),
    ("PNCN1", 0x25F8_0032),
    ("PNCN2", 0x25F8_0034),
    ("PNCN3", 0x25F8_0036),
    ("PNCR", 0x25F8_0038),
    ("PLSZ", 0x25F8_003A),
    ("MPOFN", 0x25F8_003C),
    ("MPOFR", 0x25F8_003E),
    ("MPABN0", 0x25F8_0040),
    ("MPCDN0", 0x25F8_0042),
    ("MPABN1", 0x25F8_0044),
    ("MPCDN1", 0x25F8_0046),
    ("MPABN2", 0x25F8_0048),
    ("MPCDN2", 0x25F8_004A),
    ("MPABN3", 0x25F8_004C),
    ("MPCDN3", 0x25F8_004E),
    ("SCXIN0", 0x25F8_0070),
    ("SCXDN0", 0x25F8_0072),
    ("SCYIN0", 0x25F8_0074),
    ("SCYDN0", 0x25F8_0076),
    ("ZMXIN0", 0x25F8_0078),
    ("ZMXDN0", 0x25F8_007A),
    ("ZMYIN0", 0x25F8_007C),
    ("ZMYDN0", 0x25F8_007E),
    ("SCXIN1", 0x25F8_0080),
    ("SCXDN1", 0x25F8_0082),
    ("SCYIN1", 0x25F8_0084),
    ("SCYDN1", 0x25F8_0086),
    ("ZMXIN1", 0x25F8_0088),
    ("ZMXDN1", 0x25F8_008A),
    ("ZMYIN1", 0x25F8_008C),
    ("ZMYDN1", 0x25F8_008E),
    ("SCXN2", 0x25F8_0090),
    ("SCYN2", 0x25F8_0092),
    ("SCXN3", 0x25F8_0094),
    ("SCYN3", 0x25F8_0096),
    ("ZMCTL", 0x25F8_0098),
    ("SCRCTL", 0x25F8_009A),
    ("LSTA0U", 0x25F8_00A0),
    ("LSTA0L", 0x25F8_00A2),
    ("LSTA1U", 0x25F8_00A4),
    ("LSTA1L", 0x25F8_00A6),
    ("LCTAU", 0x25F8_00A8),
    ("LCTAL", 0x25F8_00AA),
    ("BKTAU", 0x25F8_00AC),
    ("BKTAL", 0x25F8_00AE),
    ("WPSX0", 0x25F8_00C0),
    ("WPSY0", 0x25F8_00C2),
    ("WPEX0", 0x25F8_00C4),
    ("WPEY0", 0x25F8_00C6),
    ("WCTLA", 0x25F8_00D0),
    ("WCTLB", 0x25F8_00D2),
    ("WCTLC", 0x25F8_00D4),
    ("WCTLD", 0x25F8_00D6),
    ("SPCTL", 0x25F8_00E0),
    ("SDCTL", 0x25F8_00E2),
    ("CRAOFA", 0x25F8_00E4),
    ("CRAOFB", 0x25F8_00E6),
    ("LNCLEN", 0x25F8_00E8),
    ("SFPRMD", 0x25F8_00EA),
    ("CCCTL", 0x25F8_00EC),
    ("SFCCMD", 0x25F8_00EE),
    ("PRISA", 0x25F8_00F0),
    ("PRISB", 0x25F8_00F2),
    ("PRISC", 0x25F8_00F4),
    ("PRISD", 0x25F8_00F6),
    ("PRINA", 0x25F8_00F8),
    ("PRINB", 0x25F8_00FA),
    ("PRIR", 0x25F8_00FC),
    ("CCRSA", 0x25F8_0100),
    ("CCRNA", 0x25F8_0108),
    ("CCRNB", 0x25F8_010A),
    ("CCRR", 0x25F8_010C),
    ("CCRLB", 0x25F8_010E),
    ("CLOFEN", 0x25F8_0110),
    ("CLOFSL", 0x25F8_0112),
    ("COAR", 0x25F8_0114),
    ("COAG", 0x25F8_0116),
    ("COAB", 0x25F8_0118),
    ("COBR", 0x25F8_011A),
    ("COBG", 0x25F8_011C),
    ("COBB", 0x25F8_011E),
];

fn text(ctx: &Ctx, args: &[Operand], span: Span, name: &str, len: usize) -> Result<Vec<u8>> {
    let [a] = args else { return Err(ctx.error(span, format!("'.{}' takes a string", name))) };
    let Some(s) = a.string() else { return Err(ctx.error(a.span, format!("'.{}' takes a string", name))) };
    if s.len() > len {
        return Err(ctx.error(a.span, format!("'.{}' is at most {} characters", name, len)));
    }
    if a.tokens.iter().any(|t| !matches!(t.tok, Tok::Str(_))) {
        return Err(ctx.error(a.span, format!("'.{}' takes a string", name)));
    }
    Ok(s.to_vec())
}

fn set(ctx: &mut Ctx, args: &[Operand], span: Span, key: &'static str) -> Result<()> {
    let [a] = args else { return Err(ctx.error(span, format!("'.{}' takes an address", key))) };
    let v = ctx.value(a)?;
    let v = ctx.check_range(v, 0, (1 << 32) - 1, a.span)?;
    ctx.flags.insert(key, v);
    Ok(())
}

impl Platform for Saturn {
    fn name(&self) -> &'static str {
        "saturn"
    }

    fn description(&self) -> &'static str {
        "Sega Saturn (master SH-2 program with an IP.BIN-style header, hardware register symbols)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &SH2
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.set_org(LOAD, None, Span::default()).expect("no region is open yet");
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        if let Some(&(_, _, len, keys, _)) = FIELDS.iter().find(|f| f.0 == name) {
            return Some(text(ctx, args, span, name, len).map(|b| {
                let mut t = vec![b' '; keys.len() * 8];
                t[..b.len()].copy_from_slice(&b);
                for (k, c) in keys.iter().zip(t.chunks(8)) {
                    ctx.flags.insert(k, i64::from_le_bytes(c.try_into().unwrap()));
                }
            }));
        }
        Some(match name {
            "saturn_stack" => set(ctx, args, span, "sat_stack"),
            "saturn_slave_stack" => set(ctx, args, span, "sat_slave_stack"),
            "org" if !ctx.bytes.is_empty() => Err(ctx.error(span, "the program is loaded in one piece: .org can only come before the code")),
            _ => return None,
        })
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        if ctx.bytes.is_empty() {
            return Ok(());
        }
        let start = ctx.cursor() - ctx.bytes.len() as i64;
        if ctx.final_pass && ctx.cursor() > RAM_END {
            return Err(ctx.error(Span::default(), format!("the program does not fit in the work RAM (it ends at ${:08X})", ctx.cursor())));
        }
        // whole longwords, as the loader copies them
        let pad = (4 - ctx.bytes.len() % 4) % 4;
        ctx.bytes.resize(ctx.bytes.len() + pad, 0);
        let mut h = vec![b' '; HEADER_LEN];
        h[..16].copy_from_slice(b"SEGA SEGASATURN ");
        h[0x10..0x20].copy_from_slice(b"NECROASSEMBLER  ");
        h[0x38..0x40].copy_from_slice(b"CD-1/1  ");
        h[0x50] = b'J';
        for &(_, at, len, keys, default) in FIELDS {
            let field = &mut h[at..at + len];
            if ctx.flags.contains_key(keys[0]) {
                let mut t = Vec::with_capacity(keys.len() * 8);
                for k in keys {
                    t.extend_from_slice(&ctx.flags.get(k).copied().unwrap_or(0x2020_2020_2020_2020).to_le_bytes());
                }
                field.copy_from_slice(&t[..len]);
            } else {
                field[..default.len()].copy_from_slice(default.as_bytes());
            }
        }
        h[0xD0..0x100].fill(0);
        let mut put = |at: usize, v: u32| h[at..at + 4].copy_from_slice(&v.to_be_bytes());
        put(0xE0, HEADER_LEN as u32);
        put(0xE8, ctx.flags.get("sat_stack").copied().unwrap_or(start) as u32);
        put(0xEC, ctx.flags.get("sat_slave_stack").copied().unwrap_or(0x0600_2000) as u32);
        put(0xF0, start as u32);
        put(0xF4, ctx.bytes.len() as u32);
        ctx.bytes.splice(0..0, h);
        // a cartridge is a power of two in size (emulators mirror smaller images by masking)
        let size = ctx.bytes.len().next_power_of_two();
        ctx.bytes.resize(size, 0);
        for l in ctx.listing.iter_mut() {
            l.offset += HEADER_LEN;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    #[test]
    fn header() {
        let out = assemble_str(".saturn_title \"NECRO TEST\"\nstart: bra start\nnop", "saturn", &NoFs).unwrap();
        let b = &out.bytes;
        assert_eq!(b.len(), 0x200);
        assert_eq!(&b[..16], b"SEGA SEGASATURN ");
        assert_eq!(&b[0x60..0x6C], b"NECRO TEST  ");
        assert_eq!(&b[0x2A..0x30], b"V1.000");
        assert_eq!(&b[0xF0..0xF8], &[0x06, 0x00, 0x40, 0x00, 0, 0, 0, 4]);
        assert_eq!(&b[0x100..0x104], &[0xAF, 0xFE, 0x00, 0x09]);
        assert_eq!(out.symbols.iter().find(|s| s.0 == "start").unwrap().1, 0x0600_4000);
    }
}
