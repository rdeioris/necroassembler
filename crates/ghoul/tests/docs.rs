//! Every program in `docs/ghoul.md` compiles and assembles, without a warning. A block says its machine
//! (```` ```ghoul nes ````), and one without a `main` gets an empty one. A line that ends in `// error: ...` is what
//! the compiler must say about that line, and nothing else.

mod common;

use common::*;
use necroassembler::source::NoFs;

#[test]
fn the_programs_in_the_guide() {
    let text = std::fs::read_to_string(repo("docs/ghoul.md")).unwrap().replace('\r', "");
    let mut blocks = 0;
    let mut wrong = vec![];
    for (at, part) in text.match_indices("\n```ghoul ") {
        let line = text[..at].lines().count() + 1;
        let (target, rest) = text[at + part.len()..].split_once('\n').unwrap();
        let mut source = rest[..rest.find("\n```").unwrap() + 1].to_string();
        let expected: Vec<(u32, &str)> = (1..)
            .zip(rest[..source.len()].lines())
            .filter_map(|(n, l)| Some((n, l.split_once("// error: ")?.1)))
            .collect();
        if !source.contains("fn main()") {
            source += "fn main() { while true {} }\n";
        }
        blocks += 1;
        let found: Vec<(u32, String)> = match ghoul::compile("t.ghoul", &source, target, &[], &NoFs) {
            Ok(c) => {
                build(&source, target);
                c.warnings.iter().map(|d| (d.span.line, d.message.clone())).collect()
            }
            Err(f) => f.diagnostics.iter().map(|d| (d.span.line, d.message.clone())).collect(),
        };
        if found.iter().map(|(n, m)| (*n, m.as_str())).ne(expected.iter().copied()) {
            wrong.push(format!("line {line}, {target}: expected {expected:?}, found {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(blocks > 25, "only {blocks} programs found");
}
