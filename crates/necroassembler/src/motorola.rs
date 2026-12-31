//! Motorola source format (Devpac, asm68k, vasm `mot` syntax), used by the 68000.
//!
//! Each line is rewritten into the canonical form the rest of the assembler understands:
//!
//! | Motorola                     | canonical                   |
//! |------------------------------|-----------------------------|
//! | `loop` in column 1           | `loop:`                     |
//! | `org $1000`, `even`, ...     | `.org $1000`, `.even`, ...  |
//! | `NAME macro` ... `endm`      | `.macro NAME` ... `.endmacro` |
//! | `ifeq x` / `ifne x` / `ifgt x` | `.if (x) == 0` / `.if (x) != 0` / `.if (x) > 0` |
//! | `ifd x` / `ifnd x` / `endc`  | `.ifdef x` / `.ifndef x` / `.endif` |
//! | `name rs.w 2`                | `.rs.w name, 2`             |
//! | `name set 3`                 | `name .set 3`               |
//! | `move.l d0,d1 copy it`       | `move.l d0,d1`              |
//!
//! `*` comment lines, `'strings'` and `\1` macro parameters are handled by the lexer.

use std::collections::HashSet;

use crate::lexer::{Tok, Token};

/// Directives that may be written without a dot.
const PLAIN: &[&str] = &[
    "org", "include", "incbin", "even", "cnop", "section", "rept", "endr", "end", "xdef", "xref", "public", "opt", "idnt",
    "ttl", "list", "nolist", "page", "spc", "align", "rsreset", "rsset", "if", "ifeq", "ifne", "ifgt", "ifge", "iflt",
    "ifle", "ifd", "ifnd", "else", "elseif", "endif", "endc", "endm", "fail", "incdir", "machine", "mc68000", "output",
    "assert", "inccsv", "incjson", "fillvalue", "code", "data", "bss",
];

/// Other directive names (written with a dot), so that `.name` in column 1 is not taken
/// for a local label.
const DOTTED: &[&str] = &[
    "fill", "ds", "defs", "res", "space", "blkb", "ram", "rs", "goto", "pad", "upto", "db", "byte", "defb", "dc.b", "dw",
    "word", "defw", "dc.w", "dd", "dl", "dword", "long", "dc.l", "dq", "ascii", "text", "asciiz", "asciz", "string",
    "db_to_ascii", "db_to_asciiz", "dw_to_ascii", "dw_to_asciiz", "inccsv_le16", "error", "warning", "log", "export",
    "macro", "endmacro", "repeat", "endrepeat", "define", "undef", "ifdef", "ifndef", "elif", "set", "equ", "tiles", "chr",
    "chr_pattern_table", "ds.b", "ds.w", "ds.l", "dcb.b", "dcb.w", "dcb.l", "rs.b", "rs.w", "rs.l", "srcline",
    "logical", "endlogical", "z80", "prom", "srom", "mrom", "vrom", "crom", "adpcm_a", "adpcm_b",
];

/// Statements without operands: anything after them is a comment.
pub(crate) const NO_OPERANDS: &[&str] = &[
    "NOP", "RTS", "RTE", "RTR", "RESET", "TRAPV", "ILLEGAL", "EVEN", "ENDM", "ENDC", "ENDR", "ENDIF", "ELSE", "RSRESET",
    "END", "ENDMACRO", "ENDREPEAT", "LIST", "NOLIST", "PAGE", "CODE", "DATA", "BSS",
];

fn is_directive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match lower.strip_prefix('.') {
        Some(n) => PLAIN.contains(&n) || DOTTED.contains(&n) || n.starts_with("cartridge"),
        None => PLAIN.contains(&lower.as_str()) || matches!(lower.as_str(), "rs.b" | "rs.w" | "rs.l"),
    }
}

fn is_mnemonic(name: &str, mnemonics: &HashSet<String>) -> bool {
    let upper = name.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    mnemonics.contains(&upper) || mnemonics.contains(base)
}

fn ident(name: &str, like: &Token) -> Token {
    Token { tok: Tok::Ident(name.to_string()), span: like.span, space_before: like.space_before }
}

fn punct(p: &'static str, like: &Token) -> Token {
    Token { tok: Tok::Punct(p), span: like.span, space_before: false }
}

