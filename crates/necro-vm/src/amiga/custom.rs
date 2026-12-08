//! The OCS custom chip registers: Agnus's, Denise's and Paula's, at $DFF000 + offset. Each is a
//! word, either read-only (the chips drive the bus), write-only, or a strobe (a write whose value
//! does not matter: the address alone does something). Reading a write-only register gives what
//! was last on the bus; writing a read-only one does nothing. The names are the ones
//! `hardware/custom.i` and necroassembler's `amiga` target use, the high word's name (`xxxPTH`,
//! `xxxLCH`) for a pointer's first register. The ECS-only registers are not here: the machine is
//! an A500 with the original chips.

/// How a register is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Read only.
    R,
    /// Write only.
    W,
    /// A strobe: writing it, whatever the value, does something.
    S,
}

/// One custom register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reg {
    /// $000-$1FE, even.
    pub offset: u16,
    pub name: &'static str,
    pub dir: Dir,
}

const fn r(offset: u16, name: &'static str, dir: Dir) -> Reg {
    Reg { offset, name, dir }
}

use Dir::{R, S, W};

/// Every OCS register, in offset order.
pub const REGS: &[Reg] = &[
    r(0x000, "BLTDDAT", W),
    r(0x002, "DMACONR", R),
    r(0x004, "VPOSR", R),
    r(0x006, "VHPOSR", R),
    r(0x008, "DSKDATR", W),
    r(0x00A, "JOY0DAT", R),
    r(0x00C, "JOY1DAT", R),
    r(0x00E, "CLXDAT", R),
    r(0x010, "ADKCONR", R),
    r(0x012, "POT0DAT", R),
    r(0x014, "POT1DAT", R),
    r(0x016, "POTGOR", R),
    r(0x018, "SERDATR", R),
    r(0x01A, "DSKBYTR", R),
    r(0x01C, "INTENAR", R),
    r(0x01E, "INTREQR", R),
    r(0x020, "DSKPTH", W),
    r(0x022, "DSKPTL", W),
    r(0x024, "DSKLEN", W),
    r(0x026, "DSKDAT", W),
    r(0x028, "REFPTR", W),
    r(0x02A, "VPOSW", W),
    r(0x02C, "VHPOSW", W),
    r(0x02E, "COPCON", W),
    r(0x030, "SERDAT", W),
    r(0x032, "SERPER", W),
    r(0x034, "POTGO", W),
    r(0x036, "JOYTEST", W),
    r(0x038, "STREQU", S),
    r(0x03A, "STRVBL", S),
    r(0x03C, "STRHOR", S),
    r(0x03E, "STRLONG", S),
    r(0x040, "BLTCON0", W),
    r(0x042, "BLTCON1", W),
    r(0x044, "BLTAFWM", W),
    r(0x046, "BLTALWM", W),
    r(0x048, "BLTCPTH", W),
    r(0x04A, "BLTCPTL", W),
    r(0x04C, "BLTBPTH", W),
    r(0x04E, "BLTBPTL", W),
    r(0x050, "BLTAPTH", W),
    r(0x052, "BLTAPTL", W),
    r(0x054, "BLTDPTH", W),
    r(0x056, "BLTDPTL", W),
    r(0x058, "BLTSIZE", W),
    r(0x060, "BLTCMOD", W),
    r(0x062, "BLTBMOD", W),
    r(0x064, "BLTAMOD", W),
    r(0x066, "BLTDMOD", W),
    r(0x070, "BLTCDAT", W),
    r(0x072, "BLTBDAT", W),
    r(0x074, "BLTADAT", W),
    r(0x07C, "DENISEID", R),
    r(0x07E, "DSKSYNC", W),
    r(0x080, "COP1LCH", W),
    r(0x082, "COP1LCL", W),
    r(0x084, "COP2LCH", W),
    r(0x086, "COP2LCL", W),
    r(0x088, "COPJMP1", S),
    r(0x08A, "COPJMP2", S),
    r(0x08C, "COPINS", W),
    r(0x08E, "DIWSTRT", W),
    r(0x090, "DIWSTOP", W),
    r(0x092, "DDFSTRT", W),
    r(0x094, "DDFSTOP", W),
    r(0x096, "DMACON", W),
    r(0x098, "CLXCON", W),
    r(0x09A, "INTENA", W),
    r(0x09C, "INTREQ", W),
    r(0x09E, "ADKCON", W),
    r(0x0A0, "AUD0LCH", W),
    r(0x0A2, "AUD0LCL", W),
    r(0x0A4, "AUD0LEN", W),
    r(0x0A6, "AUD0PER", W),
    r(0x0A8, "AUD0VOL", W),
    r(0x0AA, "AUD0DAT", W),
    r(0x0B0, "AUD1LCH", W),
    r(0x0B2, "AUD1LCL", W),
    r(0x0B4, "AUD1LEN", W),
    r(0x0B6, "AUD1PER", W),
    r(0x0B8, "AUD1VOL", W),
    r(0x0BA, "AUD1DAT", W),
    r(0x0C0, "AUD2LCH", W),
    r(0x0C2, "AUD2LCL", W),
    r(0x0C4, "AUD2LEN", W),
    r(0x0C6, "AUD2PER", W),
    r(0x0C8, "AUD2VOL", W),
    r(0x0CA, "AUD2DAT", W),
    r(0x0D0, "AUD3LCH", W),
    r(0x0D2, "AUD3LCL", W),
    r(0x0D4, "AUD3LEN", W),
    r(0x0D6, "AUD3PER", W),
    r(0x0D8, "AUD3VOL", W),
    r(0x0DA, "AUD3DAT", W),
    r(0x0E0, "BPL1PTH", W),
    r(0x0E2, "BPL1PTL", W),
    r(0x0E4, "BPL2PTH", W),
    r(0x0E6, "BPL2PTL", W),
    r(0x0E8, "BPL3PTH", W),
    r(0x0EA, "BPL3PTL", W),
    r(0x0EC, "BPL4PTH", W),
    r(0x0EE, "BPL4PTL", W),
    r(0x0F0, "BPL5PTH", W),
    r(0x0F2, "BPL5PTL", W),
    r(0x0F4, "BPL6PTH", W),
    r(0x0F6, "BPL6PTL", W),
    r(0x100, "BPLCON0", W),
    r(0x102, "BPLCON1", W),
    r(0x104, "BPLCON2", W),
    r(0x108, "BPL1MOD", W),
    r(0x10A, "BPL2MOD", W),
    r(0x110, "BPL1DAT", W),
    r(0x112, "BPL2DAT", W),
    r(0x114, "BPL3DAT", W),
    r(0x116, "BPL4DAT", W),
    r(0x118, "BPL5DAT", W),
    r(0x11A, "BPL6DAT", W),
    r(0x120, "SPR0PTH", W),
    r(0x122, "SPR0PTL", W),
    r(0x124, "SPR1PTH", W),
    r(0x126, "SPR1PTL", W),
    r(0x128, "SPR2PTH", W),
    r(0x12A, "SPR2PTL", W),
    r(0x12C, "SPR3PTH", W),
    r(0x12E, "SPR3PTL", W),
    r(0x130, "SPR4PTH", W),
    r(0x132, "SPR4PTL", W),
    r(0x134, "SPR5PTH", W),
    r(0x136, "SPR5PTL", W),
    r(0x138, "SPR6PTH", W),
    r(0x13A, "SPR6PTL", W),
    r(0x13C, "SPR7PTH", W),
    r(0x13E, "SPR7PTL", W),
    r(0x140, "SPR0POS", W),
    r(0x142, "SPR0CTL", W),
    r(0x144, "SPR0DATA", W),
    r(0x146, "SPR0DATB", W),
    r(0x148, "SPR1POS", W),
    r(0x14A, "SPR1CTL", W),
    r(0x14C, "SPR1DATA", W),
    r(0x14E, "SPR1DATB", W),
    r(0x150, "SPR2POS", W),
    r(0x152, "SPR2CTL", W),
    r(0x154, "SPR2DATA", W),
    r(0x156, "SPR2DATB", W),
    r(0x158, "SPR3POS", W),
    r(0x15A, "SPR3CTL", W),
    r(0x15C, "SPR3DATA", W),
    r(0x15E, "SPR3DATB", W),
    r(0x160, "SPR4POS", W),
    r(0x162, "SPR4CTL", W),
    r(0x164, "SPR4DATA", W),
    r(0x166, "SPR4DATB", W),
    r(0x168, "SPR5POS", W),
    r(0x16A, "SPR5CTL", W),
    r(0x16C, "SPR5DATA", W),
    r(0x16E, "SPR5DATB", W),
    r(0x170, "SPR6POS", W),
    r(0x172, "SPR6CTL", W),
    r(0x174, "SPR6DATA", W),
    r(0x176, "SPR6DATB", W),
    r(0x178, "SPR7POS", W),
    r(0x17A, "SPR7CTL", W),
    r(0x17C, "SPR7DATA", W),
    r(0x17E, "SPR7DATB", W),
    r(0x180, "COLOR00", W),
    r(0x182, "COLOR01", W),
    r(0x184, "COLOR02", W),
    r(0x186, "COLOR03", W),
    r(0x188, "COLOR04", W),
    r(0x18A, "COLOR05", W),
    r(0x18C, "COLOR06", W),
    r(0x18E, "COLOR07", W),
    r(0x190, "COLOR08", W),
    r(0x192, "COLOR09", W),
    r(0x194, "COLOR10", W),
    r(0x196, "COLOR11", W),
    r(0x198, "COLOR12", W),
    r(0x19A, "COLOR13", W),
    r(0x19C, "COLOR14", W),
    r(0x19E, "COLOR15", W),
    r(0x1A0, "COLOR16", W),
    r(0x1A2, "COLOR17", W),
    r(0x1A4, "COLOR18", W),
    r(0x1A6, "COLOR19", W),
    r(0x1A8, "COLOR20", W),
    r(0x1AA, "COLOR21", W),
    r(0x1AC, "COLOR22", W),
    r(0x1AE, "COLOR23", W),
    r(0x1B0, "COLOR24", W),
    r(0x1B2, "COLOR25", W),
    r(0x1B4, "COLOR26", W),
    r(0x1B6, "COLOR27", W),
    r(0x1B8, "COLOR28", W),
    r(0x1BA, "COLOR29", W),
    r(0x1BC, "COLOR30", W),
    r(0x1BE, "COLOR31", W),
];

