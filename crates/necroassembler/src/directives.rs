//! Directives available on every CPU.

use crate::asm::{Ctx, Value};
use crate::diag::{Result, Span};
use crate::lexer::Tok;
use crate::parse::Operand;

fn want_args(args: &[Operand], min: usize, max: usize, name: &str, span: Span, ctx: &Ctx) -> Result<()> {
    if args.len() < min || args.len() > max {
        let what = if min == max { format!("{}", min) } else { format!("{} to {}", min, max) };
        return Err(ctx.error(span, format!("'.{}' takes {} argument(s), {} given", name, what, args.len())));
    }
    Ok(())
}

fn known(ctx: &Ctx, v: Value, span: Span, what: &str) -> Result<i64> {
    if !v.known && ctx.final_pass {
        return Err(ctx.error(span, format!("{} must be known", what)));
    }
    Ok(v.v)
}

/// A string argument (file names etc).
pub(crate) fn string_arg(ctx: &Ctx, op: &Operand) -> Result<String> {
    op.string()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .ok_or_else(|| ctx.error(op.span, "expected a string in quotes"))
}

/// The bytes of a list of string/number arguments (strings as-is, numbers as one byte each).
pub fn bytes_args(ctx: &mut Ctx, args: &[Operand]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for a in args {
        if let Some(s) = a.string() {
            out.extend_from_slice(s);
        } else {
            let v = ctx.value(a)?;
            out.push(ctx.byte(v, a.span)?);
        }
    }
    Ok(out)
}

pub(crate) fn data(ctx: &mut Ctx, args: &[Operand], size: usize, span: Span, name: &str) -> Result<()> {
    if args.is_empty() {
        return Err(ctx.error(span, format!("'.{}' needs at least one value", name)));
    }
    for a in args {
        if let Some(s) = a.string() {
            for &c in s {
                emit_sized(ctx, c as i64, size);
            }
            continue;
        }
        let v = ctx.value(a)?;
        let bits = size as u32 * 8;
        let (min, max) = if bits >= 64 { (i64::MIN, i64::MAX) } else { (-(1i64 << (bits - 1)), (1i64 << bits) - 1) };
        let v = ctx.check_range(v, min, max, a.span)?;
        emit_sized(ctx, v, size);
    }
    Ok(())
}

/// `.float` and `.double`: IEEE 754 values, written in the CPU's byte order. An argument is a
/// decimal literal (`1.25`, `-0.5`, `1.5e-3`) or an integer expression.
fn float_data(ctx: &mut Ctx, args: &[Operand], size: usize, span: Span, name: &str) -> Result<()> {
    if args.is_empty() {
        return Err(ctx.error(span, format!("'.{}' needs at least one value", name)));
    }
    for a in args {
        let f = match float_literal(a) {
            Some(f) => f,
            None => ctx.value(a)?.v as f64,
        };
        let mut b = if size == 4 { (f as f32).to_bits().to_le_bytes().to_vec() } else { f.to_bits().to_le_bytes().to_vec() };
        if ctx.big_endian {
            b.reverse();
        }
        ctx.emit(&b);
    }
    Ok(())
}

/// The lexer splits `1.25` into `1` and `.25` (and `1.5e-3` further): put the pieces back
/// together when they are written without spaces and make a decimal number.
fn float_literal(op: &Operand) -> Option<f64> {
    let mut text = String::new();
    for (i, t) in op.tokens.iter().enumerate() {
        if i > 0 && t.space_before {
            return None;
        }
        match &t.tok {
            Tok::Punct(p) if *p == "-" || *p == "+" => text.push_str(p),
            Tok::Num(n) => text.push_str(&n.to_string()),
            Tok::Ident(s) => text.push_str(s),
            _ => return None,
        }
    }
    if !text.contains('.') {
        return None;
    }
    text.parse::<f64>().ok()
}

fn emit_sized(ctx: &mut Ctx, v: i64, size: usize) {
    let bytes = v.to_le_bytes();
    let mut b = bytes[..size].to_vec();
    if ctx.big_endian {
        b.reverse();
    }
    ctx.emit(&b);
}

