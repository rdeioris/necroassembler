//! Ghoul: a small language for writing games close to the metal, compiled to necroassembler source.

pub mod ast;
pub mod check;
#[doc(hidden)]
pub mod eval;
pub mod hir;
pub mod ir;
#[cfg(test)]
mod ir_tests;
pub mod lexer;
pub mod lower;
pub mod opt;
pub mod parser;
pub mod target;

use necroassembler::source::FileProvider;
use necroassembler::Failure;

/// True if Ghoul compiles for that target.
pub fn supports(target: &str) -> bool {
    target::by_name(target).is_some()
}

/// Parses and checks a program. `defines` are constants given from outside the source.
pub fn check(
    name: &str,
    source: &str,
    target: &str,
    defines: &[(String, i64)],
    fs: &dyn FileProvider,
) -> Result<hir::Program, Failure> {
    let parsed = parser::parse(name, source, fs);
    let Some(target) = target::by_name(target) else {
        let message = format!("Ghoul does not compile for '{target}'");
        let diagnostics = vec![necroassembler::Diagnostic::error(Default::default(), message)];
        return Err(Failure { diagnostics, files: parsed.files });
    };
    check::check(parsed, target, defines).map_err(|(diagnostics, files)| Failure { diagnostics, files })
}
