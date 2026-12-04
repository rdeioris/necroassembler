//! Commodore Amiga executables (AmigaOS hunk format).
//!
//! Without `section`, the program is one code hunk, loaded into chip RAM so that copper lists,
//! bitplanes and samples can live next to the code. `section name,code|data|bss[,chip|fast]`
//! (or the `code_c`/`data_f`/`bss_c` shorthands) starts or resumes a separate hunk; such hunks
//! go to any memory unless chip or fast is given. AmigaOS loads it at an unknown address: absolute
//! addresses of labels are always assembled as 32-bit values and listed in a RELOC32 block,
//! and `.org` cannot be used. Custom chip registers are predefined as offsets from `CUSTOM`
//! (`lea CUSTOM,a6` / `move.w #$7FFF,INTENA(a6)`), as in `hardware/custom.i`.

use crate::asm::{Ctx, Section, SECTION_STRIDE};
use crate::cpu::{m68k::M68k, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Amiga;

const HUNK_HEADER: u32 = 0x3F3;
const HUNK_CODE: u32 = 0x3E9;
const HUNK_DATA: u32 = 0x3EA;
const HUNK_BSS: u32 = 0x3EB;
const HUNK_RELOC32: u32 = 0x3EC;
const HUNK_END: u32 = 0x3F2;
const MEMF_CHIP: u32 = 1 << 30;
const MEMF_FAST: u32 = 1 << 31;

const SYMBOLS: &[(&str, i64)] = &[
    ("EXECBASE", 4),
    ("CUSTOM", 0xDFF000),
    ("CIAA", 0xBFE001),
    ("CIAB", 0xBFD000),
    ("CIAAPRA", 0xBFE001),
    ("CIABPRA", 0xBFD000),
    // custom chip register offsets
    ("BLTDDAT", 0x000),
    ("DMACONR", 0x002),
    ("VPOSR", 0x004),
    ("VHPOSR", 0x006),
    ("JOY0DAT", 0x00A),
    ("JOY1DAT", 0x00C),
    ("POTGOR", 0x016),
    ("INTENAR", 0x01C),
    ("INTREQR", 0x01E),
    ("BLTCON0", 0x040),
    ("BLTCON1", 0x042),
    ("BLTAFWM", 0x044),
    ("BLTALWM", 0x046),
    ("BLTCPTH", 0x048),
    ("BLTBPTH", 0x04C),
    ("BLTAPTH", 0x050),
    ("BLTDPTH", 0x054),
    ("BLTSIZE", 0x058),
    ("BLTCMOD", 0x060),
    ("BLTBMOD", 0x062),
    ("BLTAMOD", 0x064),
    ("BLTDMOD", 0x066),
    ("COP1LC", 0x080),
    ("COP2LC", 0x084),
    ("COPJMP1", 0x088),
    ("COPJMP2", 0x08A),
    ("DIWSTRT", 0x08E),
    ("DIWSTOP", 0x090),
    ("DDFSTRT", 0x092),
    ("DDFSTOP", 0x094),
    ("DMACON", 0x096),
    ("INTENA", 0x09A),
    ("INTREQ", 0x09C),
    ("ADKCON", 0x09E),
    ("AUD0LC", 0x0A0),
    ("AUD0LEN", 0x0A4),
    ("AUD0PER", 0x0A6),
    ("AUD0VOL", 0x0A8),
    ("BPL1PTH", 0x0E0),
    ("BPL2PTH", 0x0E4),
    ("BPL3PTH", 0x0E8),
    ("BPL4PTH", 0x0EC),
    ("BPL5PTH", 0x0F0),
    ("BPL6PTH", 0x0F4),
    ("BPLCON0", 0x100),
    ("BPLCON1", 0x102),
    ("BPLCON2", 0x104),
    ("BPL1MOD", 0x108),
    ("BPL2MOD", 0x10A),
    ("SPR0PTH", 0x120),
    ("COLOR00", 0x180),
    ("COLOR01", 0x182),
    ("COLOR02", 0x184),
    ("COLOR03", 0x186),
    // exec.library vector offsets
    ("_LVODisable", -120),
    ("_LVOEnable", -126),
    ("_LVOForbid", -132),
    ("_LVOPermit", -138),
    ("_LVOAllocMem", -198),
    ("_LVOFreeMem", -210),
    ("_LVOFindTask", -294),
    ("_LVOWait", -318),
    ("_LVOOldOpenLibrary", -408),
    ("_LVOCloseLibrary", -414),
    ("_LVOOpenLibrary", -552),
];

impl Platform for Amiga {
    fn name(&self) -> &'static str {
        "amiga"
    }

    fn description(&self) -> &'static str {
        "Commodore Amiga (AmigaOS executable with relocations, custom chip symbols)"
    }

    fn cpu(&self) -> &'static dyn Cpu {
        &M68k
    }

    fn symbols(&self) -> &'static [(&'static str, i64)] {
        SYMBOLS
    }

    fn begin(&self, ctx: &mut Ctx) {
        ctx.flags.insert("m68k_abs_long", 1);
    }

    fn directive(&self, name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        match name {
            "org" => Some(Err(ctx.error(span, "an Amiga executable is loaded at an address chosen by AmigaOS: .org cannot be used"))),
            "section" => Some(section(args, span, ctx)),
            _ => None,
        }
    }

    fn relocatable(&self) -> bool {
        true
    }

    fn package(&self, sections: Vec<Section>) -> std::result::Result<Vec<u8>, String> {
        // an empty implicit section before the first `section` directive is dropped
        let skip = usize::from(sections.len() > 1 && sections[0].name.is_empty() && sections[0].bytes.is_empty());
        if skip == 1 && sections.iter().any(|s| s.relocs.iter().any(|&(_, t)| t == 0)) {
            return Err("an address points before the first section".into());
        }
        let hunks = &sections[skip..];
        let size = |s: &Section| s.bytes.len().div_ceil(4) as u32;
        let mut out = Vec::new();
        let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_be_bytes());
        for v in [HUNK_HEADER, 0, hunks.len() as u32, 0, hunks.len() as u32 - 1] {
            put(&mut out, v);
        }
        for h in hunks {
            // the implicit section (all the code when there is no `section`) goes to chip RAM
            put(&mut out, size(h) | if h.name.is_empty() { MEMF_CHIP } else { h.mem });
        }
        for h in hunks {
            let longs = size(h);
            match h.kind.as_str() {
                "bss" => {
                    if h.bytes.iter().any(|&b| b != 0) || !h.relocs.is_empty() {
                        return Err(format!("section '{}' is bss, so it can only reserve space (ds), not hold data", h.name));
                    }
                    put(&mut out, HUNK_BSS);
                    put(&mut out, longs);
                }
                kind => {
                    put(&mut out, if kind == "data" { HUNK_DATA } else { HUNK_CODE });
                    put(&mut out, longs);
                    out.extend_from_slice(&h.bytes);
                    out.resize(out.len() + longs as usize * 4 - h.bytes.len(), 0);
                }
            }
            if !h.relocs.is_empty() {
                put(&mut out, HUNK_RELOC32);
                for target in skip..sections.len() {
                    let offsets: Vec<u32> = h.relocs.iter().filter(|r| r.1 == target).map(|r| r.0).collect();
                    if !offsets.is_empty() {
                        put(&mut out, offsets.len() as u32);
                        put(&mut out, (target - skip) as u32);
                        for o in offsets {
                            put(&mut out, o);
                        }
                    }
                }
                put(&mut out, 0);
            }
            put(&mut out, HUNK_END);
        }
        Ok(out)
    }
}

