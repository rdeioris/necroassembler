//! `necro`: assemble a file for a CPU or platform.

use std::process::ExitCode;

use necroassembler::source::{NoFs, StdFs};
use necroassembler::{assembler_for, targets};

const USAGE: &str = "usage: necro -t <target> [-o out.bin] [-I dir] [-D NAME=VALUE] [--symbols file] [--listing file] [--split dir] <source.s>
       necro --targets
       necro -t <target> --lines <file>   (assemble every line on its own and print its bytes; for testing)

The output defaults to the source name with a .bin extension.
--split also writes a cartridge's ROMs, one file each, into a directory (neogeo).";

struct Args {
    target: Option<String>,
    output: Option<String>,
    input: Option<String>,
    includes: Vec<String>,
    defines: Vec<(String, i64)>,
    symbols: Option<String>,
    listing: Option<String>,
    split: Option<String>,
    lines: bool,
}

fn parse_value(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix('$')) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut a = Args { target: None, output: None, input: None, includes: vec![], defines: vec![], symbols: None, listing: None, split: None, lines: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut next = |name: &str| it.next().ok_or_else(|| format!("{} needs a value", name));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{}", USAGE);
                return Ok(None);
            }
            "--targets" => {
                for t in targets() {
                    println!("{:<10} {}{}", t.name, t.description, if t.is_platform { "" } else { " [cpu]" });
                }
                return Ok(None);
            }
            "-t" | "--target" => a.target = Some(next(&arg)?),
            "-o" | "--output" => a.output = Some(next(&arg)?),
            "-I" => a.includes.push(next(&arg)?),
            "-D" => {
                let d = next(&arg)?;
                let (k, v) = d.split_once('=').unwrap_or((&d, "1"));
                let v = parse_value(v).ok_or_else(|| format!("-D {}: '{}' is not a number", k, v))?;
                a.defines.push((k.to_string(), v));
            }
            "--symbols" => a.symbols = Some(next(&arg)?),
            "--listing" => a.listing = Some(next(&arg)?),
            "--split" => a.split = Some(next(&arg)?),
            "--lines" => a.lines = true,
            s if s.starts_with('-') => return Err(format!("unknown option {}", s)),
            s => {
                if a.input.replace(s.to_string()).is_some() {
                    return Err("only one source file can be given (use .include for the others)".into());
                }
            }
        }
    }
    Ok(Some(a))
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(a)) => a,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("necro: {}\n{}", e, USAGE);
            return ExitCode::from(2);
        }
    };
    let (Some(target), Some(input)) = (args.target.as_deref(), args.input.as_deref()) else {
        eprintln!("{}", USAGE);
        return ExitCode::from(2);
    };
    let fs = StdFs { include_paths: args.includes.iter().map(Into::into).collect() };
    if args.lines {
        return lines(target, input);
    }
    let Some(mut asm) = assembler_for(target, &fs) else {
        eprintln!("necro: unknown target '{}' (see --targets)", target);
        return ExitCode::from(2);
    };
    asm.defines = args.defines.clone();
    if args.split.is_some() && !asm.platform.is_some_and(|p| p.splits()) {
        eprintln!("necro: --split: '{}' has no ROM files to write", target);
        return ExitCode::from(2);
    }
    match asm.assemble_file(input) {
        Ok(out) => {
            for w in &out.warnings {
                eprintln!("{}", w.render(&out.files));
            }
            let dest = args.output.clone().unwrap_or_else(|| {
                let p = std::path::Path::new(input);
                p.with_extension("bin").to_string_lossy().into_owned()
            });
            if let Err(e) = std::fs::write(&dest, &out.bytes) {
                eprintln!("necro: cannot write {}: {}", dest, e);
                return ExitCode::FAILURE;
            }
            if let Some(dir) = &args.split {
                let files = asm.platform.map(|p| p.split(&out.bytes)).unwrap_or_default();
                let write = || -> std::io::Result<()> {
                    std::fs::create_dir_all(dir)?;
                    files.iter().try_for_each(|(name, data)| std::fs::write(std::path::Path::new(dir).join(name), data))
                };
                if let Err(e) = write() {
                    eprintln!("necro: cannot write into {}: {}", dir, e);
                    return ExitCode::FAILURE;
                }
            }
            if let Some(path) = &args.symbols {
                let text: String = out.symbols.iter().map(|(k, v)| format!("{:08X} {}\n", v, k)).collect();
                if let Err(e) = std::fs::write(path, text) {
                    eprintln!("necro: cannot write {}: {}", path, e);
                    return ExitCode::FAILURE;
                }
            }
            if let Some(path) = &args.listing {
                let mut text = String::new();
                for l in &out.listing {
                    let bytes: Vec<String> = out.listed().get(l.offset..l.offset + l.len).unwrap_or_default().iter().map(|b| format!("{:02X}", b)).collect();
                    let address = match l.cpu {
                        Some(cpu) => format!("{cpu}:{:04X}", l.address),
                        None => format!("{:06X}", l.address),
                    };
                    text.push_str(&format!("{:>6}  {:<24} {}:{}\n", address, bytes.join(" "), out.files[l.span.file as usize], l.span.line));
                }
                if let Err(e) = std::fs::write(path, text) {
                    eprintln!("necro: cannot write {}: {}", path, e);
                    return ExitCode::FAILURE;
                }
            }
            ExitCode::SUCCESS
        }
        Err(f) => {
            eprintln!("{}", f.render());
            ExitCode::FAILURE
        }
    }
}

/// Assembles each non-empty line separately and prints `hex bytes` or `ERR message`.
fn lines(target: &str, input: &str) -> ExitCode {
    let text = match std::fs::read_to_string(input) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("necro: {}: {}", input, e);
            return ExitCode::FAILURE;
        }
    };
    let Some(asm) = assembler_for(target, &NoFs) else {
        eprintln!("necro: unknown target '{}'", target);
        return ExitCode::from(2);
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match asm.assemble_source("<line>", line) {
            Ok(out) => println!("{}", out.bytes.iter().map(|b| format!("{:02x}", b)).collect::<Vec<_>>().join(" ")),
            Err(f) => println!("ERR {}", f.diagnostics.first().map(|d| d.message.clone()).unwrap_or_default()),
        }
    }
    ExitCode::SUCCESS
}
