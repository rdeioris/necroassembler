//! Platforms: a CPU plus hardware symbols, header directives and checksum fix-ups.

use crate::asm::Ctx;
use crate::cpu::Cpu;
use crate::diag::{Result, Span};
use crate::parse::Operand;

pub mod amiga;
pub mod apple2;
pub mod atari2600;
pub mod c64;
pub mod dos;
pub mod gamecube;
pub mod gameboy;
pub mod gba;
pub mod genesis;
pub mod neogeo;
pub mod nes;
pub mod psx;
pub mod saturn;
pub mod sms;
pub mod snes;

/// The output file made of a program's sections (see [`Platform::package`]).
pub struct Package {
    pub bytes: Vec<u8>,
    /// See [`crate::asm::Output::image`].
    pub image: Option<Vec<u8>>,
    /// For each section, where its bytes are in the image, or in the file when there is no image; None
    /// when neither holds them (an Amiga bss hunk).
    pub placed: Vec<Option<usize>>,
}

pub trait Platform: Sync {
    fn name(&self) -> &'static str;

    fn description(&self) -> &'static str;

    fn cpu(&self) -> &'static dyn Cpu;

    /// Predefined hardware register names.
    fn symbols(&self) -> &'static [(&'static str, i64)] {
        &[]
    }

    /// Called at the start of every pass.
    fn begin(&self, _ctx: &mut Ctx) {}

    fn directive(&self, _name: &str, _args: &[Operand], _span: Span, _ctx: &mut Ctx) -> Option<Result<()>> {
        None
    }

    /// Whether an instruction may be at the current place (`Err` says why not).
    fn check_instruction(&self, _mnemonic: &str, _ctx: &Ctx) -> std::result::Result<(), String> {
        Ok(())
    }

    /// Whether `.z80 "file"` assembles a file of Z80 code into the target's second CPU's program.
    fn has_z80(&self) -> bool {
        false
    }

    /// The Z80 address a `.z80` file's code runs at, `address` being the directive's own, if given.
    fn z80_start(&self, _address: Option<i64>, _ctx: &Ctx) -> std::result::Result<i64, String> {
        Ok(0)
    }

    /// Whether a `.z80` file's `len` bytes from Z80 address `start` fit.
    fn z80_check(&self, _start: i64, _len: i64) -> std::result::Result<(), String> {
        Ok(())
    }

    /// Called at the end of every pass (headers, checksums). `ctx.bytes` is the whole image.
    fn finish(&self, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    /// True for executables that the system loads at an unknown address. The code is then
    /// assembled from address 0, and `package` receives the offsets of the 32-bit absolute
    /// addresses in it.
    fn relocatable(&self) -> bool {
        false
    }

    /// Makes the output file of a program with sections, or of a relocatable one: one entry per section
    /// (just one when the platform created none), with its relocations.
    fn package(&self, sections: Vec<crate::asm::Section>) -> std::result::Result<Package, String> {
        let mut out = Vec::new();
        let mut placed = Vec::new();
        for s in sections {
            placed.push(Some(out.len()));
            out.extend(s.bytes);
        }
        Ok(Package { bytes: out, image: None, placed })
    }

    /// Whether the output is made of several ROM chips, which `split` takes apart.
    fn splits(&self) -> bool {
        false
    }

    /// The output file as one file per ROM chip: (name, bytes).
    fn split(&self, _bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }
}

pub fn all() -> Vec<&'static dyn Platform> {
    vec![&gameboy::GameBoy, &nes::Nes, &sms::MasterSystem, &snes::Snes, &genesis::Genesis, &neogeo::NeoGeo, &saturn::Saturn, &amiga::Amiga, &gba::Gba, &psx::Psx, &gamecube::GameCube, &dos::Dos, &atari2600::Atari2600, &apple2::Apple2, &c64::C64]
}

pub fn by_name(name: &str) -> Option<&'static dyn Platform> {
    let n = name.to_ascii_lowercase();
    let n = match n.as_str() {
        "gb" | "dmg" => "gameboy",
        "famicom" => "nes",
        "a26" | "vcs" | "2600" => "atari2600",
        "appleii" | "apple2plus" | "apple2+" => "apple2",
        "commodore64" | "c=64" => "c64",
        "sfc" | "superfamicom" | "supernes" | "supernintendo" => "snes",
        "mastersystem" | "gg" | "gamegear" => "sms",
        "megadrive" | "md" | "megadriv" => "genesis",
        "aes" | "mvs" | "ng" | "neo-geo" => "neogeo",
        "agb" | "gameboyadvance" => "gba",
        "ps1" | "psone" | "playstation" | "psexe" => "psx",
        "ss" | "segasaturn" | "sat" => "saturn",
        "com" | "msdos" | "ms-dos" | "dosbox" => "dos",
        "gc" | "ngc" | "gcn" | "dol" | "wii" => "gamecube",
        other => other,
    };
    all().into_iter().find(|p| p.name() == n)
}
