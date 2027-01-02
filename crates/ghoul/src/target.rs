//! The machines: their memory, their interrupt vectors and their registers.
//!
//! A register's name and address come from the assembler's own table (`Platform::symbols`). What is
//! added here is what the assembler doesn't know: how wide each one is, and whether it can be read or
//! written.

use necroassembler::platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cpu {
    M68000,
    Mos6502,
    /// The R3000A.
    Mips,
    W65816,
    /// The LR35902 of the Game Boy.
    Sm83,
}

impl Cpu {
    /// Bytes in a pointer or an `addr`.
    pub fn pointer_size(self) -> u32 {
        match self {
            Cpu::M68000 | Cpu::Mips => 4,
            Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83 => 2,
        }
    }

    pub fn big_endian(self) -> bool {
        self == Cpu::M68000
    }

    /// Numbers start at a multiple of their size, up to this.
    pub fn align(self) -> u32 {
        match self {
            Cpu::M68000 => 2,
            Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83 => 1,
            Cpu::Mips => 4,
        }
    }

    /// True if a function's locals have addresses of their own, so that it can't start while it is
    /// running.
    pub fn fixed_locals(self) -> bool {
        matches!(self, Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83)
    }

    /// True if there is memory that only a `*far` pointer reaches.
    pub fn has_far(self) -> bool {
        self == Cpu::W65816
    }

    /// As errors call it.
    pub fn name(self) -> &'static str {
        match self {
            Cpu::M68000 => "68000",
            Cpu::Mos6502 => "6502",
            Cpu::Mips => "R3000",
            Cpu::W65816 => "65816",
            Cpu::Sm83 => "SM83",
        }
    }

    /// Registers that `asm` names and that the program's own names can't be, in lower case.
    pub fn is_register(self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        match self {
            Cpu::Mos6502 => matches!(name.as_str(), "a" | "x" | "y"),
            Cpu::W65816 => matches!(name.as_str(), "a" | "x" | "y" | "s"),
            Cpu::M68000 => {
                matches!(name.as_str(), "sp" | "usp" | "ssp" | "sr" | "ccr" | "pc")
                    || matches!(name.as_bytes(), [b'a' | b'd', b'0'..=b'7'])
            }
            // and the conditions of its jumps
            Cpu::Sm83 => {
                matches!(name.as_str(), "a" | "b" | "c" | "d" | "e" | "h" | "l" | "af" | "bc" | "de" | "hl" | "sp")
                    || matches!(name.as_str(), "hli" | "hld" | "z" | "nz" | "nc")
            }
            // they start with `$` there
            Cpu::Mips => false,
        }
    }

    /// True for a register that a local can be pinned to.
    pub fn can_pin(self, name: &str) -> bool {
        match self {
            Cpu::Mos6502 | Cpu::W65816 => matches!(name, "a" | "x" | "y"),
            Cpu::Sm83 => matches!(name, "b" | "c" | "d" | "e" | "bc" | "de"),
            Cpu::M68000 => matches!(name.as_bytes(), [b'd', b'0'..=b'7'] | [b'a', b'0'..=b'6']),
            Cpu::Mips => {
                matches!(name.as_bytes(), [b'v', b'0' | b'1'] | [b'a', b'0'..=b'3'])
                    || matches!(name.as_bytes(), [b't', b'0'..=b'9'] | [b's', b'0'..=b'7'] | b"fp")
            }
        }
    }

    /// Those registers, for an error.
    pub fn pins(self) -> &'static str {
        match self {
            Cpu::Mos6502 | Cpu::W65816 => "a, x and y",
            Cpu::Sm83 => "b, c, d, e, bc and de",
            Cpu::M68000 => "d0 to d7 and a0 to a6",
            Cpu::Mips => "v0, v1, a0 to a3, t0 to t9, s0 to s7 and fp",
        }
    }

    /// What starts a comment in the assembler's syntax.
    pub fn comment(self) -> char {
        match self {
            Cpu::Mips => '#',
            _ => ';',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Both,
}

/// What a register holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    U8,
    U16,
    U32,
    Addr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Register {
    pub address: i64,
    pub holds: Holds,
    pub access: Access,
}

/// What has been pushed when the handler starts, besides what the CPU pushes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Direct,
    /// The C64's KERNAL has pushed A, X and Y.
    AxyPushed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vector {
    pub address: i64,
    pub in_rom: bool,
    pub entry: Entry,
    /// Handlers of a higher level interrupt those of a lower one. The 6502's NMI is 7 and its IRQ 1.
    pub level: u8,
}

/// `end` is the first address after the region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug)]
pub struct Target {
    pub name: &'static str,
    pub cpu: Cpu,
    pub vectors: &'static [Vector],
    pub program: Region,
    /// RAM for variables. Where `start` is 0 it follows the program.
    pub variables: Region,
    pub zero_page: Option<Region>,
    /// Where `in far` puts constants and variables.
    pub far: Option<(Region, Region)>,
    /// Where the banks of the cartridge that `in bank(n)` names appear, one at a time.
    pub banks: Option<Region>,
    /// ROMs out of the CPU's reach, for constants declared `in` them.
    pub roms: &'static [&'static str],
    /// The fields `cartridge { ... }` accepts; none where there is no header.
    pub cartridge: &'static [&'static str],
    /// Those that are functions, for the machine's own ROM to call.
    pub entries: &'static [&'static str],
    describe: Describe,
}

