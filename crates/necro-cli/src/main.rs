//! `necro`: assemble a file for a CPU or platform.

use std::process::ExitCode;

use necroassembler::source::{NoFs, StdFs};
use necroassembler::{assembler_for, targets};

const USAGE: &str = "usage: necro -t <target> [-o out.bin] [-I dir] [-D NAME=VALUE] [--symbols file] [--listing file] [--split dir] <source.s>
       necro -t <target> [--asm out.s] [the same options] <game.ghoul>   (compile a Ghoul program)
       necro --targets
       necro -t <target> --lines <file>   (assemble every line on its own and print its bytes; for testing)

The output defaults to the source name with a .bin extension.
--asm also writes the assembly that a Ghoul program is compiled to.
--split also writes a cartridge's ROMs, one file each, into a directory (neogeo).";

struct Args {
    target: Option<String>,
    output: Option<String>,
    input: Option<String>,
    includes: Vec<String>,
    defines: Vec<(String, i64)>,
    symbols: Option<String>,
    listing: Option<String>,
    asm: Option<String>,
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
    let mut a = Args { target: None, output: None, input: None, includes: vec![], defines: vec![], symbols: None, listing: None, asm: None, split: None, lines: false };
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
            "--asm" => a.asm = Some(next(&arg)?),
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
    let ghoul = std::path::Path::new(input).extension().is_some_and(|e| e.eq_ignore_ascii_case("ghoul"));
    if args.asm.is_some() && !ghoul {
        eprintln!("necro: --asm is for .ghoul programs, and '{}' is assembly already", input);
        return ExitCode::from(2);
    }
    if args.split.is_some() && !asm.platform.is_some_and(|p| p.splits()) {
        eprintln!("necro: --split: '{}' has no ROM files to write", target);
        return ExitCode::from(2);
    }
    let result = if ghoul {
        let Some(text) = compile(&args, target, input, &fs) else { return ExitCode::FAILURE };
        let name = args.asm.clone().unwrap_or_else(|| GENERATED.to_string());
        asm.assemble_source(&name, &text).inspect_err(|f| report_bug(f, &text))
    } else {
        asm.defines = args.defines.clone();
        asm.assemble_file(input)
    };
    match result {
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
                    text.push_str(&format!("{:>6}  {:<24} {}:{}", address, bytes.join(" "), out.files[l.span.file as usize], l.span.line));
                    if let Some(o) = l.origin {
                        text.push_str(&format!(" <- {}:{}", out.files[o.file as usize], o.line));
                    }
                    text.push('\n');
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

/// The name of the assembly made from a Ghoul program that --asm doesn't write.
const GENERATED: &str = "<generated assembly>";

/// Compiles a Ghoul program to assembly, and writes that if --asm asks for it. None after an error.
fn compile(args: &Args, target: &str, input: &str, fs: &StdFs) -> Option<String> {
    let source = match std::fs::read_to_string(input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("necro: {}: {}", input, e);
            return None;
        }
    };
    let out = match ghoul::compile(input, &source, target, &args.defines, fs) {
        Ok(out) => out,
        Err(f) => {
            // one about no line is about the target
            for d in &f.diagnostics {
                if d.span.line == 0 { eprintln!("necro: {}", d.message) } else { eprintln!("{}", d.render(&f.files)) }
            }
            return None;
        }
    };
    for w in &out.warnings {
        eprintln!("{}", w.render(&out.files));
    }
    if let Some(path) = &args.asm {
        if let Err(e) = std::fs::write(path, &out.asm) {
            eprintln!("necro: cannot write {}: {}", path, e);
            return None;
        }
    }
    Some(out.asm)
}

/// An error in assembly that no line of the program gave is the compiler's own mistake.
fn report_bug(f: &necroassembler::Failure, text: &str) {
    // the generated assembly is the first file
    for d in f.diagnostics.iter().filter(|d| d.span.file == 0) {
        eprintln!("necro: this is a bug in the Ghoul compiler, not in the program: it wrote assembly with an error");
        eprintln!("  {}", text.lines().nth((d.span.line as usize).saturating_sub(1)).unwrap_or_default().trim());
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
