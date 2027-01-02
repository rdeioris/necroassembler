//! Writes the assembly: one layout for every CPU, the program's names, and where each line comes from.

use crate::hir::*;
use crate::target::{Access, Cpu};
use necroassembler::lexer::tokenize;
use necroassembler::platform::{self, Platform};
use necroassembler::Span;
use std::collections::HashSet;

/// Words that Motorola syntax reads as directives without a dot.
const PLAIN: &[&str] = &[
    "org",
    "include",
    "incbin",
    "even",
    "cnop",
    "section",
    "rept",
    "endr",
    "end",
    "xdef",
    "xref",
    "public",
    "opt",
    "idnt",
    "ttl",
    "list",
    "nolist",
    "page",
    "spc",
    "align",
    "rsreset",
    "rsset",
    "if",
    "ifeq",
    "ifne",
    "ifgt",
    "ifge",
    "iflt",
    "ifle",
    "ifd",
    "ifnd",
    "else",
    "elseif",
    "endif",
    "endc",
    "endm",
    "fail",
    "incdir",
    "machine",
    "mc68000",
    "output",
    "assert",
    "inccsv",
    "incjson",
    "fillvalue",
    "code",
    "data",
    "bss",
    "equ",
    "set",
    "macro",
    "equr",
    "reg",
    "narg",
];

pub struct Emitter<'a> {
    pub p: &'a Program,
    platform: &'static dyn Platform,
    out: String,
    /// In lower case, as registers and instructions can be written in both.
    taken: HashSet<String>,
    vars: Vec<String>,
    data: Vec<String>,
    funcs: Vec<String>,
    /// The line being compiled.
    origin: Option<(u32, u32)>,
    /// The last line shown as a comment.
    shown: Option<(u32, u32)>,
    /// The local labels of the function being written.
    labels: HashSet<String>,
    /// The names of the compiler's own routines.
    runtime: Vec<(&'static str, String)>,
}

