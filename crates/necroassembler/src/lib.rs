//! necroassembler: assemblers for old CPUs and consoles.
//!
//! ```
//! use necroassembler::{assemble_str, source::NoFs};
//! let out = assemble_str("LDA #$11\nSTA $1111", "6502", &NoFs).unwrap();
//! assert_eq!(out.bytes, [0xA9, 0x11, 0x8D, 0x11, 0x11]);
//! ```

pub mod adpcm;
pub mod asm;
pub mod cpu;
pub mod diag;
mod directives;
pub mod expr;
pub mod image;
pub mod lexer;
mod motorola;
pub mod parse;
pub mod platform;
pub mod source;

pub use asm::{Assembler, Ctx, Failure, ListingEntry, Output, Value};
pub use diag::{Diagnostic, Severity, Span};

use source::FileProvider;

/// A CPU or platform name accepted by [`assemble_str`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: &'static str,
    pub description: &'static str,
    pub is_platform: bool,
}

/// Every CPU and platform name.
pub fn targets() -> Vec<Target> {
    let mut v: Vec<Target> =
        cpu::all().iter().map(|c| Target { name: c.name(), description: c.description(), is_platform: false }).collect();
    v.extend(platform::all().iter().map(|p| Target { name: p.name(), description: p.description(), is_platform: true }));
    v
}

/// Builds an assembler for a CPU or platform name.
pub fn assembler_for<'a>(target: &str, fs: &'a dyn FileProvider) -> Option<Assembler<'a>> {
    if let Some(p) = platform::by_name(target) {
        return Some(Assembler::for_platform(p, fs));
    }
    cpu::by_name(target).map(|c| Assembler::new(c, fs))
}

/// Assembles `source` for `target` (a CPU such as `z80` or a platform such as `gameboy`).
pub fn assemble_str(source: &str, target: &str, fs: &dyn FileProvider) -> Result<Output, Failure> {
    match assembler_for(target, fs) {
        Some(a) => a.assemble_source("<input>", source),
        None => Err(Failure {
            diagnostics: vec![Diagnostic::error(Span::default(), format!("unknown target '{}'", target))],
            files: vec![],
        }),
    }
}
