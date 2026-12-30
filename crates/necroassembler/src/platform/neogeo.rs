//! SNK Neo Geo cartridges (AES and MVS).
//!
//! A cartridge has a ROM for each chip that reads one, and each is a section: `.prom` (the 68000's
//! program, where a source starts), `.srom` (fix tiles), `.mrom` (the Z80's program), `.vrom` (ADPCM
//! samples) and `.crom` (sprite tiles). `.prom 1`, `.prom 2`, ... are the 1 MB banks seen at $200000.
//! The vector table comes first in `.prom`, then `.cartridge user, ...` at $100 writes the header.
//!
//! The output is a `.neo` file (a header and every ROM, one after the other); [`NeoGeo::split`] takes it
//! apart into the files a ROM set has.

use crate::adpcm;
use crate::asm::{Ctx, Section};
use crate::cpu::{m68k::M68k, Cpu};
use crate::diag::{Result, Span};
use crate::directives::{bytes_args, rom_org, string_arg};
use crate::image::{fix_tiles, load, sprite_tiles};
use crate::parse::Operand;
use crate::platform::{Package, Platform};

pub struct NeoGeo;

/// The program's header in P.
const HEADER: usize = 0x100;
const HEADER_END: usize = 0x192;
/// An `rts` in the header's unused part, for the entries a program doesn't give.
const HEADER_RTS: usize = 0x140;
/// An empty list of settings, for the regions a program gives none for.
const HEADER_DIPS: usize = 0x150;

const MB: usize = 0x10_0000;
/// Where the 68000 sees the P ROM's banks.
const BANKS: i64 = 0x20_0000;
/// The boards' bank registers have up to three bits.
const MAX_BANK: i64 = 8;
/// The Z80's RAM starts here; below it is the M ROM.
const Z80_RAM: i64 = 0xF800;

/// The `.neo` file's header.
const NEO_HEADER: usize = 0x1000;
/// The section it is built in, after P's.
const NEO: usize = 1;

/// 8x8 fix tiles of `chips/font.rs`'s glyphs in necro-vm (one of its tests checks it), tile number =
/// character code, in colour 1.
const FONT: &[u8] = include_bytes!("neogeo_font.bin");

