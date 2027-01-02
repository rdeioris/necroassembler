//! Ghoul: a small language for writing games close to the metal, compiled to necroassembler source.

pub mod ast;
mod backend;
pub mod check;
mod emit;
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

fn unsupported(target: &str) -> String {
    let names: Vec<&str> = target::TARGETS.iter().map(|t| t.name).collect();
    format!("Ghoul does not compile for '{target}': it does for {}", names.join(", "))
}

/// Parses and checks a program. `defines` are constants given from outside the source.
pub fn check(
    name: &str,
    source: &str,
    target: &str,
    defines: &[(String, i64)],
    fs: &dyn FileProvider,
) -> Result<hir::Program, Failure> {
    let known = target::by_name(target);
    let parsed = parser::parse(name, source, known.map_or(';', |t| t.cpu.comment()), fs);
    let Some(target) = known else {
        let diagnostics = vec![necroassembler::Diagnostic::error(Default::default(), unsupported(target))];
        return Err(Failure { diagnostics, files: parsed.files });
    };
    check::check(parsed, target, defines).map_err(|(diagnostics, files)| Failure { diagnostics, files })
}

/// What compiling a program gives.
#[derive(Debug)]
pub struct Compiled {
    /// Source for the assembler, with `.srcline` telling where each part comes from.
    pub asm: String,
    pub warnings: Vec<necroassembler::Diagnostic>,
    /// The Ghoul files, indexed by `Span::file`.
    pub files: Vec<String>,
}

/// Compiles a program to necroassembler source. `defines` are constants given from outside the source.
pub fn compile(
    name: &str,
    source: &str,
    target: &str,
    defines: &[(String, i64)],
    fs: &dyn FileProvider,
) -> Result<Compiled, Failure> {
    let p = check(name, source, target, defines, fs)?;
    let mut e = emit::Emitter::new(&p);
    let code = (0..p.funcs.len()).map(|i| {
        p.funcs[i].used.then(|| {
            let mut f = lower::lower(&p, i);
            opt::optimise(&mut f, &p);
            f
        })
    });
    let done = match p.target.cpu {
        target::Cpu::M68000 => backend::m68k::program(&p, &code.collect::<Vec<_>>(), &mut e),
        target::Cpu::Mos6502 => backend::mos6502::program(&p, &code.collect::<Vec<_>>(), &mut e),
        target::Cpu::Mips => backend::mips::program(&p, &code.collect::<Vec<_>>(), &mut e),
        target::Cpu::Sm83 => backend::sm83::program(&p, &code.collect::<Vec<_>>(), &mut e),
        target::Cpu::W65816 => backend::w65816::program(&p, &code.collect::<Vec<_>>(), &mut e),
    };
    match done {
        Ok(()) => Ok(Compiled { asm: e.finish(), warnings: p.warnings.clone(), files: p.files.clone() }),
        Err(diagnostics) => Err(Failure { diagnostics, files: p.files.clone() }),
    }
}