/// From the assembler's name and value: the address, what it holds and how it can be used.
type Describe = fn(&str, i64) -> Option<(i64, Holds, Access)>;

const fn vector(address: i64, in_rom: bool, level: u8) -> Vector {
    Vector { address, in_rom, entry: Entry::Direct, level }
}

const fn levels(in_rom: bool) -> [Vector; 7] {
    let mut all = [vector(0x64, in_rom, 1); 7];
    let mut i = 0;
    while i < 7 {
        all[i] = vector(0x64 + 4 * i as i64, in_rom, i as u8 + 1);
        i += 1;
    }
    all
}

const fn region(start: u32, end: u32) -> Region {
    Region { start, end }
}

pub static TARGETS: &[Target] = &[
    Target {
        name: "genesis",
        cpu: Cpu::M68000,
        vectors: &levels(true),
        program: region(0x200, 0x40_0000),
        variables: region(0xFF_0000, 0x100_0000),
        zero_page: None,
        far: None,
        banks: None,
        roms: &[],
        cartridge: &[
            "title",
            "system",
            "copyright",
            "domestic_name",
            "overseas_name",
            "serial",
            "io",
            "sram",
            "modem",
            "notes",
            "region",
        ],
        entries: &[],
        describe: genesis,
    },
    Target {
        name: "amiga",
        cpu: Cpu::M68000,
        vectors: &levels(false),
        program: region(0, 0x20_0000),
        variables: region(0, 0x20_0000),
        zero_page: None,
        far: None,
        banks: None,
        roms: &[],
        cartridge: &[],
        entries: &[],
        describe: amiga,
    },
    Target {
        name: "nes",
        cpu: Cpu::Mos6502,
        vectors: &[vector(0xFFFA, true, 7), vector(0xFFFE, true, 1)],
        program: region(0xC000, 0xFFFA),
        variables: region(0x200, 0x800),
        zero_page: Some(region(0, 0x100)),
        far: None,
        banks: None,
        roms: &["chr"],
        cartridge: &["prg_roms", "chr_roms", "mapper", "mirroring", "battery"],
        entries: &[],
        describe: nes,
    },
    Target {
        name: "c64",
        cpu: Cpu::Mos6502,
        vectors: &[
            Vector { address: 0x314, in_rom: false, entry: Entry::AxyPushed, level: 1 },
            vector(0x318, false, 7),
            vector(0xFFFA, false, 7),
            vector(0xFFFE, false, 1),
        ],
        program: region(0x801, 0xA000),
        variables: region(0, 0xA000),
        zero_page: Some(region(0x02, 0x90)),
        far: None,
        banks: None,
        roms: &[],
        cartridge: &[],
        entries: &[],
        describe: c64,
    },
    Target {
        name: "atari2600",
        cpu: Cpu::Mos6502,
        vectors: &[],
        program: region(0xF000, 0xFFFA),
        variables: region(0x80, 0x100),
        zero_page: Some(region(0x80, 0x100)),
        far: None,
        banks: None,
        roms: &[],
        cartridge: &[],
        entries: &[],
        describe: atari2600,
    },
    Target {
        name: "psx",
        cpu: Cpu::Mips,
        vectors: &[vector(0x8000_0080, false, 1)],
        program: region(0x8001_0000, 0x801F_FFF0),
        variables: region(0, 0x801F_FFF0),
        zero_page: None,
        far: None,
        banks: None,
        roms: &[],
        cartridge: &[],
        entries: &[],
        describe: psx,
    },
    Target {
        name: "apple2",
        cpu: Cpu::Mos6502,
        vectors: &[],
        program: region(0x803, 0x6000),
        variables: region(0x6000, 0x9600),
        zero_page: Some(region(0, 0x100)),
        far: None,
        banks: None,
        roms: &[],
        cartridge: &[],
        entries: &[],
        describe: apple2,
    },
    Target {
        name: "snes",
        cpu: Cpu::W65816,
        vectors: &[vector(0xFFEA, true, 7), vector(0xFFEE, true, 1)],
        program: region(0x8000, 0xFFC0),
        variables: region(0x100, 0x2000),
        zero_page: Some(region(0, 0x100)),
        far: Some((region(0x01_8000, 0x70_0000), region(0x7E_2000, 0x80_0000))),
        banks: None,
        roms: &[],
        cartridge: &["title", "region", "version", "sram"],
        entries: &[],
        describe: snes,
    },
    Target {
        name: "neogeo",
        cpu: Cpu::M68000,
        vectors: &NEOGEO_VECTORS,
        program: region(0x192, 0x10_0000),
        variables: region(0x10_0000, 0x10_F300),
        zero_page: None,
        far: None,
        banks: None,
        roms: &["srom", "mrom", "vrom", "crom"],
        cartridge: &["name", "maker", "year", "genre", "screenshot", "ngh", "eyecatcher"],
        entries: &["player_start", "demo_end", "coin_sound"],
        describe: neogeo,
    },
    Target {
        name: "gameboy",
        cpu: Cpu::Sm83,
        vectors: &GAMEBOY_VECTORS,
        program: region(0x150, 0x8000),
        variables: region(0xC000, 0xE000),
        zero_page: Some(region(0xFF80, 0xFFFF)),
        far: None,
        banks: Some(region(0x4000, 0x8000)),
        roms: &[],
        cartridge: &[
            "title",
            "manufacturer",
            "cgb",
            "license",
            "sgb",
            "type",
            "ram_size",
            "destination",
            "old_license",
            "version",
        ],
        entries: &[],
        describe: gameboy,
    },
];