fn fill_value(ctx: &mut Ctx, arg: Option<&Operand>) -> Result<u8> {
    match arg {
        Some(a) => {
            let v = ctx.value(a)?;
            ctx.byte(v, a.span)
        }
        None => Ok(ctx.flags.get("fill").copied().unwrap_or(0) as u8),
    }
}

fn decimal_text(ctx: &mut Ctx, args: &[Operand], width: usize, max: i64, zero: bool) -> Result<()> {
    for a in args {
        let v = ctx.value(a)?;
        let v = ctx.check_range(v, 0, max, a.span)?;
        let s = format!("{:0width$}", v, width = width);
        ctx.emit(s.as_bytes());
        if zero {
            ctx.emit_u8(0);
        }
    }
    Ok(())
}

pub fn core_directive(name: &str, args: &[Operand], span: Span, ctx: &mut Ctx) -> Result<()> {
    match name {
        "org" => {
            want_args(args, 1, 2, name, span, ctx)?;
            let start = ctx.value(&args[0])?;
            let start = known(ctx, start, args[0].span, "the .org address")?;
            let end = match args.get(1) {
                Some(a) => {
                    let v = ctx.value(a)?;
                    Some(known(ctx, v, a.span, "the .org end address")?)
                }
                None => None,
            };
            ctx.set_org(start, end, span)
        }
        "logical" | "phase" => {
            want_args(args, 1, 1, name, span, ctx)?;
            let v = ctx.value(&args[0])?;
            let v = known(ctx, v, args[0].span, "the .logical address")?;
            ctx.begin_logical(v);
            Ok(())
        }
        "endlogical" | "dephase" | "here" => {
            want_args(args, 0, 0, name, span, ctx)?;
            ctx.end_logical(span)
        }
        "db" | "byte" | "defb" | "dc.b" => data(ctx, args, 1, span, name),
        "dw" | "word" | "defw" | "dc.w" => data(ctx, args, 2, span, name),
        "dd" | "dl" | "dword" | "long" | "dc.l" => data(ctx, args, 4, span, name),
        "dq" | "qword" => data(ctx, args, 8, span, name),
        "float" | "single" | "dc.s" => float_data(ctx, args, 4, span, name),
        "double" | "dc.d" => float_data(ctx, args, 8, span, name),
        "ascii" | "text" => {
            let b = bytes_args(ctx, args)?;
            ctx.emit(&b);
            Ok(())
        }
        "asciiz" | "asciz" | "string" => {
            for a in args {
                let b = bytes_args(ctx, std::slice::from_ref(a))?;
                ctx.emit(&b);
                ctx.emit_u8(0);
            }
            Ok(())
        }
        "db_to_ascii" => decimal_text(ctx, args, 3, 255, false),
        "db_to_asciiz" => decimal_text(ctx, args, 3, 255, true),
        "dw_to_ascii" => decimal_text(ctx, args, 5, 65535, false),
        "dw_to_asciiz" => decimal_text(ctx, args, 5, 65535, true),
        "fill" | "ds" | "defs" | "res" | "space" | "blkb" => {
            want_args(args, 1, 2, name, span, ctx)?;
            let n = ctx.value(&args[0])?;
            let n = known(ctx, n, args[0].span, "the size")?;
            if n < 0 {
                return Err(ctx.error(args[0].span, "the size cannot be negative"));
            }
            let v = fill_value(ctx, args.get(1))?;
            ctx.emit(&vec![v; n as usize]);
            Ok(())
        }
        "ram" | "rs" => {
            want_args(args, 1, 1, name, span, ctx)?;
            let n = ctx.value(&args[0])?;
            let n = known(ctx, n, args[0].span, "the size")?;
            if n < 0 {
                return Err(ctx.error(args[0].span, "the size cannot be negative"));
            }
            ctx.skip(n);
            Ok(())
        }
        "align" => {
            want_args(args, 1, 2, name, span, ctx)?;
            let n = ctx.value(&args[0])?;
            let n = known(ctx, n, args[0].span, "the alignment")?;
            if n <= 0 {
                return Err(ctx.error(args[0].span, "the alignment must be positive"));
            }
            let v = fill_value(ctx, args.get(1))?;
            let pad = (n - ctx.cursor().rem_euclid(n)) % n;
            ctx.emit(&vec![v; pad as usize]);
            Ok(())
        }
        "goto" | "pad" | "upto" => {
            want_args(args, 1, 2, name, span, ctx)?;
            let t = ctx.value(&args[0])?;
            let mut target = known(ctx, t, args[0].span, "the address")?;
            if name == "upto" {
                target += ctx.region_start();
            }
            let v = fill_value(ctx, args.get(1))?;
            let gap = target - ctx.cursor();
            if gap < 0 {
                if ctx.final_pass {
                    return Err(ctx.error(span, format!("already past ${:X} (at ${:X})", target, ctx.cursor())));
                }
                return Ok(());
            }
            ctx.emit(&vec![v; gap as usize]);
            Ok(())
        }
        "incbin" => {
            want_args(args, 1, 3, name, span, ctx)?;
            let path = string_arg(ctx, &args[0])?;
            let data = ctx.read_file(&path, args[0].span)?;
            let off = match args.get(1) {
                Some(a) => {
                    let v = ctx.value(a)?;
                    known(ctx, v, a.span, "the offset")? as usize
                }
                None => 0,
            };
            let len = match args.get(2) {
                Some(a) => {
                    let v = ctx.value(a)?;
                    known(ctx, v, a.span, "the length")? as usize
                }
                None => data.len().saturating_sub(off),
            };
            if off + len > data.len() {
                return Err(ctx.error(span, format!("'{}' has only {} bytes", path, data.len())));
            }
            ctx.emit(&data[off..off + len]);
            Ok(())
        }
        "inccsv" | "inccsv_le16" => {
            want_args(args, 1, 1, name, span, ctx)?;
            let path = string_arg(ctx, &args[0])?;
            let data = ctx.read_file(&path, args[0].span)?;
            let text = String::from_utf8_lossy(&data).into_owned();
            for (lineno, line) in text.lines().enumerate() {
                for cell in line.split(',').map(str::trim).filter(|c| !c.is_empty()) {
                    let v = parse_int(cell)
                        .ok_or_else(|| ctx.error(args[0].span, format!("{}:{}: '{}' is not a number", path, lineno + 1, cell)))?;
                    if name == "inccsv" {
                        if !(0..=255).contains(&v) {
                            return Err(ctx.error(args[0].span, format!("{}:{}: {} does not fit in a byte", path, lineno + 1, v)));
                        }
                        ctx.emit_u8(v as u8);
                    } else {
                        if !(0..=65535).contains(&v) {
                            return Err(ctx.error(args[0].span, format!("{}:{}: {} does not fit in 16 bits", path, lineno + 1, v)));
                        }
                        ctx.emit(&(v as u16).to_le_bytes());
                    }
                }
            }
            Ok(())
        }
        "incjson" => {
            want_args(args, 2, 2, name, span, ctx)?;
            let path = string_arg(ctx, &args[0])?;
            let key = string_arg(ctx, &args[1])?;
            let data = ctx.read_file(&path, args[0].span)?;
            let json: serde_json::Value =
                serde_json::from_slice(&data).map_err(|e| ctx.error(args[0].span, format!("{}: {}", path, e)))?;
            let mut node = &json;
            for part in key.split('.') {
                node = node.get(part).ok_or_else(|| ctx.error(args[1].span, format!("{}: no key '{}'", path, part)))?;
            }
            let items = node.as_array().ok_or_else(|| ctx.error(args[1].span, format!("{}: '{}' is not an array", path, key)))?;
            for item in items {
                let v = match item {
                    serde_json::Value::Number(n) => n.as_i64(),
                    serde_json::Value::String(s) => parse_int(s),
                    _ => None,
                };
                match v {
                    Some(v) if (0..=255).contains(&v) => ctx.emit_u8(v as u8),
                    _ => return Err(ctx.error(args[1].span, format!("{}: {} is not a byte value", path, item))),
                }
            }
            Ok(())
        }
        "error" => {
            let msg = args.first().and_then(|a| a.string()).map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_else(|| "error".into());
            Err(ctx.error(span, msg))
        }
        "warning" => {
            let msg = args.first().and_then(|a| a.string()).map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_else(|| "warning".into());
            ctx.warn(span, msg);
            Ok(())
        }
        "assert" => {
            want_args(args, 1, 2, name, span, ctx)?;
            let v = ctx.value(&args[0])?;
            if ctx.final_pass && v.v == 0 {
                let msg = args.get(1).and_then(|a| a.string()).map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_else(|| "assertion failed".into());
                return Err(ctx.error(span, msg));
            }
            Ok(())
        }
        "fillvalue" => {
            want_args(args, 1, 1, name, span, ctx)?;
            let v = ctx.value(&args[0])?;
            let v = ctx.byte(v, args[0].span)?;
            ctx.flags.insert("fill", v as i64);
            Ok(())
        }
        // accepted for compatibility with the old Python version
        "log" => Ok(()),
        // structure offsets: `rsreset`, `name rs.w 1` (canonical `.rs.w name, 1`), `rsset 8`
        "rsreset" | "rsset" => {
            let v = match args.first() {
                Some(a) if name == "rsset" => {
                    let v = ctx.value(a)?;
                    known(ctx, v, a.span, "the offset")?
                }
                _ => 0,
            };
            ctx.flags.insert("rs", v);
            Ok(())
        }
        "rs.b" | "rs.w" | "rs.l" => {
            let unit = match name {
                "rs.b" => 1,
                "rs.w" => 2,
                _ => 4,
            };
            let (label, count) = match args {
                [n, c] if n.ident().is_some() => (n.ident(), c),
                [c] => (None, c),
                _ => return Err(ctx.error(span, format!("'{}' expects a count", name))),
            };
            let n = ctx.value(count)?;
            let n = known(ctx, n, count.span, "the count")?;
            let mut offset = ctx.flags.get("rs").copied().unwrap_or(0);
            if unit > 1 && offset % 2 == 1 {
                offset += 1; // words and longs are aligned, as on the 68000
            }
            if let Some(l) = label {
                ctx.define(l, offset, span, false)?;
            }
            ctx.flags.insert("rs", offset + n * unit);
            Ok(())
        }
        "section" | "export" => {
            ctx.warn(span, format!("'.{}' is ignored: ELF output is not supported yet", name));
            Ok(())
        }
        _ => Err(ctx.error(span, format!("unknown directive '.{}'", name))),
    }
}

/// `.org address[, end]` in a ROM, whose every byte is in the file: fills up to the address, which can't
/// be one already passed.
pub(crate) fn rom_org(ctx: &mut Ctx, args: &[Operand], span: Span) -> Result<()> {
    want_args(args, 1, 2, "org", span, ctx)?;
    ctx.finish_region(span)?;
    let v = ctx.value(&args[0])?;
    let start = known(ctx, v, args[0].span, "the .org address")?;
    if start < ctx.cursor() {
        if ctx.final_pass {
            return Err(ctx.error(span, format!("'.org' cannot go back to ${:X}: the ROM is at ${:X}", start, ctx.cursor())));
        }
        return Ok(());
    }
    let fill = fill_value(ctx, None)?;
    ctx.emit(&vec![fill; (start - ctx.cursor()) as usize]);
    core_directive("org", args, span, ctx)
}

fn parse_int(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("$")) {
        i64::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("%")) {
        i64::from_str_radix(b, 2).ok()
    } else {
        s.parse().ok()
    }?;
    Some(if neg { -v } else { v })
}