/// The register at `offset` (even, $000-$1FE), if there is one.
pub fn reg(offset: u16) -> Option<&'static Reg> {
    REGS.binary_search_by_key(&offset, |r| r.offset).ok().map(|i| &REGS[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_has_every_ocs_register_once_in_order() {
        assert!(REGS.windows(2).all(|w| w[0].offset < w[1].offset));
        assert_eq!(reg(0x096).unwrap().name, "DMACON");
        assert_eq!(reg(0x002).unwrap().name, "DMACONR");
        assert!(matches!(reg(0x002).unwrap().dir, Dir::R));
        assert!(matches!(reg(0x088).unwrap().dir, Dir::S));
        assert_eq!(reg(0x180).unwrap().name, "COLOR00");
        assert_eq!(reg(0x1BE).unwrap().name, "COLOR31");
    }

    #[test]
    fn ecs_registers_and_gaps_have_no_entry() {
        assert!(reg(0x05C).is_none(), "BLTSIZV is ECS");
        assert!(reg(0x106).is_none(), "BPLCON3 is ECS");
        assert!(reg(0x068).is_none());
        assert!(reg(0x1C0).is_none());
        assert!(matches!(reg(0x058).unwrap().dir, Dir::W), "BLTSIZE starts a blit but takes its value");
    }
}