/// The Neo Geo's vertical blank, its timer, and the interrupt after a reset.
const NEOGEO_VECTORS: [Vector; 3] = [vector(0x64, true, 1), vector(0x68, true, 2), vector(0x6C, true, 3)];

/// The Game Boy's vertical blank, its LCD, timer, serial port and buttons.
const GAMEBOY_VECTORS: [Vector; 5] =
    [vector(0x40, true, 1), vector(0x48, true, 1), vector(0x50, true, 1), vector(0x58, true, 1), vector(0x60, true, 1)];

pub fn by_name(name: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|t| t.name == name)
}

impl Target {
    /// The predefined register of that name. None for the assembler's other names, which are not
    /// registers a program reaches through a pointer.
    pub fn register(&self, name: &str) -> Option<(&'static str, Register)> {
        let (name, value) = *platform::by_name(self.name)?.symbols().iter().find(|s| s.0 == name)?;
        let (address, holds, access) = (self.describe)(name, value)?;
        Some((name, Register { address, holds, access }))
    }

    pub fn vector(&self, address: i64) -> Option<&'static Vector> {
        self.vectors.iter().find(|v| v.address == address)
    }
}

use Access::*;
use Holds::*;

fn genesis(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let (holds, access) = match name {
        // the variables' own memory
        "RAM" => return None,
        "IO_VERSION" => (U8, Read),
        "Z80_RAM" | "YM2612" => (U8, Both),
        _ if name.starts_with("IO_") => (U8, Both),
        "PSG" => (U8, Write),
        "TMSS" => (U32, Write),
        "VDP_HV" => (U16, Read),
        _ => (U16, Both),
    };
    Some((at, holds, access))
}