const SYMBOLS: &[(&str, i64)] = &[
    // The registers, as the NeoGeo Development Wiki names them (Memory mapped registers)
    ("REG_P1CNT", 0x300000),
    ("REG_DIPSW", 0x300001),
    ("REG_SYSTYPE", 0x300081),
    ("REG_SOUND", 0x320000),
    ("REG_STATUS_A", 0x320001),
    ("REG_P2CNT", 0x340000),
    ("REG_STATUS_B", 0x380000),
    ("REG_POUTPUT", 0x380001),
    ("REG_CRDBANK", 0x380011),
    ("REG_SLOT", 0x380021),
    ("REG_LEDLATCHES", 0x380031),
    ("REG_LEDDATA", 0x380041),
    ("REG_RTCCTRL", 0x380051),
    ("REG_RESETCC1", 0x380061),
    ("REG_RESETCC2", 0x380063),
    ("REG_RESETCL1", 0x380065),
    ("REG_RESETCL2", 0x380067),
    ("REG_SETCC1", 0x3800E1),
    ("REG_SETCC2", 0x3800E3),
    ("REG_SETCL1", 0x3800E5),
    ("REG_SETCL2", 0x3800E7),
    ("REG_NOSHADOW", 0x3A0001),
    ("REG_SHADOW", 0x3A0011),
    ("REG_SWPBIOS", 0x3A0003),
    ("REG_SWPROM", 0x3A0013),
    ("REG_CRDUNLOCK1", 0x3A0005),
    ("REG_CRDLOCK1", 0x3A0015),
    ("REG_CRDLOCK2", 0x3A0007),
    ("REG_CRDUNLOCK2", 0x3A0017),
    ("REG_CRDREGSEL", 0x3A0009),
    ("REG_CRDNORMAL", 0x3A0019),
    ("REG_BRDFIX", 0x3A000B),
    ("REG_CRTFIX", 0x3A001B),
    ("REG_SRAMLOCK", 0x3A000D),
    ("REG_SRAMUNLOCK", 0x3A001D),
    ("REG_PALBANK0", 0x3A000F),
    ("REG_PALBANK1", 0x3A001F),
    ("REG_VRAMADDR", 0x3C0000),
    ("REG_VRAMRW", 0x3C0002),
    ("REG_VRAMMOD", 0x3C0004),
    ("REG_LSPCMODE", 0x3C0006),
    ("REG_TIMERHIGH", 0x3C0008),
    ("REG_TIMERLOW", 0x3C000A),
    ("REG_IRQACK", 0x3C000C),
    ("REG_TIMERSTOP", 0x3C000E),
    // Memory (68k ASM defines)
    ("RAMSTART", 0x100000),
    ("PALETTES", 0x400000),
    ("BACKDROP", 0x401FFE),
    ("MEMCARD", 0x800000),
    ("SYSROM", 0xC00000),
    ("BACKUPRAM", 0xD00000),
    // VRAM, in words
    ("SCB1", 0x0000),
    ("FIXMAP", 0x7000),
    ("SCB2", 0x8000),
    ("SCB3", 0x8200),
    ("SCB4", 0x8400),
    // The system ROM's calls (BIOS calls), and the names 68k ASM defines gives them
    ("BIOS_SYSTEM_INT1", 0xC00438),
    ("BIOS_SYSTEM_INT2", 0xC0043E),
    ("BIOS_SYSTEM_RETURN", 0xC00444),
    ("BIOS_SYSTEM_IO", 0xC0044A),
    ("BIOS_CREDIT_CHECK", 0xC00450),
    ("BIOS_CREDIT_DOWN", 0xC00456),
    ("BIOS_READ_CALENDAR", 0xC0045C),
    ("BIOS_SETUP_CALENDAR", 0xC00462),
    ("BIOS_CARD", 0xC00468),
    ("BIOS_CARD_ERROR", 0xC0046E),
    ("BIOS_HOW_TO_PLAY", 0xC00474),
    ("BIOS_FIX_CLEAR", 0xC004C2),
    ("BIOS_LSP_1ST", 0xC004C8),
    ("BIOS_MESS_OUT", 0xC004CE),
    ("BIOS_CONTROLLER_SETUP", 0xC004D4),
    ("SYS_INT1", 0xC00438),
    ("SYS_RETURN", 0xC00444),
    ("SYS_IO", 0xC0044A),
    ("SYS_CREDIT_CHECK", 0xC00450),
    ("SYS_CREDIT_DOWN", 0xC00456),
    ("SYS_READ_CALENDAR", 0xC0045C),
    ("SYS_CARD", 0xC00468),
    ("SYS_CARD_ERROR", 0xC0046E),
    ("SYS_HOWTOPLAY", 0xC00474),
    ("SYS_FIX_CLEAR", 0xC004C2),
    ("SYS_LSP_1ST", 0xC004C8),
    ("SYS_MESS_OUT", 0xC004CE),
    // The system ROM's variables (BIOS RAM locations)
    ("BIOS_SYSTEM_MODE", 0x10FD80),
    ("BIOS_SYSRET_STATUS", 0x10FD81),
    ("BIOS_MVS_FLAG", 0x10FD82),
    ("BIOS_COUNTRY_CODE", 0x10FD83),
    ("BIOS_GAME_DIP", 0x10FD84),
    ("BIOS_P1STATUS", 0x10FD94),
    ("BIOS_P1PREVIOUS", 0x10FD95),
    ("BIOS_P1CURRENT", 0x10FD96),
    ("BIOS_P1CHANGE", 0x10FD97),
    ("BIOS_P1REPEAT", 0x10FD98),
    ("BIOS_P1TIMER", 0x10FD99),
    ("BIOS_P2STATUS", 0x10FD9A),
    ("BIOS_P2PREVIOUS", 0x10FD9B),
    ("BIOS_P2CURRENT", 0x10FD9C),
    ("BIOS_P2CHANGE", 0x10FD9D),
    ("BIOS_P2REPEAT", 0x10FD9E),
    ("BIOS_P2TIMER", 0x10FD9F),
    ("BIOS_STATCURNT", 0x10FDAC),
    ("BIOS_STATCHANGE", 0x10FDAD),
    ("BIOS_USER_REQUEST", 0x10FDAE),
    ("BIOS_USER_MODE", 0x10FDAF),
    ("BIOS_CREDIT_DEC", 0x10FDB0),
    ("BIOS_START_FLAG", 0x10FDB4),
    ("BIOS_MESS_POINT", 0x10FDBE),
    ("BIOS_MESS_BUSY", 0x10FDC2),
    ("BIOS_CARD_COMMAND", 0x10FDC4),
    ("BIOS_CARD_MODE", 0x10FDC5),
    ("BIOS_CARD_ANSWER", 0x10FDC6),
    ("BIOS_CARD_START", 0x10FDC8),
    ("BIOS_CARD_SIZE", 0x10FDCC),
    ("BIOS_CARD_FCB", 0x10FDCE),
    ("BIOS_CARD_SUB", 0x10FDD0),
    ("BIOS_YEAR", 0x10FDD2),
    ("BIOS_MONTH", 0x10FDD3),
    ("BIOS_DAY", 0x10FDD4),
    ("BIOS_WEEKDAY", 0x10FDD5),
    ("BIOS_HOUR", 0x10FDD6),
    ("BIOS_MINUTE", 0x10FDD7),
    ("BIOS_SECOND", 0x10FDD8),
    ("BIOS_COMPULSION_TIMER", 0x10FDDA),
    ("BIOS_DEVMODE", 0x10FE80),
    ("BIOS_FRAME_COUNTER", 0x10FE88),
    ("BIOS_TITLE_MODE", 0x10FEC5),
    ("BIOS_STATCURNT_RAW", 0x10FEDC),
    ("BIOS_STATCHANGE_RAW", 0x10FEDD),
    // The bits of the pads' bytes
    ("CNT_UP", 0),
    ("CNT_DOWN", 1),
    ("CNT_LEFT", 2),
    ("CNT_RIGHT", 3),
    ("CNT_A", 4),
    ("CNT_B", 5),
    ("CNT_C", 6),
    ("CNT_D", 7),
    ("CNT_START1", 0),
    ("CNT_SELECT1", 1),
    ("CNT_START2", 2),
    ("CNT_SELECT2", 3),
];