/// After whitespace following a complete value, a comment starts at a value, or at punctuation
/// glued to what follows it (`d0 -111..111`, `d0 (wait)`); `1 + 2` stays an expression.
fn comment_starts(t: &[Token], k: usize) -> bool {
    let prev_ends = t[k - 1].ends_value() || (t[k - 1].is_punct("+") && k >= 2 && t[k - 2].is_punct(")"));
    if !t[k].space_before || !prev_ends {
        return false;
    }
    match t[k].tok {
        Tok::Ident(_) | Tok::Num(_) | Tok::Str(_) => true,
        // `dc.b 1,2  , more`: a comma after the space is a comment when it stands alone
        Tok::Punct(",") => t.get(k + 1).is_none_or(|n| n.space_before),
        Tok::Punct(_) => t.get(k + 1).is_none_or(|n| !n.space_before),
        Tok::Newline => false,
    }
}

/// Rewrites one Motorola-format line (without its newline) into canonical form.
pub fn normalize(line: &[Token], mnemonics: &HashSet<String>) -> Vec<Token> {
    let mut t = line.to_vec();
    if t.is_empty() {
        return t;
    }
    // a label in column 1 needs no colon
    if t[0].span.col == 1 {
        if let Some(name) = t[0].ident() {
            let has_colon = t.get(1).is_some_and(|n| n.is_punct(":"));
            let assigns = t.get(1).is_some_and(|n| {
                n.is_punct("=")
                    || n.ident().is_some_and(|s| {
                        matches!(s.to_ascii_lowercase().as_str(), "equ" | ".equ" | "set" | ".set" | "macro" | ".macro" | "rs.b" | "rs.w" | "rs.l" | "equr" | "reg")
                    })
            });
            // Column 1 holds a label. As a convenience an unindented mnemonic is still an
            // instruction when operands follow it (`move.l d0,d1`) or when it takes none
            // (`rts`), but not when another statement follows (`sub  moveq #1,d0`).
            let instruction = is_mnemonic(name, mnemonics)
                && match t.get(1) {
                    None => NO_OPERANDS.contains(&name.to_ascii_uppercase().as_str()),
                    Some(n) => !n.ident().is_some_and(|w| {
                        let plain_name = matches!(w.to_ascii_lowercase().as_str(), "code" | "data" | "bss");
                        is_mnemonic(w, mnemonics) || (is_directive(w) && !plain_name)
                    }),
                };
            // `.end rts`: a local label named like a directive, as another statement follows
            let dotted_label = name.starts_with('.')
                && t.get(1).and_then(|n| n.ident()).is_some_and(|w| is_mnemonic(w, mnemonics) || (is_directive(w) && !w.starts_with('.') && !matches!(w.to_ascii_lowercase().as_str(), "equ" | "set"))) ;
            if !has_colon && !assigns && (!is_directive(name) || dotted_label) && !instruction {
                let colon = punct(":", &t[0]);
                t.insert(1, colon);
            }
        }
    }
    // the statement after the labels
    let mut h = 0;
    while h + 1 < t.len() && t[h].ident().is_some() && t[h + 1].is_punct(":") {
        h += 2;
    }
    let Some(head) = t.get(h).and_then(|x| x.ident()).map(str::to_string) else { return t };
    let mut ops = h + 1;
    if let Some(word) = t.get(h + 1).and_then(|x| x.ident()).map(|s| s.to_ascii_lowercase()) {
        match word.as_str() {
            "equ" | ".equ" | "equr" | "reg" => ops = h + 2,
            "set" | ".set" => {
                t[h + 1] = ident(".set", &t[h + 1]);
                ops = h + 2;
            }
            "macro" | ".macro" => {
                // NAME macro  ->  .macro NAME
                let name = t[h].clone();
                t[h] = ident(".macro", &name);
                t[h + 1] = Token { space_before: true, ..name };
                ops = h + 2;
            }
            "rs.b" | "rs.w" | "rs.l" => {
                // name rs.w 2  ->  .rs.w name, 2
                let name = t[h].clone();
                t[h] = ident(&format!(".{}", word), &name);
                t[h + 1] = Token { space_before: true, ..name };
                let comma = punct(",", &t[h + 1]);
                t.insert(h + 2, comma);
                ops = h + 3;
            }
            _ => {}
        }
    }
    // comments after the operands
    let upper = head.trim_start_matches('.').to_ascii_uppercase();
    if ops == h + 1 && NO_OPERANDS.contains(&upper.as_str()) {
        t.truncate(h + 1);
    } else if let Some(k) = (ops + 1..t.len()).find(|&k| comment_starts(&t, k)) {
        t.truncate(k);
    }
    if ops != h + 1 {
        return t;
    }
    // directive spellings
    let lower = head.trim_start_matches('.').to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "endm" => Some("endmacro"),
        "endc" => Some("endif"),
        "elseif" => Some("elif"),
        "ifd" => Some("ifdef"),
        "ifnd" => Some("ifndef"),
        "fail" => Some("error"),
        _ => None,
    };
    // code, data_c, bss_f...: a section named after its type
    let (kind, mem) = lower.split_once('_').unwrap_or((lower.as_str(), ""));
    if matches!(kind, "code" | "data" | "bss") && matches!(mem, "" | "c" | "f" | "p") {
        let name = t[h].clone();
        let mut out = t[..h].to_vec();
        out.push(ident(".section", &name));
        out.push(Token { space_before: true, ..ident(&lower, &name) });
        out.push(punct(",", &name));
        out.push(ident(&lower, &name));
        return out;
    }
    if let Some(c) = canonical {
        t[h] = ident(&format!(".{}", c), &t[h]);
    } else if let Some(cmp) = match lower.as_str() {
        "ifeq" => Some("=="),
        "ifne" => Some("!="),
        "ifgt" => Some(">"),
        "ifge" => Some(">="),
        "iflt" => Some("<"),
        "ifle" => Some("<="),
        _ => None,
    } {
        // ifeq x  ->  .if (x) == 0
        let first = t[h].clone();
        let mut out = t[..h].to_vec();
        out.push(ident(".if", &first));
        out.push(Token { space_before: true, ..punct("(", &first) });
        out.extend_from_slice(&t[h + 1..]);
        out.push(punct(")", &first));
        out.push(Token { space_before: true, ..punct(cmp, &first) });
        out.push(Token { tok: Tok::Num(0), span: first.span, space_before: true });
        return out;
    } else if !head.starts_with('.') && is_directive(&head) {
        t[h] = ident(&format!(".{}", head), &t[h]);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::{tokenize, Dialect};

    fn norm(src: &str) -> String {
        let d = Dialect { motorola: true, ..Dialect::default() };
        let toks = tokenize(src, 0, &d).unwrap();
        let line: Vec<Token> = toks.into_iter().filter(|t| t.tok != Tok::Newline).collect();
        let mnemonics: HashSet<String> = ["MOVE", "NOP", "DBRA", "RTS"].iter().map(|s| s.to_string()).collect();
        normalize(&line, &mnemonics)
            .iter()
            .map(|t| match &t.tok {
                Tok::Ident(s) => s.clone(),
                Tok::Num(n) => n.to_string(),
                Tok::Str(s) => format!("{:?}", String::from_utf8_lossy(s)),
                Tok::Punct(p) => p.to_string(),
                Tok::Newline => String::new(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn rewrites() {
        assert_eq!(norm("loop\tdbra d0,loop"), "loop : dbra d0 , loop");
        assert_eq!(norm(".x\tnop"), ".x : nop");
        assert_eq!(norm("\tmove.l d0,d1  copy it"), "move.l d0 , d1");
        assert_eq!(norm("\tmove.l (a0)+,(a1)+ copy"), "move.l ( a0 ) + , ( a1 ) +");
        assert_eq!(norm("\tdc.w 1 + 2, 3"), "dc.w 1 + 2 , 3");
        assert_eq!(norm("\tmove.w d0,d1 -1..1"), "move.w d0 , d1");
        assert_eq!(norm("\tmove.w d0,d1 (copy)"), "move.w d0 , d1");
        assert_eq!(norm("\tmove.w d0,d1 ->d1"), "move.w d0 , d1");
        assert_eq!(norm("\trts  and return"), "rts");
        assert_eq!(norm("\torg $1000"), ".org 4096");
        assert_eq!(norm("org $1000"), ".org 4096");
        assert_eq!(norm(".org $1000"), ".org 4096");
        assert_eq!(norm("PUSH macro"), ".macro PUSH");
        assert_eq!(norm("\tendm"), ".endmacro");
        assert_eq!(norm("\tifeq DEBUG-1"), ".if ( DEBUG - 1 ) == 0");
        assert_eq!(norm("\tendc"), ".endif");
        assert_eq!(norm("x_pos\trs.w 1"), ".rs.w x_pos , 1");
        assert_eq!(norm("count set 3"), "count .set 3");
        assert_eq!(norm("CUSTOM equ $dff000 chips"), "CUSTOM equ 14675968");
        assert_eq!(norm("start: nop"), "start : nop");
        assert_eq!(norm("\tdc.b 'Hello',0"), "dc.b \"Hello\" , 0");
    }
}