/// `section name,type[,memory]`: switches to another hunk.
fn section(args: &[crate::parse::Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    use crate::lexer::Tok;
    let word = |op: &crate::parse::Operand| -> Option<String> {
        if let Some(s) = op.string() {
            return Some(String::from_utf8_lossy(s).into_owned());
        }
        match op.tokens.as_slice() {
            [t] => match &t.tok {
                Tok::Ident(s) => Some(s.clone()),
                _ => None,
            },
            _ => None,
        }
    };
    if args.len() < 2 || args.len() > 3 {
        return Err(ctx.error(span, "expected section name,code|data|bss[,chip|fast]"));
    }
    let name = word(&args[0]).ok_or_else(|| ctx.error(args[0].span, "expected a section name"))?;
    let ty = word(&args[1]).ok_or_else(|| ctx.error(args[1].span, "expected code, data or bss"))?.to_ascii_lowercase();
    let (kind, suffix) = match ty.split_once('_') {
        Some((k, m)) => (k.to_string(), Some(m.to_string())),
        None => (ty.clone(), None),
    };
    if !matches!(kind.as_str(), "code" | "text" | "data" | "bss") {
        return Err(ctx.error(args[1].span, "expected code, data or bss"));
    }
    let kind = if kind == "text" { "code".to_string() } else { kind };
    let memory = match (suffix, args.get(2)) {
        (Some(_), Some(a)) => return Err(ctx.error(a.span, "the memory type is already given by the suffix")),
        (Some(m), None) => Some((m, args[1].span)),
        (None, Some(a)) => Some((word(a).unwrap_or_default().to_ascii_lowercase(), a.span)),
        (None, None) => None,
    };
    let mem = match memory {
        None => 0,
        Some((m, s)) => match m.as_str() {
            "c" | "chip" => MEMF_CHIP,
            "f" | "fast" => MEMF_FAST,
            "p" | "public" | "any" => 0,
            _ => return Err(ctx.error(s, "expected chip, fast or public memory")),
        },
    };
    if let Some(s) = ctx.sections.iter().find(|s| s.name == name) {
        if s.kind != kind || s.mem != mem {
            return Err(ctx.error(span, format!("section '{}' was started with a different type", name)));
        }
    }
    ctx.enter_section(&name, &kind, mem, ("code", MEMF_CHIP), SECTION_STRIDE);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{assemble_str, source::NoFs};

    fn longs(b: &[u8]) -> Vec<u32> {
        b.chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect()
    }

    #[test]
    fn hunk_with_relocations() {
        let src = "start: lea data,a0\nmove.l #data,d0\njmp start\nmove.w #$7FFF,INTENA(a6)\ndata: dc.l start, 4, data-start";
        let out = assemble_str(src, "amiga", &NoFs).unwrap().bytes;
        let l = longs(&out);
        // lea data.l,a0 (6) / move.l #data,d0 (6) / jmp start.l (6) / move.w #,d16(a6) (6) = 24, data at 24
        assert_eq!(&l[..8], &[0x3F3, 0, 1, 0, 0, 9 | 1 << 30, 0x3E9, 9]);
        let code = &out[32..32 + 36];
        assert_eq!(&code[..6], &[0x41, 0xF9, 0, 0, 0, 24]);
        assert_eq!(&code[24..36], &[0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 24]);
        assert_eq!(&l[17..], &[0x3EC, 4, 0, 2, 8, 14, 24, 0, 0x3F2]);
    }

    #[test]
    fn sections_are_hunks() {
        let src = "section main,code\nstart: lea table,a0\nmove.l #buffer,d0\nrts\n\
                   section tables,data_c\ntable: dc.l start, buffer\n\
                   section vars,bss\nds.l 1\nbuffer: ds.b 10\n\
                   section main,code\njmp start";
        let out = assemble_str(src, "amiga", &NoFs).unwrap().bytes;
        let l = longs(&out);
        // code: lea (6) move.l (6) rts (2) jmp (6) = 20 bytes, 5 longs
        assert_eq!(&l[..8], &[0x3F3, 0, 3, 0, 2, 5, 2 | 1 << 30, 4]);
        assert_eq!(&l[8..10], &[0x3E9, 5]);
        assert_eq!(&out[40..46], &[0x41, 0xF9, 0, 0, 0, 0]); // table is at the start of hunk 1
        assert_eq!(&out[46..52], &[0x20, 0x3C, 0, 0, 0, 4]); // buffer is 4 bytes into hunk 2
        // relocations of the code hunk: to hunk 0 (jmp start), hunk 1 (lea), hunk 2 (move.l)
        assert_eq!(&l[15..26], &[0x3EC, 1, 0, 16, 1, 1, 2, 1, 2, 8, 0]);
        assert_eq!(&l[26..30], &[0x3F2, 0x3EA, 2, 0]);
        assert_eq!(&l[30..], &[4, 0x3EC, 1, 0, 0, 1, 2, 4, 0, 0x3F2, 0x3EB, 4, 0x3F2]);
    }

    #[test]
    fn section_shorthands() {
        let out = assemble_str(" code
 nop
 bss_c
 ds.l 2
 data
 dc.w 1", "amiga", &NoFs).unwrap().bytes;
        assert_eq!(&longs(&out)[..8], &[0x3F3, 0, 3, 0, 2, 1, 2 | 1 << 30, 1]);
    }

    #[test]
    fn section_errors() {
        assert!(assemble_str("section a,bss\ndc.w 1", "amiga", &NoFs).is_err());
        assert!(assemble_str("section a,code\nsection a,data\n", "amiga", &NoFs).is_err());
        assert!(assemble_str("section a,code\nlea b(pc),a0\nsection c,data\nb: dc.w 0", "amiga", &NoFs).is_err());
        assert!(assemble_str("section a,stack", "amiga", &NoFs).is_err());
    }

    #[test]
    fn rejects_unrelocatable_uses() {
        assert!(assemble_str("start: dc.w start", "amiga", &NoFs).is_err());
        assert!(assemble_str(".org $1000\nnop", "amiga", &NoFs).is_err());
        assert!(assemble_str("start: move.l #start>>16,d0", "amiga", &NoFs).is_err());
        assert!(assemble_str("start: lea start(pc),a0\nrts", "amiga", &NoFs).is_ok());
    }
}
