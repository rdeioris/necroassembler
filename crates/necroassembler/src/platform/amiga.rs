//! Commodore Amiga executables (AmigaOS hunk format).
//!
//! The program is one code hunk, loaded into chip RAM so that copper lists, bitplanes and
//! samples can live next to the code. AmigaOS loads it at an unknown address: absolute
//! addresses of labels are always assembled as 32-bit values and listed in a RELOC32 block,
//! and `.org` cannot be used. Custom chip registers are predefined as offsets from `CUSTOM`
//! (`lea CUSTOM,a6` / `move.w #$7FFF,INTENA(a6)`), as in `hardware/custom.i`.

use crate::asm::Ctx;
use crate::cpu::{m68k::M68k, Cpu};
use crate::diag::{Result, Span};
use crate::parse::Operand;
use crate::platform::Platform;

pub struct Amiga;

const HUNK_HEADER: u32 = 0x3F3;
const HUNK_CODE: u32 = 0x3E9;
const HUNK_RELOC32: u32 = 0x3EC;
const HUNK_END: u32 = 0x3F2;
const MEMF_CHIP: u32 = 1 << 30;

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

    fn directive(&self, name: &str, _args: &[Operand], span: Span, ctx: &mut Ctx) -> Option<Result<()>> {
        match name {
            "org" => Some(Err(ctx.error(span, "an Amiga executable is loaded at an address chosen by AmigaOS: .org cannot be used"))),
            _ => None,
        }
    }

    fn relocatable(&self) -> bool {
        true
    }

    fn package(&self, mut code: Vec<u8>, relocations: &[u32]) -> std::result::Result<Vec<u8>, String> {
        while code.len() % 4 != 0 {
            code.push(0);
        }
        let longs = (code.len() / 4) as u32;
        let mut out = Vec::with_capacity(code.len() + 64 + relocations.len() * 4);
        let mut put = |v: u32| out.extend_from_slice(&v.to_be_bytes());
        for v in [HUNK_HEADER, 0, 1, 0, 0, longs | MEMF_CHIP, HUNK_CODE, longs] {
            put(v);
        }
        out.extend_from_slice(&code);
        let mut put = |v: u32| out.extend_from_slice(&v.to_be_bytes());
        if !relocations.is_empty() {
            put(HUNK_RELOC32);
            put(relocations.len() as u32);
            put(0); // relative to hunk 0
            for r in relocations {
                put(*r);
            }
            put(0);
        }
        put(HUNK_END);
        Ok(out)
    }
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
    fn rejects_unrelocatable_uses() {
        assert!(assemble_str("start: dc.w start", "amiga", &NoFs).is_err());
        assert!(assemble_str(".org $1000\nnop", "amiga", &NoFs).is_err());
        assert!(assemble_str("start: move.l #start>>16,d0", "amiga", &NoFs).is_err());
        assert!(assemble_str("start: lea start(pc),a0\nrts", "amiga", &NoFs).is_ok());
    }
}