impl<'a> Emitter<'a> {
    pub fn new(p: &'a Program) -> Emitter<'a> {
        let platform = platform::by_name(p.target.name).expect("every target is one of the assembler's");
        let mut taken: HashSet<String> = PLAIN.iter().map(|w| w.to_string()).collect();
        taken.extend(platform.symbols().iter().map(|s| s.0.to_ascii_lowercase()));
        taken.extend(platform.cpu().mnemonics().iter().map(|m| m.to_ascii_lowercase()));
        match p.target.cpu {
            Cpu::M68000 => {
                taken.extend((0..8).flat_map(|n| [format!("d{n}"), format!("a{n}")]));
                taken.extend(["sp", "usp", "ssp", "sr", "ccr", "pc"].map(str::to_string));
            }
            Cpu::Mos6502 => taken.extend(["a", "x", "y"].map(str::to_string)),
            // `a:`, `f:` and `z:` choose how an address is written
            Cpu::W65816 => taken.extend(["a", "x", "y", "s", "f", "z"].map(str::to_string)),
            Cpu::Mips => {}
            Cpu::Sm83 => taken.extend(
                ["a", "b", "c", "d", "e", "h", "l", "af", "bc", "de", "hl", "sp", "hli", "hld", "z", "nz", "nc"]
                    .map(str::to_string),
            ),
        }
        let mut e = Emitter {
            p,
            platform,
            out: String::new(),
            taken,
            vars: Vec::new(),
            data: Vec::new(),
            funcs: Vec::new(),
            origin: None,
            shown: None,
            labels: HashSet::new(),
            runtime: Vec::new(),
        };
        // names that need no change come first, so that nothing takes them
        let all: Vec<&String> = p
            .vars
            .iter()
            .map(|v| &v.name)
            .chain(p.data.iter().map(|d| &d.name))
            .chain(p.funcs.iter().map(|f| &f.name))
            .collect();
        let reserved = e.taken.clone();
        let mut names: Vec<Option<String>> = Vec::new();
        for n in &all {
            let free = !reserved.contains(&n.to_ascii_lowercase());
            names.push(free.then(|| n.to_string()));
            if free {
                e.taken.insert(n.to_ascii_lowercase());
            }
        }
        let names: Vec<String> = all.iter().zip(names).map(|(n, done)| done.unwrap_or_else(|| e.unique(n))).collect();
        let (vars, rest) = names.split_at(p.vars.len());
        let (data, funcs) = rest.split_at(p.data.len());
        (e.vars, e.data, e.funcs) = (vars.to_vec(), data.to_vec(), funcs.to_vec());
        e
    }

    pub fn finish(self) -> String {
        self.out
    }

    /// A name nothing else has, for the compiler's own use too.
    pub fn unique(&mut self, name: &str) -> String {
        let mut name = name.to_string();
        while !self.taken.insert(name.to_ascii_lowercase()) {
            name.push('_');
        }
        name
    }

    /// The name of one of the compiler's own routines.
    pub fn runtime(&mut self, name: &'static str) -> String {
        if let Some(r) = self.runtime.iter().find(|r| r.0 == name) {
            return r.1.clone();
        }
        let given = self.unique(name);
        self.runtime.push((name, given.clone()));
        given
    }

    pub fn symbol(&self, s: Symbol, offset: i64) -> String {
        let name = match s {
            Symbol::Var(i) => &self.vars[i],
            Symbol::Data(i) => &self.data[i],
            Symbol::Func(i) => &self.funcs[i],
        };
        if offset == 0 {
            name.clone()
        } else {
            format!("{name}{offset:+}")
        }
    }

    /// An address, by the name of the machine's register there if there is one.
    pub fn fixed(&self, address: i64) -> String {
        self.fixed_for(address, None)
    }

    /// The same where one address has a register to read and another to write.
    pub fn fixed_for(&self, address: i64, access: Option<Access>) -> String {
        let fits = |a: Access| a == Access::Both || access.is_none_or(|b| a == b);
        for (name, value) in self.platform.symbols() {
            if self.p.target.register(name).is_some_and(|r| r.1.address == address && fits(r.1.access)) {
                return if *value == address { name.to_string() } else { format!("CUSTOM+{name}") };
            }
        }
        match self.p.target.cpu {
            Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83 if address >= 0x100 => format!("${address:04X}"),
            _ => self.hex(address, 1),
        }
    }

    /// A hexadecimal number of at least `digits` digits, as the assembler writes it.
    pub fn hex(&self, n: i64, digits: usize) -> String {
        match self.p.target.cpu {
            Cpu::Mips => format!("0x{n:0digits$X}"),
            _ => format!("${n:0digits$X}"),
        }
    }

    // --- lines ----------------------------------------------------------------------------------

    pub fn line(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push('\n');
    }

    pub fn ins(&mut self, word: &str, operands: &str) {
        let text = format!("        {word:<7} {operands}");
        self.line(text.trim_end());
    }

    pub fn label(&mut self, name: &str) {
        self.line(&format!("{name}:"));
    }

    pub fn comment(&mut self, text: &str) {
        self.line(&format!("{} {text}", self.p.target.cpu.comment()));
    }

    /// Starts something that no line of the program gives.
    pub fn section(&mut self, title: &str) {
        self.own();
        self.line("");
        self.comment(title);
    }

    /// What follows comes from this line, which is shown when it is a new one.
    pub fn at(&mut self, span: Span) {
        self.map(span.file, span.line);
        if self.shown != Some((span.file, span.line)) {
            self.shown = Some((span.file, span.line));
            let text = self.p.texts[span.file as usize].lines().nth(span.line as usize - 1).unwrap_or_default();
            let text = text.trim().to_string();
            self.comment(&text);
        }
    }

    fn map(&mut self, file: u32, line: u32) {
        if self.origin != Some((file, line)) {
            self.origin = Some((file, line));
            let name = self.p.files[file as usize].replace('\\', "\\\\").replace('"', "\\\"");
            self.ins(".srcline", &format!("\"{name}\", {line}"));
        }
    }

    /// What follows is the compiler's own.
    pub fn own(&mut self) {
        if self.origin.take().is_some() {
            self.ins(".srcline", "");
        }
        self.shown = None;
    }

    /// Starts a function: its local labels are its own.
    pub fn function(&mut self, func: usize) {
        self.labels.clear();
        self.own();
        self.line("");
        self.label(&self.funcs[func].clone());
    }

    // --- asm blocks -----------------------------------------------------------------------------

    /// Copies an `asm` block, its names replaced by what they stand for.
    pub fn asm(&mut self, block: usize, local: &dyn Fn(usize) -> String) {
        let p = self.p;
        let asm = &p.asms[block];
        let dialect = self.platform.cpu().dialect();
        let tokens = tokenize(&asm.text.text, asm.text.file, &dialect).expect("the checker has read this block");
        // labels, which another block of the function may have too
        let mut labels: Vec<(String, String)> = Vec::new();
        for pair in tokens.windows(2) {
            let Some(name) = pair[0].ident().filter(|n| n.starts_with('.') && pair[1].is_punct(":")) else { continue };
            if labels.iter().any(|l| l.0 == name) {
                continue;
            }
            // `.L1` and so on are the compiler's
            let digits = name.strip_prefix(".L").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
            let mut new = if digits { format!("{name}_") } else { name.to_string() };
            while !self.labels.insert(new.clone()) {
                new.push('_');
            }
            labels.push((name.to_string(), new));
        }
        // what to put where: line, column and length, all in the block's own text
        let mut changes: Vec<(u32, u32, u32, String)> = Vec::new();
        for (span, name) in &asm.names {
            let text = match name {
                AsmName::Local(l) => local(*l),
                AsmName::Value(Value::Num(n)) if *n >= 1024 => self.hex(*n, 1),
                AsmName::Value(Value::Num(n)) => n.to_string(),
                AsmName::Value(Value::Address(s, offset)) => self.symbol(*s, *offset),
                AsmName::Value(_) => unreachable!("only numbers and addresses have names in asm"),
            };
            changes.push((span.line - asm.text.line, span.col, span.len, text));
        }
        for t in &tokens {
            let Some(name) = t.ident() else { continue };
            if let Some((_, new)) = labels.iter().find(|l| l.0 == name && l.0 != l.1) {
                changes.push((t.span.line - 1, t.span.col, name.len() as u32, new.clone()));
            }
        }
        changes.sort();
        for (i, line) in asm.text.text.lines().enumerate() {
            let mut text = String::new();
            let mut from = 0;
            for (_, col, len, new) in changes.iter().filter(|c| c.0 == i as u32) {
                let at = *col as usize - 1;
                text.push_str(&line[from..at]);
                if new.starts_with('-') && text.ends_with(['-', '+']) {
                    text.push(' ');
                }
                text.push_str(new);
                from = at + *len as usize;
            }
            text.push_str(&line[from.min(line.len())..]);
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            self.map(asm.text.file, asm.text.line + i as u32);
            let starts_label = labels.iter().any(|l| text.starts_with(&format!("{}:", l.1)));
            self.line(&format!("{}{text}", if starts_label { "" } else { "        " }));
        }
    }

    // --- data -----------------------------------------------------------------------------------

    /// Writes constant data under its name.
    pub fn data(&mut self, d: &Data, name: &str) {
        let p = self.p;
        self.at(d.span);
        if d.at.is_none() {
            // all of it, as copies go four bytes at a time
            self.align(p.target.cpu.align());
        }
        self.label(name);
        self.value(&d.ty, &d.value);
        if let Value::Asm(_) = d.value {
            self.map(d.span.file, d.span.line);
            let size = p.size(&d.ty);
            let message = format!("this asm block does not give the {size} bytes of '{}'", d.name);
            // no spaces: an operand of Motorola syntax ends at the first
            self.ins(".assert", &format!("*-{name}=={size},\"{message}\""));
        }
    }

    /// Goes on at a multiple of what a type needs.
    pub fn align(&mut self, to: u32) {
        match self.p.target.cpu {
            // code after data must start at an even address too
            Cpu::M68000 => self.ins("even", ""),
            Cpu::Mips if to > 1 => self.ins(".balign", &to.to_string()),
            _ => {}
        }
    }

    pub fn value(&mut self, ty: &Ty, v: &Value) {
        let mut line: Vec<String> = Vec::new();
        let mut width = 0;
        self.items(ty, v, &mut line, &mut width);
        self.items_done(&mut line, width);
    }

    fn items(&mut self, ty: &Ty, v: &Value, line: &mut Vec<String>, width: &mut u32) {
        let p = self.p;
        match (ty, v) {
            (_, Value::Asm(a)) => {
                self.items_done(line, *width);
                self.asm(*a, &|_| unreachable!("data has no locals"));
            }
            (Ty::Array(item, _), Value::List(items)) => items.iter().for_each(|v| self.items(item, v, line, width)),
            (Ty::Struct(s), Value::List(items)) => {
                let s = &p.structs[*s];
                let mut at = 0;
                for (f, v) in s.fields.iter().zip(items) {
                    (at..f.offset).for_each(|_| self.item(1, "0".into(), line, width));
                    self.items(&f.ty, v, line, width);
                    at = f.offset + p.size(&f.ty);
                }
                (at..s.size).for_each(|_| self.item(1, "0".into(), line, width));
            }
            (_, Value::Address(s, offset)) => {
                let text = self.symbol(*s, *offset);
                self.item(p.size(ty), text, line, width);
            }
            (_, Value::Num(n)) => {
                let size = p.size(ty);
                let text = match (ty, *n) {
                    (Ty::Bool | Ty::Int { signed: true, .. }, n) => n.to_string(),
                    (_, n) => self.hex(n, 2 * size as usize),
                };
                self.item(size, text, line, width);
            }
            (_, Value::List(_)) => unreachable!("a list where a number goes"),
        }
    }

    fn item(&mut self, size: u32, text: String, line: &mut Vec<String>, width: &mut u32) {
        let most = if size == 1 { 16 } else { 8 };
        if *width != size || line.len() == most {
            self.items_done(line, *width);
            *width = size;
        }
        line.push(text);
    }

    fn items_done(&mut self, line: &mut Vec<String>, width: u32) {
        if line.is_empty() {
            return;
        }
        let word = match (self.p.target.cpu, width) {
            (Cpu::M68000, 1) => "dc.b",
            (Cpu::M68000, 2) => "dc.w",
            (Cpu::M68000, _) => "dc.l",
            (Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83, 1) => ".db",
            (Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83, 2) => ".dw",
            (Cpu::Mos6502 | Cpu::W65816 | Cpu::Sm83, _) => ".dd",
            (Cpu::Mips, 1) => ".byte",
            (Cpu::Mips, 2) => ".half",
            (Cpu::Mips, _) => ".word",
        };
        self.ins(word, &line.join(", "));
        line.clear();
    }

    /// The `cartridge` block's directives.
    pub fn cartridge(&mut self) {
        self.ins(".cartridge", "");
        self.cartridge_fields();
    }

    /// The header's fields that are directives of their own.
    pub fn cartridge_fields(&mut self) {
        let p = self.p;
        for (name, setting) in &p.cartridge {
            let value = match setting {
                Setting::Func(_) => continue,
                Setting::Num(n) => n.to_string(),
                Setting::Text(t) => format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"")),
            };
            self.ins(&format!(".cartridge_{name}"), &value);
        }
    }
}
