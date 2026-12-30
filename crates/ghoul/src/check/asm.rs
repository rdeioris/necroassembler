//! `asm` blocks: finds the program's names in them, and the mistakes the assembler can't see.

use super::*;
use crate::lexer::AsmText;
use necroassembler::lexer::{tokenize, Token};

/// Data directives that need no dot on the 68000.
const PLAIN: &[&str] = &["dc", "ds", "dcb", "even", "cnop", "incbin", "rept", "endr"];

/// 68000 instructions whose last operand is not written.
const READ_ONLY: &[&str] = &["cmp", "cmpa", "cmpi", "cmpm", "tst", "btst", "jmp", "jsr", "pea", "chk", "trap", "stop"];

fn is_register(cpu: Cpu, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match cpu {
        Cpu::Mos6502 => matches!(name.as_str(), "a" | "x" | "y"),
        Cpu::M68000 => {
            matches!(name.as_str(), "sp" | "usp" | "ssp" | "sr" | "ccr" | "pc")
                || matches!(name.as_bytes(), [b'a' | b'd', b'0'..=b'7'])
        }
    }
}

/// The number of a data (0 to 7) or address (8 to 15) register.
fn register_number(t: &Token) -> Option<usize> {
    match t.ident()?.to_ascii_lowercase().as_bytes() {
        [b'd', n @ b'0'..=b'7'] => Some((n - b'0') as usize),
        [b'a', n @ b'0'..=b'7'] => Some((n - b'0') as usize + 8),
        _ => None,
    }
}

impl Checker<'_> {
    pub(super) fn asm_block(&mut self, text: &AsmText) -> Result<usize> {
        let platform = necroassembler::platform::by_name(self.target.name).ok_or_else(silent)?;
        let cpu = platform.cpu();
        let mnemonics: Vec<String> = cpu.mnemonics().iter().map(|m| m.to_ascii_uppercase()).collect();
        let is_mnemonic = |name: &str| mnemonics.iter().any(|m| m.eq_ignore_ascii_case(name));
        let mut tokens = tokenize(&text.text, text.file, &cpu.dialect()).map_err(|mut e| {
            e.span.line += text.line - 1;
            e
        })?;
        for t in &mut tokens {
            t.span.line += text.line - 1;
        }
        let mut names = Vec::new();
        let mut macros: Vec<String> = Vec::new();
        let mut saved = [false; 16];
        for line in tokens.split(|t| t.tok == necroassembler::lexer::Tok::Newline) {
            let mut line = line;
            while let [label, colon, rest @ ..] = line {
                let Some(name) = label.ident().filter(|_| colon.is_punct(":")) else { break };
                if !name.starts_with('.') {
                    return err(label.span, format!("a label in asm is local to it: write '.{name}:'"));
                }
                line = rest;
            }
            let Some(first) = line.first() else { continue };
            let Some(word) = first.ident() else { continue };
            let base = word.split('.').next().unwrap_or_default().to_ascii_lowercase();
            let known = word.starts_with('.')
                || is_mnemonic(&base)
                || is_mnemonic(word)
                || macros.iter().any(|m| m == word)
                || self.target.cpu == Cpu::M68000 && PLAIN.contains(&base.as_str());
            if !known {
                return err(
                    first.span,
                    format!("'{word}' is not an instruction, and a label in asm is written '.{word}:'"),
                );
            }
            if matches!(word.to_ascii_lowercase().as_str(), ".macro" | ".define") {
                macros.extend(line.get(1).and_then(|t| t.ident()).map(str::to_string));
            }
            let operands = &line[1..];
            // text after the operands is a comment on the 68000
            let comment = |i: usize| i > 0 && operands[i].space_before && operands[i - 1].ends_value();
            let end = match self.target.cpu {
                Cpu::M68000 => (0..operands.len()).find(|i| operands[*i].ident().is_some() && comment(*i)),
                Cpu::Mos6502 => None,
            };
            let operands = &operands[..end.unwrap_or(operands.len())];
            for t in operands {
                if let Some(name) = t.ident() {
                    let name = name.split('.').next().unwrap_or_default();
                    if let Some(found) = self.asm_name(name, t.span, is_mnemonic(name))? {
                        names.push((Span { len: name.len() as u32, ..t.span }, found));
                    }
                }
            }
            if self.target.cpu == Cpu::M68000 && self.body.is_some() {
                check_registers(&base, operands, &mut saved)?;
            }
        }
        self.asms.push(Asm { text: text.clone(), names });
        Ok(self.asms.len() - 1)
    }

    /// What a name in an operand stands for, if it is the program's.
    fn asm_name(&mut self, name: &str, span: Span, is_mnemonic: bool) -> Result<Option<AsmName>> {
        if name.is_empty() {
            return Ok(None);
        }
        let local = self.body.as_ref().and_then(|b| b.scope.iter().rev().find(|(n, _)| n == name).cloned());
        let global = self.names.get(name).copied();
        if local.is_none() && global.is_none() {
            return Ok(None);
        }
        let what = if is_register(self.target.cpu, name) {
            Some("a register")
        } else if is_mnemonic {
            Some("an instruction")
        } else if self.target.register(name).is_some() {
            Some("the assembler's own name for a register")
        } else {
            None
        };
        if let Some(what) = what {
            // `a` in `LDA (p),y` is no use of a variable `a`, but nobody could tell
            return err(span, format!("in asm '{name}' is {what}, so the program's '{name}' needs another name"));
        }
        if let Some((_, local)) = local {
            let i = local.ok_or_else(silent)?;
            let b = self.body.as_mut().unwrap();
            if let (Cpu::Mos6502, Some(pin)) = (self.target.cpu, &b.locals[i].pin) {
                let pin = pin.to_ascii_uppercase();
                return err(span, format!("'{name}' is in {pin} and not in memory: write {pin} here"));
            }
            b.locals[i].in_asm = true;
            b.assigned[i] = true;
            b.in_asm.push((i, span));
            return Ok(Some(AsmName::Local(i)));
        }
        let value = match global.unwrap().0 {
            Global::Define(n) => Value::Num(n),
            Global::Var(i) => Value::Address(Symbol::Var(i), 0),
            Global::Const(i) => match self.constant(i)? {
                Constant::Scalar(n, ..) => Value::Num(n),
                Constant::Address(v, _) => v,
                Constant::Data(d) => Value::Address(Symbol::Data(d), 0),
            },
            Global::Struct(_) => return err(span, format!("'{name}' is a type")),
            Global::Func(i) => {
                if name == "main" {
                    return err(span, "'main' can't be called");
                }
                self.names_function(i);
                Value::Address(Symbol::Func(i), 0)
            }
        };
        Ok(Some(AsmName::Value(value)))
    }
}