fn amiga(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    match name {
        // the bases of the custom chips and the CIAs, whose registers have their own names
        "CUSTOM" | "CIAA" | "CIAB" => return None,
        // written by the DMA alone
        "BLTDDAT" | "DSKDATR" => return None,
        // library calls
        _ if name.starts_with("_LVO") => return None,
        "EXECBASE" => return Some((at, Addr, Read)),
        "CIAAPRA" | "CIABPRA" => return Some((at, U8, Both)),
        _ => {}
    }
    let read = matches!(name, "JOY0DAT" | "JOY1DAT" | "POT0DAT" | "POT1DAT" | "CLXDAT" | "DENISEID")
        || matches!(name, "DMACONR" | "VPOSR" | "VHPOSR" | "ADKCONR" | "POTGOR" | "SERDATR" | "DSKBYTR")
        || matches!(name, "INTENAR" | "INTREQR" | "HHPOSR");
    let holds = match name {
        "BLTCON0L" => U8,
        _ if name.ends_with("LC") || name.ends_with("PT") => Addr,
        _ => U16,
    };
    Some((0xDF_F000 + at, holds, if read { Read } else { Write }))
}

fn nes(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let access = match name {
        "PPUSTATUS" => Read,
        "OAMDATA" | "PPUDATA" | "SND_CHN" | "JOY1" | "JOY2" => Both,
        _ => Write,
    };
    Some((at, U8, access))
}

fn c64(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let (holds, access) = match name {
        "CINV" | "CBINV" | "NMINV" => (Addr, Both),
        "LPENX" | "LPENY" | "SPSPCL" | "SPBGCL" => (U8, Read),
        _ if (0xD400..0xD419).contains(&at) => (U8, Write),
        _ if (0xD419..0xD41D).contains(&at) => (U8, Read),
        _ => (U8, Both),
    };
    Some((at, holds, access))
}

fn atari2600(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let access = match name {
        "INTIM" | "TIMINT" => Read,
        _ if name.starts_with("CX") && name != "CXCLR" || name.starts_with("INPT") => Read,
        _ if !(0x80..0x294).contains(&at) => Write,
        _ => Both,
    };
    Some((at, U8, access))
}

fn psx(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let (holds, access) = match name {
        // whole areas
        "RAM" | "RAM_UNCACHED" | "SCRATCHPAD" | "IO" | "BIOS" => return None,
        "GPUREAD" | "GPUSTAT" => (U32, Read),
        "GP0" | "GP1" => (U32, Write),
        "JOY_DATA" | "CDROM" => (U8, Both),
        "JOY_STAT" => (U32, Read),
        "SPU_STAT" => (U16, Read),
        _ if name.ends_with("_MADR") => (Addr, Both),
        _ if name.starts_with("JOY_") || name.starts_with("SPU") || name.starts_with("T") => (U16, Both),
        _ => (U32, Both),
    };
    Some((at, holds, access))
}

fn apple2(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let read = name == "KBD" || (0xC060..0xC070).contains(&at);
    Some((at, U8, if read { Read } else { Both }))
}

fn snes(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let access = match at {
        // the work RAM, a whole area
        _ if name == "WRAM" => return None,
        0x2134..=0x213F | 0x4210..=0x421F => Read,
        0x2100..=0x2133 | 0x2181..=0x2183 | 0x4200..=0x420F => Write,
        _ => Both,
    };
    Some((at, U8, access))
}