impl Platform for NeoGeo {
    fn name(&self) -> &'static str {
        "neogeo"
    }

    fn description(&self) -> &'static str {
        "SNK Neo Geo AES / MVS (.neo cartridge: 68000 and Z80 programs, fix and sprite tiles, ADPCM)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &M68k
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        let mut neo = vec![0; NEO_HEADER];
        neo[..4].copy_from_slice(b"NEO\x01");
        ctx.sections = vec![
            Section { name: "prom".into(), kind: "code".into(), ..Default::default() },
            Section { name: "neo".into(), kind: "data".into(), bytes: neo, ..Default::default() },
        ];
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        Some(match name {
            "prom" | "srom" | "mrom" | "vrom" | "crom" => rom(ctx, name, args, span),
            "org" => rom_org(ctx, args, span),
            "tiles" => tiles(ctx, args, span),
            "adpcm_a" => sample(ctx, args, span, true),
            "adpcm_b" => sample(ctx, args, span, false),
            "cartridge" => cartridge(ctx, args, span),
            "cartridge_name" => text(ctx, args, span, name, 0x2C, 33),
            "cartridge_maker" => text(ctx, args, span, name, 0x4D, 17),
            "cartridge_year" => number(ctx, args, span, name).map(|v| neo_field(ctx, 0x1C, v)),
            "cartridge_genre" => number(ctx, args, span, name).map(|v| neo_field(ctx, 0x20, v)),
            "cartridge_screenshot" => number(ctx, args, span, name).map(|v| neo_field(ctx, 0x24, v)),
            "cartridge_ngh" => ngh(ctx, args, span, name),
            "cartridge_eyecatcher" => eyecatcher(ctx, args, span, name),
            "cartridge_backup" => backup(ctx, args, span, name),
            "cartridge_dips_jp" => pointer(ctx, args, span, name, 0x116),
            "cartridge_dips_us" => pointer(ctx, args, span, name, 0x11A),
            "cartridge_dips_eu" => pointer(ctx, args, span, name, 0x11E),
            "cartridge_security" => security(ctx, args, span, name),
            _ => return None,
        })
    }

    fn check_instruction(&self, mnemonic: &str, ctx: &Ctx) -> std::result::Result<(), String> {
        let data = matches!(mnemonic.split('.').next(), Some("DC" | "DS" | "DCB" | "EVEN"));
        let here = &ctx.sections[ctx.section].name;
        if data || ctx.in_z80() || here.starts_with("prom") {
            return Ok(());
        }
        let z80 = if here == "mrom" { "; the Z80's comes from its own file, with .z80 \"file\"" } else { "" };
        Err(format!("an instruction in '.{here}': the 68000's code goes in '.prom'{z80}"))
    }

    fn has_z80(&self) -> bool {
        true
    }

    fn z80_start(&self, address: Option<i64>, ctx: &Ctx) -> std::result::Result<i64, String> {
        if ctx.sections[ctx.section].name != "mrom" {
            return Err("'.z80' goes in '.mrom', the ROM the Z80 runs from".into());
        }
        match address {
            Some(a) => Ok(a),
            None if ctx.cursor() < Z80_RAM => Ok(ctx.cursor()),
            None => Err(format!(
                "the Z80 sees ${:X} of the M ROM only through a bank: give the address it runs at, as in .z80 \"file\", $8000",
                ctx.cursor()
            )),
        }
    }

    fn z80_check(&self, start: i64, len: i64) -> std::result::Result<(), String> {
        let end = start + len;
        if start < Z80_RAM && end > Z80_RAM {
            return Err(format!("the Z80 code ends at ${end:X}, past the ROM the Z80 sees: its RAM is at $F800"));
        }
        if end > 0x1_0000 {
            return Err(format!("the Z80 code ends at ${end:X}, past the Z80's 64 KB"));
        }
        Ok(())
    }

    fn finish(&self, ctx: &mut Ctx) -> Result<()> {
        let sizes: Vec<(String, usize)> = ctx
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.clone(), if i == ctx.section { ctx.bytes.len() } else { s.bytes.len() }))
            .collect();
        for (name, len) in &sizes {
            let (max, more) = match name.as_str() {
                "neo" => continue,
                "srom" => (0x2_0000, String::new()),
                "mrom" => (4 * MB, String::new()),
                "vrom" => (16 * MB, String::new()),
                "crom" => (128 * MB, String::new()),
                _ => {
                    let next = name.strip_prefix("prom").and_then(|n| n.parse().ok()).unwrap_or(0) + 1;
                    (MB, if next <= MAX_BANK { format!(" (go on in '.prom {next}')") } else { String::new() })
                }
            };
            if *len > max {
                let bank = if let Some(n) = name.strip_prefix("prom").filter(|n| !n.is_empty()) {
                    format!("prom {n}")
                } else {
                    name.clone()
                };
                return Err(ctx.error(
                    Span::default(),
                    format!("'.{bank}' is {len} bytes, {} more than it can hold{more}", len - max),
                ));
            }
        }
        if ctx.flags.contains_key("neo_header") {
            let banks = sizes.iter().filter(|s| s.0.starts_with("prom")).count() - 1;
            let size = p_size(sizes[0].1, banks) as u32;
            put(ctx, 0x10A, &size.to_be_bytes());
        }
        Ok(())
    }

    fn package(&self, sections: Vec<Section>) -> std::result::Result<Package, String> {
        let find = |name: &str| sections.iter().position(|s| s.name == name);
        let bytes = |name: &str| find(name).map_or(&[][..], |i| &sections[i].bytes[..]);
        let mut placed = vec![None; sections.len()];
        let mut image = Vec::new();
        let banks: Vec<usize> = (1..).map_while(|n| find(&format!("prom{n}"))).collect();
        for (n, &i) in std::iter::once(&0).chain(&banks).enumerate() {
            image.resize(n * MB, 0);
            placed[i] = Some(image.len());
            image.extend_from_slice(&sections[i].bytes);
        }
        image.resize(p_size(sections[0].bytes.len(), banks.len()), 0);
        let mut areas = [image.len(), 0, 0, 0, 0, 0];
        for (area, name, least) in
            [(1, "srom", 0x2_0000), (2, "mrom", 0x2_0000), (3, "vrom", 0x8_0000), (5, "crom", MB)]
        {
            let data = if name == "srom" && bytes(name).is_empty() { FONT } else { bytes(name) };
            let start = image.len();
            if let Some(i) = find(name) {
                placed[i] = Some(start);
            }
            if !data.is_empty() || name != "vrom" {
                areas[area] = data.len().next_power_of_two().max(least);
            }
            image.extend_from_slice(data);
            image.resize(start + areas[area], 0);
        }
        let mut out = sections[NEO].bytes.clone();
        for (n, size) in areas.iter().enumerate() {
            out[4 + n * 4..8 + n * 4].copy_from_slice(&(*size as u32).to_le_bytes());
        }
        // P's words are byte-swapped, as in ROM dumps; the others are in the program's order
        out.extend(image[..areas[0]].as_chunks().0.iter().flat_map(|[a, b]| [*b, *a]));
        out.extend_from_slice(&image[areas[0]..]);
        Ok(Package { bytes: out, image: Some(image), placed })
    }

    fn splits(&self) -> bool {
        true
    }

    /// `p1.bin` (the first 1 MB), `p2.bin` (the banks), `s1`, `m1`, `v1`, `v2`, `c1` and `c2`; none for an
    /// empty ROM. P's words are swapped, and C1 and C2 have a byte of each pair.
    fn split(&self, neo: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut at = NEO_HEADER;
        let mut area = |n: usize| {
            let o = 4 + n * 4;
            let size = u32::from_le_bytes([neo[o], neo[o + 1], neo[o + 2], neo[o + 3]]) as usize;
            at += size;
            &neo[at - size..at]
        };
        let [p, s, m, v1, v2, c] = std::array::from_fn(&mut area);
        let half = |k: usize| c.iter().skip(k).step_by(2).copied().collect::<Vec<u8>>();
        let (p1, p2) = p.split_at(p.len().min(MB));
        [
            ("p1", p1.to_vec()),
            ("p2", p2.to_vec()),
            ("s1", s.to_vec()),
            ("m1", m.to_vec()),
            ("v1", v1.to_vec()),
            ("v2", v2.to_vec()),
            ("c1", half(0)),
            ("c2", half(1)),
        ]
        .into_iter()
        .filter(|(_, data)| !data.is_empty())
        .map(|(name, data)| (format!("{name}.bin"), data))
        .collect()
    }
}

