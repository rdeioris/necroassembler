//! CPU back ends.

use crate::asm::Ctx;
use crate::diag::{Result, Span};
use crate::lexer::Dialect;
use crate::parse::Operand;

pub mod arm;
pub mod i8086;
pub mod mips;
pub mod lr35902;
pub mod m68k;
pub mod mos6502;
pub mod wdc65816;
pub mod ppc;
pub mod sh2;
pub mod spc700;
pub mod z80;

pub trait Cpu: Sync {
    /// Short name used on the command line (`6502`, `z80`, ...).
    fn name(&self) -> &'static str;

    fn description(&self) -> &'static str;

    fn dialect(&self) -> Dialect;

    fn big_endian(&self) -> bool {
        false
    }

    /// Encodes one instruction. `mnemonic` is uppercase.
    fn encode(&self, mnemonic: &str, ops: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()>;

    /// CPU-specific directives. Return `None` if the name is not one of them.
    fn directive(&self, _name: &str, _args: &[Operand], _span: Span, _ctx: &mut Ctx) -> Option<Result<()>> {
        None
    }

    /// Every mnemonic the CPU knows (for editors and documentation).
    fn mnemonics(&self) -> Vec<&'static str>;

    /// Called at the start of every pass (e.g. to reset the instruction set mode).
    fn begin(&self, _ctx: &mut Ctx) {}

    /// Called at the end of every pass, before the platform's `finish` (e.g. to place a
    /// pending literal pool).
    fn finish(&self, _ctx: &mut Ctx, _span: Span) -> Result<()> {
        Ok(())
    }
}

pub fn all() -> Vec<&'static dyn Cpu> {
    vec![&mos6502::Mos6502, &wdc65816::W65816, &lr35902::Lr35902, &z80::Z80, &m68k::M68k, &arm::ARM, &arm::THUMB, &mips::MIPS, &ppc::PPC, &spc700::Spc700, &sh2::Sh2, &i8086::I8086]
}

pub fn by_name(name: &str) -> Option<&'static dyn Cpu> {
    let n = name.to_ascii_lowercase();
    let n = match n.as_str() {
        "mos6502" | "nmos6502" => "6502",
        "65c816" | "w65c816" | "wdc65816" | "65816c" | "snescpu" | "5a22" => "65816",
        "gbz80" | "sm83" | "gb" => "lr35902",
        "m68k" | "68k" | "mc68000" | "m68000" => "68000",
        "armv4t" | "arm7tdmi" | "arm7" | "a32" => "arm",
        "t32" | "thumb1" => "thumb",
        "mips1" | "r3000" | "r3000a" | "mipsel" | "psxcpu" => "mips",
        "powerpc" | "ppc750" | "750cl" | "gekko" | "broadway" => "ppc",
        "sh-2" | "sh" | "superh" | "sh7604" | "saturncpu" | "32x" => "sh2",
        "x86" | "i8086" | "8088" | "i8088" | "x86-16" | "ia16" => "8086",
        other => other,
    };
    all().into_iter().find(|c| c.name() == n)
}

/// Helper: error for an operand combination the instruction does not accept.
pub fn bad_operands(ctx: &Ctx, mnemonic: &str, span: Span) -> crate::diag::Diagnostic {
    ctx.error(span, format!("invalid operands for {}", mnemonic))
}
