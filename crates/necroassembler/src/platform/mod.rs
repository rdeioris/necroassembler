//! Platforms: a CPU plus hardware symbols, header directives and checksum fix-ups.

use crate::asm::Ctx;
use crate::cpu::Cpu;
use crate::diag::{Result, Span};
use crate::parse::Operand;

pub mod amiga;
pub mod gamecube;
pub mod gameboy;
pub mod gba;
pub mod genesis;
pub mod nes;
pub mod psx;
pub mod sms;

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

    /// Wraps relocatable code into the executable format: one entry per section (just one
    /// when the platform created none), with its relocations.
    fn package(&self, sections: Vec<crate::asm::Section>) -> std::result::Result<Vec<u8>, String> {
        Ok(sections.into_iter().flat_map(|s| s.bytes).collect())
    }
}

pub fn all() -> Vec<&'static dyn Platform> {
    vec![&gameboy::GameBoy, &nes::Nes, &sms::MasterSystem, &genesis::Genesis, &amiga::Amiga, &gba::Gba, &psx::Psx, &gamecube::GameCube]
}

pub fn by_name(name: &str) -> Option<&'static dyn Platform> {
    let n = name.to_ascii_lowercase();
    let n = match n.as_str() {
        "gb" | "dmg" => "gameboy",
        "famicom" => "nes",
        "mastersystem" | "gg" | "gamegear" => "sms",
        "megadrive" | "md" | "megadriv" => "genesis",
        "agb" | "gameboyadvance" => "gba",
        "ps1" | "psone" | "playstation" | "psexe" => "psx",
        "gc" | "ngc" | "gcn" | "dol" | "wii" => "gamecube",
        other => other,
    };
    all().into_iter().find(|p| p.name() == n)
}