/// The P ROM's size, for the bytes its first 1 MB holds and its number of banks.
fn p_size(first: usize, banks: usize) -> usize {
    if banks > 0 {
        (1 + banks) * MB
    } else {
        first.next_power_of_two().max(MB / 2)
    }
}

/// `.prom [bank]`, `.srom`, `.mrom`, `.vrom`, `.crom`: goes on in that ROM.
fn rom(ctx: &mut Ctx, name: &str, args: &[Operand], span: Span) -> Result<()> {
    if ctx.in_logical() {
        return Err(ctx.error(span, format!("'.{name}' inside a '.logical' block or a '.z80' file")));
    }
    let bank = match args {
        [] => 0,
        [a] if name == "prom" => {
            let v = ctx.value(a)?;
            if !v.known && ctx.final_pass {
                return Err(ctx.error(a.span, "the bank must be known"));
            }
            if !(0..=MAX_BANK).contains(&v.v) {
                return Err(
                    ctx.error(a.span, format!("there is no bank {}: a P ROM has up to {MAX_BANK}, from 1", v.v))
                );
            }
            v.v
        }
        _ => {
            return Err(ctx.error(
                span,
                if name == "prom" {
                    "'.prom' takes only a bank's number".into()
                } else {
                    format!("'.{name}' takes no arguments")
                },
            ))
        }
    };
    let section = if bank == 0 { name.to_string() } else { format!("prom{bank}") };
    if bank > 1 && !ctx.sections.iter().any(|s| s.name == format!("prom{}", bank - 1)) {
        return Err(ctx.error(span, format!("bank {bank} before bank {}", bank - 1)));
    }
    ctx.finish_region(span)?;
    let new = !ctx.sections.iter().any(|s| s.name == section);
    ctx.enter_section(&section, if name == "prom" { "code" } else { "data" }, 0, ("code", 0), 0);
    if new && bank > 0 {
        ctx.set_org(BANKS, None, span)?;
    }
    Ok(())
}

/// The name of the ROM being written, for data that only goes in one.
fn only_in(ctx: &Ctx, span: Span, rom: &str, what: &str) -> Result<()> {
    if ctx.sections[ctx.section].name == rom && !ctx.in_logical() {
        return Ok(());
    }
    Err(ctx.error(span, format!("{what} go in '.{rom}'")))
}

/// Goes to the next multiple of `n`, with the labels just before.
fn align(ctx: &mut Ctx, n: i64) {
    let at = (ctx.cursor() + n - 1) / n * n;
    ctx.start_at(at);
}

fn file_arg(ctx: &mut Ctx, args: &[Operand], span: Span, what: &str) -> Result<(String, Vec<u8>)> {
    let [a] = args else { return Err(ctx.error(span, format!("expected one {what} file name"))) };
    let path = string_arg(ctx, a)?;
    let data = ctx.read_file(&path, a.span)?;
    Ok((path, data))
}

fn tiles(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    let fix = match ctx.sections[ctx.section].name.as_str() {
        "srom" => true,
        "crom" => false,
        _ => {
            return Err(ctx.error(
                span,
                "'.tiles' goes in '.srom' for the fix layer's 8x8 tiles, in '.crom' for the sprites' 16x16 ones",
            ))
        }
    };
    let (path, data) = file_arg(ctx, args, span, "image")?;
    let convert = if fix { fix_tiles } else { sprite_tiles };
    let bytes = load(&data).and_then(|i| convert(&i)).map_err(|e| ctx.error(args[0].span, format!("{path}: {e}")))?;
    align(ctx, if fix { 32 } else { 128 });
    ctx.emit(&bytes);
    Ok(())
}

/// `.adpcm_a "file.wav"` and `.adpcm_b "file.wav"`.
fn sample(ctx: &mut Ctx, args: &[Operand], span: Span, a: bool) -> Result<()> {
    only_in(ctx, span, "vrom", "samples")?;
    let (path, data) = file_arg(ctx, args, span, "WAV")?;
    let at = args[0].span;
    let wav = adpcm::read_wav(&data).map_err(|e| ctx.error(at, format!("{path}: {e}")))?;
    if a && (wav.rate as f64 / RATE_A - 1.0).abs() > 0.01 {
        ctx.warn(
            at,
            format!("{path} is at {} Hz: ADPCM-A always plays at {RATE_A:.0} Hz, so its pitch will change", wav.rate),
        );
    }
    if !a && wav.rate as f64 > RATE_B {
        return Err(ctx.error(at, format!("{path} is at {} Hz: ADPCM-B plays at up to {RATE_B:.0} Hz", wav.rate)));
    }
    let bytes = if a { adpcm::encode_a(&wav.samples) } else { adpcm::encode_b(&wav.samples) };
    align(ctx, 256);
    if a {
        if bytes.len() > MB {
            return Err(ctx.error(at, format!("{path} is {} bytes of ADPCM-A: a sample is at most 1 MB", bytes.len())));
        }
        // the chip counts an ADPCM-A sample's address within its 1 MB
        if ctx.cursor() as usize % MB + bytes.len() > MB {
            align(ctx, MB as i64);
        }
    }
    ctx.emit(&bytes);
    Ok(())
}

