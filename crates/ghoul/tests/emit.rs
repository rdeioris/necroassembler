//! The text the compiler writes, and where the assembler's errors point.

use necroassembler::source::NoFs;

fn asm(source: &str) -> String {
    ghoul::compile("t.ghoul", source, "genesis", &[], &NoFs).unwrap_or_else(|f| panic!("{:?}", f.diagnostics)).asm
}

fn main_with(body: &str) -> String {
    format!("fn main() {{\n{body}\nwhile true {{}} }}")
}

/// `file:line:col message` of the assembler's first error.
fn error(source: &str) -> String {
    let f = necroassembler::assemble_str(&asm(source), "genesis", &NoFs).expect_err("it assembles");
    let d = &f.diagnostics[0];
    format!("{}:{}:{} {}", f.files[d.span.file as usize], d.span.line, d.span.col, d.message)
}

#[test]
fn names_that_mean_something_to_the_assembler() {
    let text = asm(&format!(
        "let move: u16\nlet D1: u8\nlet stop_: u8\nlet stop: u8\nlet even: u8\nfn start() {{ stop += 1 }}\n{}",
        main_with("move = 1\nD1 = 2\nstop_ = 3\neven = 4\nstart()")
    ));
    for want in ["#1,move_\n", "#2,D1_\n", "#3,stop_\n", "#1,stop__\n", "#4,even_\n", "\nstart_:\n", "jsr     start\n"]
    {
        assert!(text.contains(want), "{want:?} is not in\n{text}");
    }
    assert!(necroassembler::assemble_str(&text, "genesis", &NoFs).is_ok(), "{text}");
}

#[test]
fn asm_keeps_comments_and_text() {
    let text = asm(&format!(
        "const n: u16 = 5\nlet v: u16\nconst d: [u8; 4] = asm {{ dc.b \"n v\",n ; n v\n}}\n{}",
        main_with("let k: u16 = d[0] as u16\nasm {\nmove.w #n,k ; n k v\n.v: add.w k,v+0\n}\nv = k")
    ));
    assert!(text.contains("dc.b \"n v\",5 ; n v\n"), "{text}");
    assert!(text.contains("move.w #5,d2 ; n k v\n") && text.contains("\n.v: add.w d2,v+0\n"), "{text}");
}

#[test]
fn each_line_is_shown_and_mapped() {
    let text = asm("let n: u16\nfn main() {\n    n = 1   // one\n    n = 2\n    while true {}\n}");
    let from = text.find("main:").unwrap();
    let to = text.find("; where the interrupts").unwrap();
    assert_eq!(
        &text[from..to],
        "main:\n        .srcline \"t.ghoul\", 2\n; fn main() {\n        .srcline \"t.ghoul\", 3\n; n = 1   // one\n        move.w  #1,n\n        .srcline \"t.ghoul\", 4\n\
         ; n = 2\n        move.w  #2,n\n.L1:\n        .srcline \"t.ghoul\", 5\n; while true {}\n        bra     .L1\n\
         \x20       .srcline\n\n"
    );
}

#[test]
fn errors_point_into_the_block() {
    let in_main = |line: &str| error(&main_with(&format!("asm {{\n    nop\n    {line}\n}}")));
    assert_eq!(in_main("moveq #300,d0").split(' ').next(), Some("t.ghoul:4:1"));
    assert_eq!(
        error(&format!("const d: [u8; 4] = asm {{ dc.b 1,2,3 }}\n{}", main_with("asm {\nlea d,a0\n}"))),
        "t.ghoul:1:1 this asm block does not give the 4 bytes of 'd'"
    );
}

#[test]
fn a_program_too_large_for_a_cartridge() {
    let source = |size: u32| {
        let data = format!("const small: [u8; 4] = [1, 2, 3, 4]\nconst d: [u8; {size}] = asm {{ ds.b {size} }}");
        format!("{data}\n{}", main_with("asm {\nlea d,a0\nlea small,a1\n}"))
    };
    // the code is what doesn't fit
    assert_eq!(error(&source(0x3FFDFA)), "t.ghoul:2:1 the program does not fit in the 4096 KB of a cartridge");
    let f = ghoul::compile("t.ghoul", &source(0x400000), "genesis", &[], &NoFs).expect_err("it fits");
    assert_eq!(
        f.render(),
        "t.ghoul:2:7: error: the constant data takes 4194308 bytes, 516 more than there are on genesis: \
         the largest are 'd' with 4194304, 'small' with 4"
    );
}

#[test]
fn placed_data_in_the_way() {
    let source = format!("const d: [u8; 2] @ $204 = [1, 2]\n{}", main_with("asm {\nlea d,a0\nnop\nnop\n}"));
    assert_eq!(error(&source), "t.ghoul:1:1 already past $204 (at $20C)");
}
