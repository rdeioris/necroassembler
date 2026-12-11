//! The Amiga's side of the playground, in plain Rust (no `wasm_bindgen`, so the tests reach it
//! natively): the stand-in Kickstart built around a program, and the listing's addresses as the
//! 68000 sees them.

use necro_vm::amiga::hunks::Hunks;
use necroassembler::source::MemoryFs;

/// tests/emulator/support/amiga_boot.s: the project's stand-in for Kickstart (no Kickstart is
/// shipped), which loads the hunks of the program.exe it includes and jumps to the first.
const SRC: &str = include_str!("../../../tests/emulator/support/amiga_boot.s");

/// The stand-in Kickstart, tests/emulator/support/amiga_boot.s (include_str!), assembled for the
/// 68000 with `exe` as its program.exe: 256 KB.
pub fn amiga_rom(exe: &[u8]) -> Result<Vec<u8>, String> {
    let mut fs = MemoryFs::new();
    fs.insert("program.exe".to_string(), exe.to_vec());
    let asm = necroassembler::assembler_for("68000", &fs).ok_or("no 68000 assembler")?;
    match asm.assemble_source("amiga_boot.s", SRC) {
        Ok(o) => Ok(o.bytes),
        Err(f) => Err(format!(
            "the stand-in Kickstart does not assemble:\n{}",
            f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n")
        )),
    }
}

/// The address the CPU sees for each listing entry (its section and its address in it): for
/// "amiga", the hunk's load address added (None outside the hunks, e.g. BSS past the file);
/// for "psx" and "genesis", the address unchanged.
pub fn runtime_addresses(target: &str, exe: &[u8], entries: &[(usize, u32)]) -> Result<Vec<Option<u32>>, String> {
    match target {
        "amiga" => {
            let hunks = Hunks::parse(exe)?;
            Ok(entries.iter().map(|&(section, address)| hunks.runtime(section, address)).collect())
        }
        "psx" | "genesis" => Ok(entries.iter().map(|&(_, address)| Some(address)).collect()),
        _ => Err(format!("the debugger knows psx, genesis and amiga, not '{target}'")),
    }
}