/// The YM2610's sample rates: its 8 MHz / 432, and ADPCM-B's highest, 8 MHz / 144.
const RATE_A: f64 = 8_000_000.0 / 432.0;
const RATE_B: f64 = 8_000_000.0 / 144.0;

/// Writes into P's first bank, wherever the source is now.
fn put(ctx: &mut Ctx, offset: usize, data: &[u8]) {
    let p = if ctx.section == 0 { &mut ctx.bytes } else { &mut ctx.sections[0].bytes };
    p[offset..offset + data.len()].copy_from_slice(data);
}

fn neo_field(ctx: &mut Ctx, offset: usize, v: u32) {
    ctx.sections[NEO].bytes[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
}

fn cartridge(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    if ctx.section != 0 || ctx.bytes.len() != HEADER {
        let at = if ctx.section == 0 {
            format!("${:X}", ctx.bytes.len())
        } else {
            format!("in '.{}'", ctx.sections[ctx.section].name)
        };
        return Err(
            ctx.error(span, format!("'.cartridge' must be at $100 of '.prom', after the vector table (it is at {at})"))
        );
    }
    if args.is_empty() || args.len() > 4 {
        return Err(ctx.error(
            span,
            "expected .cartridge user[, player_start[, demo_end[, coin_sound]]]: the routines the system ROM calls",
        ));
    }
    let mut h = vec![0; HEADER_END - HEADER];
    let mut set = |offset: usize, data: &[u8]| h[offset - HEADER..offset - HEADER + data.len()].copy_from_slice(data);
    set(0x100, b"NEO-GEO\0");
    set(0x108, &0x9999u16.to_be_bytes());
    set(0x114, &[2, 0]); // no eyecatcher
    for o in [0x116, 0x11A, 0x11E] {
        set(o, &(HEADER_DIPS as u32).to_be_bytes());
    }
    for entry in 0..4 {
        let to = match args.get(entry) {
            Some(a) => {
                let v = ctx.value(a)?;
                ctx.check_range(v, 0, 0xFF_FFFF, a.span)? as u32
            }
            None => HEADER_RTS as u32,
        };
        set(0x122 + entry * 6, &0x4EF9u16.to_be_bytes()); // jmp
        set(0x124 + entry * 6, &to.to_be_bytes());
    }
    set(HEADER_RTS, &0x4E75u16.to_be_bytes());
    set(HEADER_DIPS, &[b' '; 16]);
    set(HEADER_DIPS + 16, &[0xFF; 6]);
    ctx.emit(&h);
    ctx.flags.insert("neo_header", 1);
    neo_field(ctx, 0x28, 0x9999);
    Ok(())
}

fn needs_header(ctx: &Ctx, span: Span, name: &str) -> Result<()> {
    if ctx.flags.contains_key("neo_header") {
        return Ok(());
    }
    Err(ctx.error(span, format!("'.{name}' must come after '.cartridge'")))
}

fn number(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str) -> Result<u32> {
    let [a] = args else { return Err(ctx.error(span, format!("'.{name}' takes one number"))) };
    let v = ctx.value(a)?;
    Ok(ctx.check_range(v, 0, u32::MAX as i64, a.span)? as u32)
}

/// A text field of the `.neo` file, which ends with a zero.
fn text(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str, offset: usize, len: usize) -> Result<()> {
    let data = bytes_args(ctx, args)?;
    if args.is_empty() || data.len() >= len {
        return Err(ctx.error(span, format!("'.{name}' takes a text of up to {} bytes", len - 1)));
    }
    let field = &mut ctx.sections[NEO].bytes[offset..offset + len];
    field.fill(0);
    field[..data.len()].copy_from_slice(&data);
    Ok(())
}

fn ngh(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str) -> Result<()> {
    needs_header(ctx, span, name)?;
    let v = number(ctx, args, span, name)?;
    let decimal = v <= 0xFFFF && (0..4).all(|n| v >> (n * 4) & 15 <= 9);
    if ctx.final_pass && (v == 0 || !decimal) {
        return Err(ctx.error(
            args[0].span,
            "a cartridge's number is four decimal digits written as hexadecimal, $0001 to $9999",
        ));
    }
    put(ctx, 0x108, &(v as u16).to_be_bytes());
    neo_field(ctx, 0x28, v);
    Ok(())
}

/// `.cartridge_eyecatcher who[, bank]`: 0 the system ROM shows the logo, its tiles from `bank` * 256 on;
/// 1 the program does; 2 nobody.
fn eyecatcher(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str) -> Result<()> {
    needs_header(ctx, span, name)?;
    if args.is_empty() || args.len() > 2 {
        return Err(ctx.error(span, format!("expected .{name} who[, bank]: 0 the system ROM, 1 the program, 2 nobody")));
    }
    let who = ctx.value(&args[0])?;
    let who = ctx.check_range(who, 0, 2, args[0].span)? as u8;
    let bank = match args.get(1) {
        Some(a) => {
            let v = ctx.value(a)?;
            ctx.check_range(v, 0, 255, a.span)? as u8
        }
        None => 0,
    };
    put(ctx, 0x114, &[who, bank]);
    Ok(())
}

/// `.cartridge_backup label, size`: the part of work RAM an MVS keeps in backup RAM.
fn backup(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str) -> Result<()> {
    needs_header(ctx, span, name)?;
    let [at, size] = args else { return Err(ctx.error(span, format!("expected .{name} address, size"))) };
    let (a, s) = (ctx.value(at)?, ctx.value(size)?);
    let a = ctx.check_range(a, 0x10_0000, 0x10_F2FF, at.span)? as u32;
    let s = ctx.check_range(s, 0, 4096, size.span)? as u16;
    put(ctx, 0x10E, &a.to_be_bytes());
    put(ctx, 0x112, &s.to_be_bytes());
    Ok(())
}

fn pointer(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str, offset: usize) -> Result<()> {
    needs_header(ctx, span, name)?;
    let v = number(ctx, args, span, name)?;
    put(ctx, offset, &v.to_be_bytes());
    Ok(())
}

/// `.cartridge_security "file"`: the code SNK's own system ROM looks for, from the user's own copy.
fn security(ctx: &mut Ctx, args: &[Operand], span: Span, name: &str) -> Result<()> {
    needs_header(ctx, span, name)?;
    only_in(ctx, span, "prom", "the security code's bytes")?;
    let (path, data) = file_arg(ctx, args, span, "security code")?;
    if data.len() != SECURITY_LEN {
        return Err(
            ctx.error(args[0].span, format!("{path} is {} bytes: the security code is {SECURITY_LEN}", data.len()))
        );
    }
    align(ctx, 2);
    let at = ctx.cursor() as u32;
    ctx.emit(&data);
    put(ctx, 0x182, &at.to_be_bytes());
    Ok(())
}

/// Its length in bytes, as the wiki lists it.
const SECURITY_LEN: usize = 122;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemoryFs;
    use crate::{assemble_str, Failure, Output};

    fn build(src: &str, files: &[(&str, Vec<u8>)]) -> std::result::Result<Output, Failure> {
        let fs = MemoryFs { files: files.iter().map(|(n, d)| (n.to_string(), d.clone())).collect() };
        assemble_str(src, "neogeo", &fs)
    }

    fn error(src: &str, files: &[(&str, Vec<u8>)]) -> String {
        build(src, files).unwrap_err().render()
    }

    fn sym(o: &Output, name: &str) -> i64 {
        o.symbols.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("no {name}")).1
    }

    /// The `.neo` file's areas: P, S, M, V1, V2, C.
    fn areas(neo: &[u8]) -> Vec<Vec<u8>> {
        assert_eq!(&neo[..4], b"NEO\x01");
        let mut at = 0x1000;
        let areas = (0..6)
            .map(|n| {
                let size = u32::from_le_bytes(neo[4 + n * 4..8 + n * 4].try_into().unwrap()) as usize;
                at += size;
                neo[at - size..at].to_vec()
            })
            .collect();
        assert_eq!(at, neo.len());
        areas
    }

    const START: &str = " dc.l $10F300,$C00402\n .org $100\n";

    #[test]
    fn a_section_for_each_rom() {
        let src = "a: dc.w $1234\n .crom\nc: .db 1,2\n .mrom\nm: .db 3\n .prom\nb: move.l #c2,d0\n dc.w s,m2,v\n\
                   .srom\ns: .db 4\n .vrom\nv: .db 5\n .crom\nc2: .db 6\n .mrom\nm2: dc.b 7\n .prom\n rts";
        let o = build(src, &[]).unwrap();
        assert_eq!((sym(&o, "a"), sym(&o, "b"), sym(&o, "c2"), sym(&o, "m2"), sym(&o, "v")), (0, 2, 2, 1, 0));
        let a = areas(&o.bytes);
        assert_eq!(a.iter().map(Vec::len).collect::<Vec<_>>(), [MB / 2, 0x2_0000, 0x2_0000, 0x8_0000, 0, MB]);
        assert_eq!(&a[0][..12], &[0x34, 0x12, 2, 0x70, 0, 0, 1, 0, 0, 0, 0x75, 0x4E], "words swapped");
        assert_eq!(
            (&a[1][..2], &a[2][..3], &a[3][..2], &a[5][..4]),
            (&[4, 0][..], &[3, 7, 0][..], &[5, 0][..], &[1, 2, 6, 0][..])
        );
        // the listing reads the bytes as the program wrote them
        for (line, bytes) in [(1, &[0x12, 0x34][..]), (7, &[0x70, 2]), (3, &[1, 2]), (16, &[7]), (18, &[0x4E, 0x75])] {
            let l = o.listing.iter().find(|l| l.span.line == line && l.len > 0).unwrap();
            assert_eq!(&o.listed()[l.offset..l.offset + l.len], bytes, "line {line}");
        }
        assert_eq!(o.listing.iter().find(|l| l.span.line == 7).unwrap().offset, 2, "P's offsets are its ROM's");
    }

    #[test]
    fn banks_and_code_for_ram() {
        let src = "jmp far\n .prom 1\nfar: nop\n .org $200010\nx: nop\n .prom 2\nthere: nop\n .prom 1\nback: jmp far\n\
                   .prom\n .logical $100000\nram: jmp ram\n .endlogical\nend: nop";
        let o = build(src, &[]).unwrap();
        let got = ["far", "x", "there", "back", "ram", "end"].map(|n| sym(&o, n));
        assert_eq!(got, [0x20_0000, 0x20_0010, 0x20_0000, 0x20_0012, 0x10_0000, 12]);
        let image = o.image.as_ref().unwrap();
        assert_eq!(areas(&o.bytes)[0].len(), 3 * MB);
        assert_eq!(
            (&image[..6], &image[MB..MB + 2], &image[2 * MB..2 * MB + 2]),
            (&[0x4E, 0xF9, 0, 0x20, 0, 0][..], &[0x4E, 0x71][..], &[0x4E, 0x71][..])
        );
        assert_eq!(&image[MB + 0x12..MB + 0x18], &[0x4E, 0xF9, 0, 0x20, 0, 0]);
        let there = o.listing.iter().find(|l| l.span.line == 7).unwrap();
        assert_eq!((there.address, there.offset), (0x20_0000, 2 * MB));
        let files = NeoGeo.split(&o.bytes);
        assert_eq!(
            files.iter().map(|f| (f.0.as_str(), f.1.len())).collect::<Vec<_>>()[..2],
            [("p1.bin", MB), ("p2.bin", 2 * MB)]
        );
    }

    #[test]
    fn section_errors() {
        for (src, want) in [
            (" .crom\n nop", "an instruction in '.crom'"),
            (" .mrom\n nop", ".z80 \"file\""),
            (" .prom 2\n nop", "bank 2 before bank 1"),
            (" .prom 9", "there is no bank 9"),
            (" .srom 1", "'.srom' takes no arguments"),
            (" .fill $100001", "1 more than it can hold (go on in '.prom 1')"),
            (" .prom 1\n .fill $100001", "'.prom 1' is 1048577 bytes"),
            (" .srom\n .fill $20001", "'.srom' is 131073 bytes"),
            (" .org $100\n .org $80", "'.org' cannot go back to $80: the ROM is at $100"),
            (" .prom 1\n .org $100", "cannot go back"),
            (" .logical $100000\n .crom\n .endlogical", "inside a '.logical' block"),
        ] {
            let e = error(src, &[]);
            assert!(e.contains(want), "{src:?}: {e}");
        }
    }

    #[test]
    fn the_header() {
        let src = format!(
            "{START} .cartridge user,start\n .cartridge_name \"TEST\"\n .cartridge_maker \"ME\"\n .cartridge_year 2026\n\
             .cartridge_genre 3\n .cartridge_screenshot 4\n .cartridge_ngh $1234\n .cartridge_eyecatcher 0,$1B\n\
             .cartridge_backup $100010,64\n .cartridge_dips_us dips\nuser: nop\nstart: nop\ndips: dc.b 1\n .cartridge_security \"s\"\n .crom\n .db 1"
        );
        let code: Vec<u8> = (0..122).collect();
        let o = build(&src, &[("s", code.clone())]).unwrap();
        let p = o.image.as_ref().unwrap();
        let mut want = b"NEO-GEO\0\x12\x34".to_vec();
        want.extend([0, 8, 0, 0, 0, 0x10, 0, 0x10, 0, 64, 0, 0x1B]);
        want.extend([0, 0, 1, 0x50, 0, 0, 1, 0x96, 0, 0, 1, 0x50]); // the Japanese, US and European settings
        for to in [0x192u16, 0x194, 0x140, 0x140] {
            want.extend([0x4E, 0xF9, 0, 0, (to >> 8) as u8, to as u8]);
        }
        assert_eq!(&p[0x100..0x13A], &want[..]);
        assert_eq!((&p[0x140..0x142], &p[0x182..0x186]), (&[0x4E, 0x75][..], &[0, 0, 1, 0x98][..]));
        assert_eq!(
            (&p[0x150..0x168], &p[0x198..0x198 + 122]),
            (&b"                \xFF\xFF\xFF\xFF\xFF\xFF\0\0"[..], &code[..])
        );
        let h = &o.bytes[..0x1000];
        assert_eq!(&h[0x1C..0x2C], &[0xEA, 7, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0x34, 0x12, 0, 0]);
        assert_eq!((&h[0x2C..0x31], &h[0x4D..0x50]), (&b"TEST\0"[..], &b"ME\0"[..]));
        assert!(h[0x5E..].iter().all(|b| *b == 0));
    }

    #[test]
    fn header_errors() {
        let header = |more: &str| format!("{START} .cartridge $192\n{more}");
        for (src, want) in [
            (" .cartridge 0".to_string(), "must be at $100 of '.prom'"),
            (" .crom\n .cartridge 0".into(), "(it is at in '.crom')"),
            (format!("{START} .cartridge"), "expected .cartridge user"),
            (" .cartridge_ngh $1234".into(), "must come after '.cartridge'"),
            (header(" .cartridge_ngh $12A4"), "four decimal digits"),
            (header(" .cartridge_ngh 0"), "four decimal digits"),
            (header(" .cartridge_eyecatcher 3"), "out of range (0..2)"),
            (header(" .cartridge_backup $100000,5000"), "out of range (0..4096)"),
            (header(" .cartridge_backup $200000,2"), "out of range"),
            (header(" .cartridge_security \"s\""), "s is 3 bytes: the security code is 122"),
            (header(" .cartridge_name \"a name of more than thirty-two characters\""), "up to 32 bytes"),
        ] {
            let e = error(&src, &[("s", vec![1, 2, 3])]);
            assert!(e.contains(want), "{src:?}: {e}");
        }
    }

    #[test]
    fn split_files_make_the_areas_again() {
        let src = " dc.w $1122\n .crom\n .db 1,2,3,4\n .vrom\n .db 9";
        let o = build(src, &[]).unwrap();
        let files: std::collections::HashMap<_, _> = NeoGeo.split(&o.bytes).into_iter().collect();
        let a = areas(&o.bytes);
        assert_eq!(
            (&files["p1.bin"], &files["s1.bin"], &files["m1.bin"], &files["v1.bin"]),
            (&a[0], &a[1], &a[2], &a[3])
        );
        assert_eq!((&files["c1.bin"][..2], &files["c2.bin"][..2]), (&[1, 3][..], &[2, 4][..]));
        let c: Vec<u8> = files["c1.bin"].iter().zip(&files["c2.bin"]).flat_map(|(a, b)| [*a, *b]).collect();
        assert_eq!(c, a[5]);
        assert_eq!(files.len(), 6, "no p2, no v2");
        assert_eq!(&files["p1.bin"][..2], &[0x22, 0x11]);
    }

    #[test]
    fn text_works_with_no_tiles() {
        let a = areas(&build(" nop", &[]).unwrap().bytes);
        assert_eq!(&a[1][..FONT.len()], FONT);
        // font8x8's 'A' has its top row at 0C (bits 2 and 3 from the left)
        assert_eq!([0, 8, 16, 24].map(|c| a[1]['A' as usize * 32 + c]), [0, 0, 0, 0x11]);
        assert!(a[1][0x20 * 32..0x21 * 32].iter().all(|b| *b == 0));
    }

    #[test]
    fn z80_code_in_m() {
        let z = b" JP go\n .org $66\ngo: RETN".to_vec();
        let o = build(
            " .mrom\n .z80 \"z.s\"\n .goto $10000\nbank: .z80 \"b.s\",$8000\n .prom\n dc.w go,far,bank>>14",
            &[("z.s", z.clone()), ("b.s", b"far: NOP\n JP far".to_vec())],
        )
        .unwrap();
        let a = areas(&o.bytes);
        assert_eq!(
            (&a[2][..3], &a[2][0x66..0x68], &a[2][0x10000..0x10004]),
            (&[0xC3, 0x66, 0][..], &[0xED, 0x45][..], &[0, 0xC3, 0, 0x80][..])
        );
        assert_eq!(&o.image.unwrap()[..6], &[0, 0x66, 0x80, 0, 0, 4]);
        for (src, want) in [
            (" .z80 \"z.s\"", "'.z80' goes in '.mrom'"),
            (" .mrom\n .fill $F800\n .z80 \"z.s\"", "give the address it runs at"),
            (" .mrom\n .fill $F790\n .z80 \"b.s\"", "past the ROM the Z80 sees"),
            (" .mrom\n .z80 \"c.s\"", "inside a '.logical' block or a '.z80' file"),
        ] {
            let e = error(src, &[("z.s", z.clone()), ("b.s", b" .fill $80".to_vec()), ("c.s", b" .crom".to_vec())]);
            assert!(e.contains(want), "{src:?}: {e}");
        }
    }

    /// An 8-bit BMP.
    fn bmp(w: usize, h: usize, pixel: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut d = vec![0; 1078];
        d[..2].copy_from_slice(b"BM");
        for (at, v) in [(10, 1078), (14, 40), (18, w), (22, h), (28, 8)] {
            d[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        }
        for y in (0..h).rev() {
            d.extend((0..w).map(|x| pixel(x, y)));
        }
        d
    }

    #[test]
    fn tiles_of_each_kind() {
        let o = build(
            " .srom\n .db 1\nfix: .tiles \"f\"\n .crom\n .db 1\nspr: .tiles \"s\"\nnext: .prom\n dc.w fix,spr,next",
            &[("f", bmp(8, 8, |x, y| ((x + y * 3) % 16) as u8)), ("s", bmp(16, 16, |x, y| ((x + y * 5) % 16) as u8))],
        )
        .unwrap();
        assert_eq!((sym(&o, "fix"), sym(&o, "spr"), sym(&o, "next")), (32, 128, 256), "the labels go with the tiles");
        let a = areas(&o.bytes);
        // the first row is 0-7 and the second 3-10: columns 4-5, 6-7, 0-1, 2-3, the left pixel low
        let f = &a[1][32..64];
        assert_eq!([f[0], f[8], f[16], f[24]], [0x54, 0x76, 0x10, 0x32]);
        assert_eq!([f[1], f[9], f[17], f[25]], [0x87, 0xA9, 0x43, 0x65]);
        // the first row is 0-15: the top right block's is 8-15 and the top left's 0-7, bit 0 leftmost, so
        // planes 0, 2, 1, 3 are AA F0 CC and FF or 00
        let s = &a[5][128..256];
        assert_eq!((&s[..4], &s[64..68]), (&[0xAA, 0xF0, 0xCC, 0xFF][..], &[0xAA, 0xF0, 0xCC, 0][..]));
        // row 8 starts at 40 % 16 = 8: 8-15 on the left (the last block), 0-7 on the right (the second)
        assert_eq!((&s[32..36], &s[96..100]), (&[0xAA, 0xF0, 0xCC, 0][..], &[0xAA, 0xF0, 0xCC, 0xFF][..]));
        for (src, image, want) in [
            (" .tiles \"f\"", bmp(8, 8, |_, _| 0), "goes in '.srom'"),
            (" .crom\n .tiles \"f\"", bmp(8, 8, |_, _| 0), "multiple of 16 (got 8x8)"),
            (" .srom\n .tiles \"f\"", bmp(8, 4, |_, _| 0), "multiple of 8 (got 8x4)"),
            (" .srom\n .tiles \"f\"", bmp(8, 8, |_, _| 16), "palette index 16"),
        ] {
            let e = error(src, &[("f", image)]);
            assert!(e.contains(want), "{src:?}: {e}");
        }
    }

    #[test]
    fn samples() {
        let wav = |rate, n| crate::adpcm::tests::wav(1, 1, 16, rate, &vec![1000; n]);
        let src = " .vrom\none: .adpcm_a \"a\"\ntwo: .adpcm_b \"b\"\n .org $FFF00\nthree: .adpcm_a \"a\"\nend: .prom\n dc.w one>>8,two>>8,three>>8,end>>8";
        let o = build(src, &[("a", wav(18500, 600)), ("b", wav(22050, 10))]).unwrap();
        // the last would cross 1 MB, so it starts there, and its label with it
        assert_eq!(["one", "two", "three", "end"].map(|n| sym(&o, n)), [0, 512, 0x10_0000, 0x10_0200]);
        assert!(o.warnings.is_empty());
        let v = &areas(&o.bytes)[3];
        // 1000 is 63 in 12 bits: 30, then 7 x 37 / 8 = 32
        assert_eq!((v.len(), v[0], v[512] >> 4, v[0x10_0000]), (2 * MB, 0x73, 7, 0x73));
        let o = build(" .vrom\n .adpcm_a \"a\"", &[("a", wav(22050, 1))]).unwrap();
        assert!(o.warnings[0].message.contains("22050 Hz: ADPCM-A always plays at 18519 Hz"), "{:?}", o.warnings);
        for (src, want) in [
            (" .adpcm_a \"a\"", "samples go in '.vrom'"),
            (" .vrom\n .adpcm_b \"a\"", "ADPCM-B plays at up to 55556 Hz"),
            (" .vrom\n .adpcm_a \"none\"", "none"),
            (" .vrom\n .adpcm_a \"x\"", "x: not a WAV file"),
        ] {
            let e = error(src, &[("a", wav(60000, 1)), ("x", vec![0; 20])]);
            assert!(e.contains(want), "{src:?}: {e}");
        }
    }
}