fn neogeo(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let holds = match name {
        // whole areas, and the routines of the system ROM
        "RAMSTART" | "SYSROM" => return None,
        _ if (0xC0_0000..0xD0_0000).contains(&at) => return None,
        // addresses in video memory and numbers of bits
        _ if at < 0x10_0000 => return None,
        "BIOS_MESS_POINT" | "BIOS_CARD_START" => Addr,
        "BIOS_FRAME_COUNTER" => U32,
        "BIOS_CARD_SIZE" | "BIOS_CARD_FCB" | "MEMCARD" | "PALETTES" | "BACKDROP" => U16,
        _ if (0x3C_0000..0x3D_0000).contains(&at) => U16,
        _ => U8,
    };
    let access = match name {
        "REG_P1CNT" | "REG_P2CNT" | "REG_SYSTYPE" | "REG_STATUS_A" | "REG_STATUS_B" => Read,
        "REG_TIMERHIGH" | "REG_TIMERLOW" | "REG_IRQACK" | "REG_TIMERSTOP" => Write,
        _ if (0x38_0000..0x3B_0000).contains(&at) => Write,
        _ => Both,
    };
    Some((at, holds, access))
}

fn gameboy(name: &str, at: i64) -> Option<(i64, Holds, Access)> {
    let access = match name {
        "LY" => Read,
        "NR13" | "HDMA1" | "HDMA2" | "HDMA3" | "HDMA4" => Write,
        // whole areas
        _ if !(0xFF00..0xFF80).contains(&at) && name != "IE" => return None,
        _ => Both,
    };
    Some((at, U8, access))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(target: &str) -> Vec<(&'static str, Option<Register>)> {
        let t = by_name(target).unwrap();
        platform::by_name(target).unwrap().symbols().iter().map(|s| (s.0, t.register(s.0).map(|r| r.1))).collect()
    }

    fn with(target: &str, access: Access) -> String {
        let names: Vec<_> =
            all(target).iter().filter(|r| r.1.is_some_and(|r| r.access == access)).map(|r| r.0).collect();
        names.join(" ")
    }

    fn holding(target: &str, holds: Holds) -> String {
        let names: Vec<_> = all(target).iter().filter(|r| r.1.is_some_and(|r| r.holds == holds)).map(|r| r.0).collect();
        names.join(" ")
    }

    #[test]
    fn every_target_is_one_of_the_assemblers() {
        for t in TARGETS {
            let p = platform::by_name(t.name).unwrap();
            assert_eq!(p.cpu().big_endian(), t.cpu.big_endian(), "{}", t.name);
        }
        assert!(by_name("sms").is_none());
    }

    fn is_call(name: &str) -> bool {
        let symbols = platform::by_name("neogeo").unwrap().symbols();
        name.strip_prefix("neogeo ")
            .is_some_and(|n| symbols.iter().any(|s| s.0 == n && (0xC0_0001..0xD0_0000).contains(&s.1)))
    }

    #[test]
    fn names_that_are_not_registers() {
        let left: Vec<String> = TARGETS
            .iter()
            .flat_map(|t| all(t.name).into_iter().filter(|r| r.1.is_none()).map(move |r| format!("{} {}", t.name, r.0)))
            .filter(|n| !n.contains("_LVO"))
            .collect();
        let amiga = ["amiga CUSTOM", "amiga CIAA", "amiga CIAB", "amiga BLTDDAT", "amiga DSKDATR"];
        // the routines of the system ROM have names of their own
        let left: Vec<String> = left.into_iter().filter(|n| !is_call(n)).collect();
        let neogeo = ["RAMSTART", "SYSROM", "SCB1", "FIXMAP", "SCB2", "SCB3", "SCB4", "CNT_UP", "CNT_DOWN", "CNT_LEFT"]
            .into_iter()
            .chain(["CNT_RIGHT", "CNT_A", "CNT_B", "CNT_C", "CNT_D"])
            .chain(["CNT_START1", "CNT_SELECT1", "CNT_START2", "CNT_SELECT2"])
            .map(|n| format!("neogeo {n}"))
            .collect::<Vec<_>>();
        let neogeo: Vec<&str> = neogeo.iter().map(String::as_str).collect();
        let psx = ["psx RAM", "psx RAM_UNCACHED", "psx SCRATCHPAD", "psx IO", "psx BIOS"];
        let gameboy = ["TMAP0", "TMAP1", "WRAM", "WRAM0", "WRAM1", "OAM", "HRAM"].map(|n| format!("gameboy {n}"));
        let gameboy: Vec<&str> = std::iter::once("gameboy VRAM").chain(gameboy.iter().map(String::as_str)).collect();
        assert_eq!(left, [&["genesis RAM"], &amiga[..], &psx, &["snes WRAM"], &neogeo, &gameboy].concat());
    }

    #[test]
    fn addresses() {
        let at = |t: &str, n: &str| by_name(t).unwrap().register(n).unwrap().1.address;
        assert_eq!(at("amiga", "COLOR00"), 0xDFF180);
        assert_eq!(at("amiga", "CIAAPRA"), 0xBFE001);
        assert_eq!(at("amiga", "EXECBASE"), 4);
        assert_eq!(at("genesis", "VDP_CTRL"), 0xC00004);
        assert_eq!(at("nes", "JOY2"), 0x4017);
    }

    #[test]
    fn accesses() {
        assert_eq!(with("genesis", Read), "IO_VERSION VDP_HV");
        assert_eq!(with("genesis", Write), "TMSS PSG");
        assert_eq!(with("nes", Read), "PPUSTATUS");
        assert_eq!(with("nes", Both), "OAMDATA PPUDATA SND_CHN JOY1 JOY2");
        assert_eq!(with("c64", Read), "LPENX LPENY SPSPCL SPBGCL POTX POTY RANDOM ENV3");
        assert_eq!(all("c64").iter().filter(|r| r.1.unwrap().access == Write).count(), 25);
        assert_eq!(
            with("atari2600", Read),
            "CXM0P CXM1P CXP0FB CXP1FB CXM0FB CXM1FB CXBLPF CXPPMM INPT0 INPT1 INPT2 INPT3 INPT4 INPT5 INTIM TIMINT"
        );
        assert_eq!(with("atari2600", Both), "SWCHA SWACNT SWCHB SWBCNT");
        assert_eq!(with("apple2", Read), "KBD TAPEIN BUTN0 BUTN1 BUTN2 PADDL0 PADDL1 PADDL2 PADDL3");
        assert_eq!(
            with("amiga", Read),
            "EXECBASE DMACONR VPOSR VHPOSR JOY0DAT JOY1DAT CLXDAT ADKCONR POT0DAT POT1DAT POTGOR SERDATR DSKBYTR \
             INTENAR INTREQR DENISEID HHPOSR"
        );
        assert_eq!(with("amiga", Both), "CIAAPRA CIABPRA");
        assert_eq!(with("psx", Read), "JOY_STAT GPUREAD GPUSTAT SPU_STAT");
        assert_eq!(with("psx", Write), "GP0 GP1");
        assert_eq!(
            with("snes", Read),
            "MPYL MPYM MPYH SLHV RDOAM RDVRAML RDVRAMH RDCGRAM OPHCT OPVCT STAT77 STAT78 RDNMI TIMEUP HVBJOY RDIO \
             RDDIVL RDDIVH RDMPYL RDMPYH JOY1L JOY1H JOY2L JOY2H"
        );
        assert_eq!(with("neogeo", Read), "REG_P1CNT REG_SYSTYPE REG_STATUS_A REG_P2CNT REG_STATUS_B");
        assert_eq!(with("gameboy", Read), "LY");
        assert_eq!(with("gameboy", Write), "NR13 HDMA1 HDMA2 HDMA3 HDMA4");
        assert!(with("neogeo", Both)
            .starts_with("REG_DIPSW REG_SOUND REG_VRAMADDR REG_VRAMRW REG_VRAMMOD REG_LSPCMODE PALETTES"));
        assert!(with("snes", Both).starts_with("APUIO0 APUIO1 APUIO2 APUIO3 WMDATA JOYSER0 JOYSER1 DMAP0"));
    }

    #[test]
    fn widths() {
        assert_eq!(
            holding("genesis", U8),
            "Z80_RAM YM2612 IO_VERSION IO_DATA1 IO_DATA2 IO_DATA3 IO_CTRL1 IO_CTRL2 IO_CTRL3 PSG"
        );
        assert_eq!(holding("genesis", U32), "TMSS");
        assert_eq!(holding("amiga", U8), "CIAAPRA CIABPRA BLTCON0L");
        assert_eq!(
            holding("amiga", Addr),
            "EXECBASE COP1LC COP2LC AUD0LC AUD1LC AUD2LC AUD3LC BPL1PT BPL2PT BPL3PT BPL4PT BPL5PT BPL6PT \
             SPR0PT SPR1PT SPR2PT SPR3PT SPR4PT SPR5PT SPR6PT SPR7PT"
        );
        assert_eq!(holding("c64", Addr), "CINV CBINV NMINV");
        assert_eq!(holding("psx", U8), "JOY_DATA CDROM");
        assert_eq!(
            holding("psx", U16),
            "JOY_MODE JOY_CTRL JOY_BAUD T0_COUNT T0_MODE T0_TARGET T1_COUNT T1_MODE T1_TARGET T2_COUNT T2_MODE \
             T2_TARGET SPU SPU_MAIN_VOL_L SPU_MAIN_VOL_R SPU_KEY_ON SPU_KEY_OFF SPU_CNT SPU_STAT"
        );
        assert_eq!(
            holding("neogeo", U16),
            "REG_VRAMADDR REG_VRAMRW REG_VRAMMOD REG_LSPCMODE REG_TIMERHIGH REG_TIMERLOW REG_IRQACK REG_TIMERSTOP \
             PALETTES BACKDROP MEMCARD BIOS_CARD_SIZE BIOS_CARD_FCB"
        );
        assert_eq!(holding("neogeo", U32), "BIOS_FRAME_COUNTER");
        assert_eq!(holding("neogeo", Addr), "BIOS_MESS_POINT BIOS_CARD_START");
        assert_eq!(holding("psx", Addr), "D0_MADR D1_MADR D2_MADR D3_MADR D4_MADR D6_MADR");
    }

    #[test]
    fn the_assembler_knows_every_cartridge_field() {
        for t in TARGETS {
            for field in t.cartridge {
                let start = match t.name {
                    "genesis" => ".goto $100\n.cartridge",
                    "neogeo" => ".goto $100\n.cartridge 0",
                    "gameboy" => ".org $0 $7FFF\n.goto $100\n.cartridge",
                    _ => ".cartridge",
                };
                let text = t.name == "genesis" || matches!(*field, "title" | "name" | "maker");
                let value = if text { "\"U\"" } else { "1" };
                let source = format!("{start}\n.cartridge_{field} {value}\n");
                let r = necroassembler::assemble_str(&source, t.name, &necroassembler::source::NoFs);
                assert!(r.is_ok(), "{} {field}: {:?}", t.name, r.err().map(|e| e.diagnostics));
            }
        }
    }

    #[test]
    fn vectors() {
        let at = |t: &str| by_name(t).unwrap().vectors.iter().map(|v| (v.address, v.level)).collect::<Vec<_>>();
        assert_eq!(at("genesis"), [(0x64, 1), (0x68, 2), (0x6C, 3), (0x70, 4), (0x74, 5), (0x78, 6), (0x7C, 7)]);
        assert_eq!(at("amiga"), at("genesis"));
        assert_eq!(at("nes"), [(0xFFFA, 7), (0xFFFE, 1)]);
        assert_eq!(at("c64"), [(0x314, 1), (0x318, 7), (0xFFFA, 7), (0xFFFE, 1)]);
        assert_eq!(at("psx"), [(0x8000_0080, 1)]);
        assert_eq!(at("snes"), [(0xFFEA, 7), (0xFFEE, 1)]);
        assert_eq!(at("neogeo"), [(0x64, 1), (0x68, 2), (0x6C, 3)]);
        assert_eq!(at("gameboy"), [(0x40, 1), (0x48, 1), (0x50, 1), (0x58, 1), (0x60, 1)]);
        assert!(at("atari2600").is_empty() && at("apple2").is_empty());
    }
}