/// Finds writes to 68000 registers that the code around the block relies on, d2-d7 and a2-a6. One that
/// the block stored in memory before may be written.
fn check_registers(base: &str, operands: &[Token], saved: &mut [bool; 16]) -> Result<()> {
    let mut parts: Vec<&[Token]> = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for (i, t) in operands.iter().enumerate() {
        match () {
            _ if t.is_punct("(") => depth += 1,
            _ if t.is_punct(")") => depth -= 1,
            _ if t.is_punct(",") && depth == 0 => {
                parts.push(&operands[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&operands[from..]);
    let mut written: Vec<(usize, Span)> = Vec::new();
    for part in &parts {
        // (an)+ and -(an)
        let register = match part {
            [open, r, close, plus] if open.is_punct("(") && close.is_punct(")") && plus.is_punct("+") => Some(r),
            [minus, open, r, close] if minus.is_punct("-") && open.is_punct("(") && close.is_punct(")") => Some(r),
            _ => None,
        };
        written.extend(register.and_then(|r| Some((register_number(r)?, r.span))));
    }
    let last = *parts.last().unwrap();
    let is_list = |part: &[Token]| part.first().is_some_and(|t| register_number(t).is_some());
    match base {
        "movem" if parts.len() == 2 && is_list(parts[0]) => registers(parts[0]).iter().for_each(|r| saved[r.0] = true),
        "movem" => written.extend(registers(last)),
        "exg" => parts.iter().for_each(|p| written.extend(registers(p))),
        "link" | "unlk" => written.extend(registers(parts[0])),
        _ if base.starts_with("db") => written.extend(registers(parts[0])),
        _ if READ_ONLY.contains(&base) => {}
        _ => match last {
            [r] => written.extend(register_number(r).map(|n| (n, r.span))),
            _ => {
                if let ("move", [r]) = (base, parts[0]) {
                    register_number(r).into_iter().for_each(|n| saved[n] = true);
                }
            }
        },
    }
    for (n, span) in written {
        if matches!(n, 2..=7 | 10..=14) && !saved[n] {
            let name = format!("{}{}", if n < 8 { 'd' } else { 'a' }, n % 8);
            return err(
                span,
                format!("{name} may be in use around this asm block: save it first, or use d0, d1, a0 or a1"),
            );
        }
    }
    Ok(())
}

/// The registers of a list such as `d2-d4/a2`.
fn registers(list: &[Token]) -> Vec<(usize, Span)> {
    let mut out: Vec<(usize, Span)> = Vec::new();
    for (i, t) in list.iter().enumerate() {
        let Some(n) = register_number(t) else { continue };
        let first = if i > 0 && list[i - 1].is_punct("-") { out.last().map_or(n, |r| r.0 + 1) } else { n };
        out.extend((first..=n).map(|n| (n, t.span)));
    }
    out
}
