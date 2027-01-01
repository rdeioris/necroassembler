use crate::hir::*;
use necroassembler::source::NoFs;

fn check(target: &str, source: &str) -> Result<Program, Vec<String>> {
    crate::check("t.ghoul", source, target, &[("LEVEL".into(), 3)], &NoFs)
        .map_err(|f| f.diagnostics.iter().map(|d| d.to_string()).collect())
}

const MAIN: &str = "\nfn main() { while true {} }";

fn ok(target: &str, source: &str) -> Program {
    let source = if source.contains("fn main") { source.to_string() } else { format!("{source}{MAIN}") };
    check(target, &source).unwrap_or_else(|e| panic!("{source}\n{e:#?}"))
}

/// Each source has the one error given, on both CPUs.
fn each_fails(cases: &[(&str, &str)]) {
    for target in ["genesis", "nes"] {
        each_fails_on(target, cases);
    }
}

fn each_fails_on(target: &str, cases: &[(&str, &str)]) {
    let mut wrong = String::new();
    for (source, expected) in cases {
        let full = if source.contains(" main") { source.to_string() } else { format!("{source}{MAIN}") };
        let found = check(target, &full).err().unwrap_or_default();
        if found != [expected.to_string()] {
            wrong += &format!("{target}: {source}\n  expected {expected}\n  found    {found:?}\n");
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Statements in a function, with a few names around it to use.
fn in_function(cases: &[(&str, &str)]) {
    let names = "struct P { x: i16, y: u8 } let g: u8 let w: u16 let s: P let l: [u8; 4] const K: u8 = 9 const T: [u8; 2] = [1, 2] fn f(a: u8) -> u8 { return a } fn n() {} fn at(a: *u8) -> addr { return a } ";
    let names = names.replace(" let ", "\nlet ").replace(" const ", "\nconst ").replace(" fn ", "\nfn ");
    let line = names.lines().count();
    let cases: Vec<(String, String)> = cases
        .iter()
        .map(|(body, e)| (format!("{names}\nfn t(p: *u8, q: *P, a: addr) {{\n{body}\n}}"), format!("{}:{e}", line + 2)))
        .collect();
    each_fails(&cases.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>());
}

#[test]
fn the_agreed_programs() {
    let sprite = ok("genesis", include_str!("../../tests/programs/sprite.ghoul"));
    assert_eq!(sprite.cartridge, [("title".to_string(), Setting::Text("MOVING SPRITE".into()))]);
    assert!(sprite.funcs.iter().all(|f| f.used));
    ok("amiga", include_str!("../../tests/programs/copper.ghoul"));
    let nes = ok("nes", include_str!("../../tests/programs/nes_start.ghoul"));
    assert_eq!(nes.funcs[0].vector.unwrap().address, 0xFFFA);
}

/// The programs in the design document's language section.
#[test]
fn the_designs_examples() {
    let p = ok(
        "genesis",
        r#"cartridge { title: "BOUNCE" }

struct Ball { x: i16, y: i16, dx: i16, dy: i16 }

const SPEED: i16 = 2
const tiles: [u8; 128] = asm { .tiles "ball.bmp" }

let balls: [Ball; 8]
let frames: u16

interrupt tick @ $78 { frames += 1 }

fn move(b: *Ball) {
    b->x += b->dx
    if b->x > 304 || b->x < 0 { b->dx = -b->dx }
}

fn main() {
    for i in 0..8 { balls[i].dx = SPEED }
    asm { andi.w #$F8FF,sr }            // let the 68000 take interrupts
    while true {
        let now = frames
        while frames == now {}
        for b in balls { move(b) }
    }
}"#,
    );
    assert_eq!(p.data[0].value, Value::Asm(0));
    ok(
        "nes",
        "const STEP: u8 = 4\nconst font: [u8; 8192] in chr = asm { .tiles \"font.png\" }\nconst sprite: [u8; 2] @ $C800 = [1, 2]\n\
         fn put(t: u8 in a, col: u8 in x) { }\nfn step() {\nlet tile: u8 = 65\nlet next: u8\n\
         asm {\n    LDA tile\n    CLC\n    ADC #STEP\n    STA next\n}\nput(next, 3)\n}",
    );
}

#[test]
fn names() {
    each_fails(&[
        ("let a: u8\nlet a: u8", "2:5: 'a' is already declared at t.ghoul:1"),
        ("const u8 = 1", "1:7: 'u8' is a type"),
        ("const LEVEL = 1", "1:7: 'LEVEL' is already defined with -D"),
        ("let a: Ball", "1:8: unknown type 'Ball'"),
        ("const A = 1\nlet a: A", "2:8: 'A' is not a type"),
    ]);
    in_function(&[
        ("g = h", "5: unknown name 'h'"),
        ("let g: u16 = 1", "5: 'g' is already declared at t.ghoul:2"),
        ("let b = g let c = g", "11: expected the end of the line, found 'let'"),
        ("g = P", "5: 'P' is a type"),
        ("g = f", "5: 'f' is a function: call it as 'f(...)'"),
        ("g(1)", "1: 'g' is not a function"),
        ("K = 1", "1: 'K' is a constant, not a variable"),
        ("T[0] = 1", "1: 'T' is a constant"),
        ("f = 1", "1: 'f' is a function, not a variable"),
    ]);
    each_fails(&[("let g: u8\nfn t() {\nif g == 1 { let b = g }\ng = b\n}", "4:5: unknown name 'b'")]);
}

#[test]
fn types() {
    in_function(&[
        ("g = 300", "5: 300 does not fit in u8, which holds 0 to 255"),
        ("s.x = -32769", "7: -32769 does not fit in i16, which holds -32768 to 32767"),
        ("g = ~0x1FF", "5: -512 does not fit in u8, which holds 0 to 255"),
        ("g = w", "5: expected u8, found u16: convert it with 'as u8'"),
        ("g = g + w", "5: the two sides have different types, u8 and u16: convert one with 'as'"),
        ("g = true", "5: expected u8, found bool"),
        ("let b: bool = 1", "15: expected bool, found a number"),
        ("let z = 3", "5: 'z' needs a type, as in 'z: u8': a number alone has none"),
        ("if g { }", "4: expected bool, found u8"),
        ("while 1 { }", "7: expected bool, found a number"),
        ("g = -true as u8", "5: '-' needs a number, not bool"),
        ("if !g { }", "4: '!' needs a bool, not u8"),
        ("if !1 { }", "4: '!' needs a bool, not a number"),
        ("if true < false { }", "4: '<' does not work on bool"),
        ("let b = true & true", "9: '&' does not work on bool: use '&&', '||' or '!='"),
        ("if s == s { }", "4: '==' does not work on P"),
        ("let b = g as bool", "9: a number becomes a bool by comparing it: '!= 0'"),
        ("g = s as u8", "5: can't convert P to u8"),
        ("g = \"a\"", "5: text goes in an array of u8, as in [\"HELLO\", 0], in a file's name or in a cartridge field"),
        ("g = asm { }", "5: an asm block can only be the whole value of a constant"),
    ]);
}

#[test]
fn addresses_and_data() {
    in_function(&[
        ("a = 0x200", "5: expected addr, found a number: convert it with 'as addr'"),
        ("a = $200", "5: expected addr, found a number: convert it with 'as addr'"),
        ("p = a", "5: expected *u8, found addr: convert it with 'as *u8'"),
        ("p = q", "5: expected *u8, found *P: convert it with 'as *u8'"),
        ("p = 1", "5: expected *u8, found a number: convert it with 'as *u8'"),
        ("at($10)", "4: expected *u8, found a number: convert it with 'as *u8'"),
        ("let b = p == $10", "14: expected *u8, found a number: convert it with 'as *u8'"),
        ("let b: addr = at($10)", "18: expected *u8, found a number: convert it with 'as *u8'"),
        ("let b: addr = -1", "15: an address can't be negative"),
        ("a = $200 + 1", "5: expected addr, found a number: convert it with 'as addr'"),
        ("a = a + 1", "5: '+' does not work on addr: '&p[n]' is the address n elements on, and 'as' makes a number"),
        ("a = a + a", "5: '+' does not work on addr: '&p[n]' is the address n elements on, and 'as' makes a number"),
        ("g = *a", "5: '*' needs a pointer, not addr: give it a type with 'as', as in '*(p as *u8)'"),
        ("g = *g", "5: '*' needs a pointer, not u8"),
        ("g = *0x200", "6: a number is not a pointer: give it a type with 'as', as in '*(0x200 as *u8)'"),
        ("g = *$200", "6: a number is not a pointer: give it a type with 'as', as in '*(0x200 as *u8)'"),
        ("g = q.y", "7: this is a pointer: its field is '->y'"),
        ("g = s->y", "8: this is not a pointer: its field is '.y'"),
        ("g = p->y", "8: u8 has no fields"),
        ("g = s.z", "7: P has no field 'z'"),
        ("g = g.x", "7: u8 has no fields"),
        ("p = &K", "6: 'K' is a constant, not a variable"),
        ("p = &1", "6: this is a value, not a variable"),
        ("p = &g + 1", "5: '+' does not work on *u8: '&p[n]' is the address n elements on, and 'as' makes a number"),
        ("q = s", "5: expected *P, found P: take its address with '&'"),
    ]);
    ok(
        "genesis",
        "fn t(p: *u8, a: addr) { p = &p[1]\na = p\np = a as *u8\nif p == a { }\nif p == 0 as *u8 { }\np = $1234 as *u8\nlet b = *($1234 as *u8)\n}",
    );
    ok("nes", "const PORT: *u8 = $4020\nlet x: u8\nlet p: *u8 = &x\nfn t() { *PORT = *p }");
    each_fails_on("nes", &[("let a: addr = $12345", "1:15: $12345 is past the end of the machine's memory")]);
}

#[test]
fn arrays_and_structs() {
    in_function(&[
        ("g = l[4]", "7: there is no element 4 in [u8; 4]"),
        ("g = l[s.x]", "7: an index is an unsigned number, not i16"),
        ("g = l[-1]", "7: an index can't be negative"),
        ("g = g[0]", "5: u8 has no elements"),
        ("l = [1, 2]", "5: [u8; 4] needs 4 values, not 2"),
        ("l = [1, 2, 3, 256]", "15: 256 does not fit in u8, which holds 0 to 255"),
        ("let z = [1, 2]", "9: an array value needs a type to be known from where it goes"),
        ("g = [1]", "5: expected u8, found an array"),
        ("l = [\"GO!\"]", "5: [u8; 4] needs 4 values, not 3"),
        ("l = [\"GO\u{e8}!\"]", "6: '\u{e8}' is not an ASCII character"),
        ("let z: [u16; 1] = [\"A\"]", "20: text goes in an array of u8, as in [\"HELLO\", 0], in a file's name or in a cartridge field"),
        ("let z: [u8; ]", "8: an array's length is only counted in a value between '[' and ']'"),
        ("let z: [u8; ] = l", "8: an array's length is only counted in a value between '[' and ']'"),
        ("let z: [u8; ] = []", "8: an array has at least one value"),
        ("let z: [[u8; ]; 1] = [[1]]", "9: this array needs its length: only the value of a declaration can give it"),
        ("s = P { x: 1 }", "5: this P has no value for 'y'"),
        ("s = P { x: 1, x: 2, y: 1 }", "15: 'x' is given twice"),
        ("s = P { x: 1, y: 2, z: 3 }", "21: P has no field 'z'"),
        ("s = Q { x: 1 }", "5: unknown struct 'Q'"),
    ]);
    each_fails(&[
        ("struct A { b: B }\nstruct B { a: A }", "1:8: struct 'A' contains itself"),
        ("struct A { a: u8, a: u8 }", "1:19: struct 'A' has two fields named 'a'"),
        ("struct A { }", "1:8: struct 'A' has no fields"),
        ("let a: [u8; 0]", "1:13: an array's length is a number from 1 up"),
        ("let a: [u8; ]", "1:8: an array's length is only counted in a value between '[' and ']'"),
        (
            "const A: [u8; ] = asm { .db 1 }",
            "1:10: only the assembler knows how long an asm block is: give the array's length",
        ),
        ("struct S { x: [u8; ] }", "1:15: this array needs its length: only the value of a declaration can give it"),
        ("struct S { x: u8 }\nfn f(s: S) { }", "2:9: a parameter can't be S: pass a pointer, '*S'"),
        ("fn f() -> [u8; 2] { while true { } }", "1:11: a function can't return [u8; 2]: pass it a pointer to fill"),
    ]);
}

#[test]
fn layouts() {
    let source = "struct A { a: u8, b: u32, c: u8, d: [u8; 3], e: *A }\nstruct B { a: u8, b: [A; 2] }\nstruct C { a: u8, b: bool }\n\
                  const N: [u16; 5] = [sizeof(A), sizeof(B), sizeof(C), offsetof(A, e), offsetof(B, b)]";
    let numbers = |p: &Program| match &p.data[0].value {
        Value::List(l) => l.iter().map(|v| if let Value::Num(n) = v { *n } else { -1 }).collect::<Vec<_>>(),
        _ => vec![],
    };
    // on the 68000: a, pad, b.l, c, d[3], e.l
    assert_eq!(numbers(&ok("genesis", source)), [14, 30, 2, 10, 2]);
    assert_eq!(numbers(&ok("nes", source)), [11, 23, 2, 9, 1]);
}

#[test]
fn text_and_counted_lengths() {
    let p = ok(
        "genesis",
        "const GO: [u8; ] = [\"GO!\", 0]\nconst W: [u16; ] = [1, 2, 3]\nconst N: [u8; ] = [3, \"A\\n\", sizeof(GO), sizeof(W), sizeof(v)]\n\
         let v: [u8; ] = [\"HI\"]\nconst R: [[u8; 3]; ] = [[\"ONE\"], [\"TWO\"]]",
    );
    let list = |v: &[i64]| Value::List(v.iter().map(|n| Value::Num(*n)).collect());
    assert_eq!(p.data[0].value, list(&[71, 79, 33, 0]));
    assert_eq!(p.data[1].value, list(&[1, 2, 3]));
    assert_eq!(p.data[2].value, list(&[3, 65, 10, 4, 6, 2]));
    assert_eq!(p.vars[0].value, Some(list(&[72, 73])));
    assert_eq!(p.data[3].value, Value::List(vec![list(&[79, 78, 69]), list(&[84, 87, 79])]));
    // in a function too
    ok("nes", "fn start() { let t: [u8; ] = [\"AB\", 0]\n let n: u8 = sizeof(t)\n t[0] = n\n while true { } }");
}

#[test]
fn constants() {
    let p = ok(
        "nes",
        "const A: u8 = B * 2 + LEVEL\nconst B = sizeof(u16) << 1\nconst M: u8 = ~0x0F & 0xFE\nconst W: u8 = 200 + A\nconst N: i8 = -128\nconst S: i8 = N >> 3\n\
         const T: [u8; B] = [A, M, W, 'z']\nlet v: [i8; 3] = [N, S, -7 / 2]\nlet p: *u8 = &t[2]\nlet t: [u8; 4] = T\nlet third: u8 = T[2]\nlet yes: bool = A > 10 && !false",
    );
    let list = |v: &[i64]| Value::List(v.iter().map(|n| Value::Num(*n)).collect());
    assert_eq!(p.data[0].value, list(&[11, 0xF0, 211, 122]));
    let values: Vec<_> = p.vars.iter().map(|v| v.value.clone().unwrap()).collect();
    assert_eq!(values[0], list(&[-128, -16, -3]));
    assert_eq!(values[1], Value::Address(Symbol::Var(2), 2));
    assert_eq!(values[2], p.data[0].value);
    assert_eq!(values[3], Value::Num(211));
    assert_eq!(values[4], Value::Num(1));
    each_fails(&[
        ("const A = B\nconst B = A", "1:7: the value of 'A' depends on itself"),
        ("let a = b\nlet b = a", "1:5: the value of 'a' depends on itself"),
        (
            "fn f() -> u8 { return 1 }\nconst A: u8 = f()",
            "2:15: a function runs on the machine, so its result can't be part of a constant",
        ),
        (
            "fn f() -> u8 { return 1 }\nfn g(p: *[u8; f()]) { }",
            "2:15: a function runs on the machine, so its result can't be part of a constant",
        ),
        ("let a: u8\nconst A: u8 = a + 1", "2:15: a variable's value is not known at compile time"),
        ("let p: *u8 = $20\nlet b: u8 = *p", "2:13: what a pointer points to is not known at compile time"),
        ("const A: u8 = 1 / 0", "1:19: division by zero"),
        ("const A: u32 = 0xFFFFFFFF * 0xFFFFFFFF * 0xFFFFFFFF", "1:16: this number is too large"),
        ("const A: u8 = asm { }", "1:15: an asm block supplies an array or a struct"),
        ("const A = asm { }", "1:7: 'A' needs a type for the asm block to fill"),
        (
            "const T: [u8; 2] = asm { .db 1, 2 }\nconst A: u8 = T[0]",
            "2:15: what an asm block gives is not known until the program is assembled",
        ),
        ("const A: u8 @ $200 = 1", "1:15: only an array or a struct is data that '@' can place"),
        ("const T: [u8; 1] in zp = [1]", "1:21: data can't be placed in 'zp'"),
    ]);
}

/// `$` and `0x` are one number written two ways: what it is, its declaration says.
#[test]
fn dollar_and_0x() {
    let source = |d: &str| {
        format!(
            "struct Pair {{ at: addr, n: u16 }}
const PORT: *u8 = {d}4016
const BASE = {d}0200
const SCREEN: addr = BASE + 40 * 3
const COLOUR: u8 = {d}3F
const PAIR: Pair = Pair {{ at: {d}2006, n: {d}2006 }}
let list: [*u8; 2] = [{d}0300, SCREEN as *u8]
let oam: [u8; 256] @ {d}0400
fn t() {{ let p: *u8 = {d}0500\n*p = {d}10 + COLOUR\n*PORT = 1\n*({d}0600 as *u8) = 2 }}"
        )
    };
    let one = ok("nes", &source("$"));
    let other = ok("nes", &source("0x"));
    assert_eq!(one.vars[1].at, Some(0x400));
    let shape = |p: &Program| {
        format!(
            "{:?} {:?}",
            p.vars.iter().map(|v| (v.at, &v.value)).collect::<Vec<_>>(),
            p.data.iter().map(|d| &d.value).collect::<Vec<_>>()
        )
    };
    assert_eq!(shape(&one), shape(&other));
    each_fails_on(
        "nes",
        &[
            ("let a: u8 @ $1_0000", "1:13: $10000 is past the end of the machine's memory"),
            ("const P: *u8 = 0x1_0000", "1:16: $10000 is past the end of the machine's memory"),
            ("const P: addr = $1_0000 as addr", "1:17: $10000 is past the end of the machine's memory"),
        ],
    );
    ok("genesis", "const P: *u8 = $FF_0000");
}

#[test]
fn arithmetic() {
    in_function(&[
        ("g = g / 0", "9: division by zero"),
        ("g = g << 8", "10: a shift by 8 leaves nothing of a value of 8 bits"),
        ("w >>= 16", "7: a shift by 16 leaves nothing of a value of 16 bits"),
        ("g = 1 << -1", "10: a shift can't be negative"),
        ("s.x %= 0", "8: division by zero"),
    ]);
    ok("nes", "let a: u8\nlet b: i16\nfn t() { a = a & ~0x0F\na |= 1 << 7\nb = -b * 3 % 7\nb = a as i16 - 300\na = -1 as u8\na = b as u8 }");
}

#[test]
fn values_before_use() {
    let cases = [
        ("let b: u8\ng = b", "3:5"),
        ("let b: u8\nb += 1", "3:1"),
        ("let b: u8\nif g == 0 { b = 1 }\ng = b", "4:5"),
        ("let b: u8\nfor i in 0..3 { b = i }\ng = b", "4:5"),
        ("let b: u8\nwhile true { if g == 1 { break }\nb = 1 }\ng = b", "5:5"),
    ];
    for (body, at) in cases {
        let at: Vec<u32> = at.split(':').map(|n| n.parse().unwrap()).collect();
        let e =
            check("nes", &format!("let g: u8 fn t() {{\n{body}\n}}{MAIN}").replacen(" fn", "\nfn", 1)).err().unwrap();
        assert_eq!(e, [format!("{}:{}: 'b' has no value yet", at[0] + 1, at[1])], "{body}");
    }
    for body in [
        "let b: u8\nif g == 0 { b = 1 } else { b = 2 }\ng = b",
        "let b: u8\nif g == 0 { b = 1 } else { return }\ng = b",
        "let b: u8\nwhile true { b = 1\nif g == 1 { break } }\ng = b",
        "let b: [u8; 2]\nb[0] = 1\ng = b[0]",
        "let b: u8\nasm { STA b }\ng = b",
        "let b: u8\nfill(&b)\ng = b",
    ] {
        ok("nes", &format!("let g: u8\nfn fill(p: *u8) {{ *p = 1 }}\nfn t() {{\n{body}\n}}"));
    }
}

#[test]
fn loops() {
    let ty = |range: &str| {
        let p = ok("nes", &format!("let n: u16\nfn t() {{ for i in {range} {{ }} }}"));
        p.funcs[0].locals[0].ty.clone()
    };
    assert_eq!(ty("0..256"), Ty::U8);
    assert_eq!(ty("0..257"), Ty::U16);
    assert_eq!(ty("0..0x10000"), Ty::U16);
    assert_eq!(ty("0..0x10001"), Ty::U32);
    assert_eq!(ty("0..n"), Ty::U16);
    assert_eq!(ty("-3 as i8..3"), Ty::Int { bytes: 1, signed: true });
    in_function(&[
        ("for i in 0..3 { i = 1 }", "17: 'i' belongs to its 'for' loop, which changes it"),
        ("for i in -1..3 { }", "10: a range below zero needs a type, as in '-3 as i8'"),
        ("for i in g..w { }", "10: the range goes from u8 to u16: convert one with 'as'"),
        ("for i in g { }", "10: 'for' walks an array or a range, not u8"),
        ("for i in g..256 { }", "13: 256 does not fit in u8, which holds 0 to 255"),
        ("break", "1: 'break' is only for loops"),
        ("continue", "1: 'continue' is only for loops"),
    ]);
}

#[test]
fn registers_and_access() {
    each_fails_on(
        "nes",
        &[
            (
                "fn t() { *PPUCTRL |= 0x80 }",
                "1:10: 'PPUCTRL' can only be written: keep its value in a variable to change part of it",
            ),
            ("fn t() { let a = *PPUCTRL }", "1:18: 'PPUCTRL' can only be written"),
            ("fn t() { *PPUSTATUS = 0 }", "1:10: 'PPUSTATUS' can only be read"),
            ("fn t() { PPUCTRL = 0 }", "1:10: 'PPUCTRL' is a register's address: '*PPUCTRL' is the register"),
            ("fn t() { *PPUCTRL = 0x100 }", "1:21: 256 does not fit in u8, which holds 0 to 255"),
        ],
    );
    ok("nes", "fn put(p: *u8) { *p = 1 }\nfn t() { put(PPUDATA)\n*JOY1 = 1\nlet a = *JOY1 }");
    // a program can use a register's name for something else
    ok("nes", "let PPUCTRL: u8\nfn t() { PPUCTRL |= 1 }");
}

#[test]
fn places_and_pins() {
    each_fails_on(
        "nes",
        &[
            ("fn t(a: u8 in d0) { }", "1:15: 'd0' is not a register a value can be in: they are a, x and y"),
            ("fn t(a: u16 in x) { }", "1:16: a value of type u16 can't be in x"),
            ("fn t(a: u8 in x, b: u8 in x) { }", "1:27: 'a' is already in x"),
            ("let a: u8 in x", "1:14: only a function's own variables can be in a register"),
            ("let a: u8 in rom", "1:14: a variable can't be placed in 'rom'"),
            ("let a: u8 @ $10 in zp", "1:20: '@' already says where this is"),
            ("fn t() { let a: u8 @ $10 }", "1:22: only a top-level variable can be placed with '@'"),
            ("fn t(b: u8 in x) { let p = &b }", "1:29: 'b' is in x, so it has no address"),
            (
                "const F: [u8; 1] in chr = [1]\nfn t() { let a = F[0] }",
                "2:18: 'F' is in the tile ROM, which the CPU can't reach",
            ),
        ],
    );
    each_fails_on(
        "genesis",
        &[
            ("let a: u8 in zp", "1:14: the 68000 has no zero page"),
            ("fn t(a: u8 in a0) { }", "1:15: a value of type u8 can't be in a0"),
            ("fn t(a: u8 in x) { }", "1:15: 'x' is not a register a value can be in: they are d0 to d7 and a0 to a6"),
            ("const F: [u8; 1] in chr = [1]", "1:21: only the NES has a tile ROM for 'chr' to name"),
        ],
    );
    each_fails_on(
        "neogeo",
        &[
            ("const F: [u8; 1] in chr = [1]", "1:21: only the NES has a tile ROM for 'chr' to name"),
            (
                "const F: [u8; 1] @ $1000 in crom = [1]",
                "1:20: what is in 'crom' goes one after the other: '@' can't place it",
            ),
            (
                "const F: [u8; 1] in vrom = [1]\nfn t() { let a = F[0] }",
                "2:18: 'F' is in vrom, which the CPU can't reach: it can only use its address, '&F'",
            ),
        ],
    );
    let p = ok("neogeo", "const F: [u8; 2] in crom = [1, 2]\nfn t() -> u16 { return (&F as u32 >> 7) as u16 }");
    assert_eq!(p.data[0].rom, Some("crom"));
    let p = ok("nes", "let a: u8 in zp\nlet o: [u8; 256] @ $0200\nfn t(c: u8 in a, d: u8 in x) -> u8 in a { let e: *u8 in zp = $10\nreturn c }");
    assert!(p.vars[0].zero_page && p.vars[1].at == Some(0x200));
    assert_eq!((p.funcs[0].ret_pin.as_deref(), p.funcs[0].locals[1].pin.as_deref()), (Some("a"), Some("x")));
    assert!(p.funcs[0].locals[2].zero_page);
}

#[test]
fn far_memory() {
    let top = "let near: [u8; 4]\nlet map: [u16; 2048] in far\nconst L: [u8; 9] in far = [0, 1, 2, 3, 4, 5, 6, 7, 8]\n\
               struct P { x: u8, far: *far P }\nconst SAVE: *far u8 = $700000\nlet raw: [u8; 16] @ $7F0000\n";
    let p = ok(
        "snes",
        &format!(
            "{top}let start: *far u8 = &L[2]\nlet other: *far u8 = &near[1] as *far u8\nlet ps: [P; 2] in far\n\
             fn t(p: *far u8, q: *u8) -> *far u16 {{ p = &L[1]\np = q as *far u8\np = &p[3]\n*SAVE = p[2]\np = &raw[1]\n\
             let n = p as u32\np = n as *far u8\nlet w = &ps[1]\nw->far = w\nlet v = &w->x\nv = p\n\
             for m in map {{ *m = 2 }}\nfor k in 0..4 {{ raw[k] = L[k] }}\nif p == v {{ }}\nmap[3] = near[1] as u16\nreturn &map[2] }}"
        ),
    );
    assert!(p.vars[1].far && p.vars[2].far && !p.vars[0].far && p.data[0].far);
    let each: Vec<(String, &str)> = [
        (
            "fn t(p: *u8) { p = &L[1] }",
            "expected *u8, found *far u8: it has no room for the bank, which 'as u32' gives with the rest",
        ),
        (
            "fn t(p: *u8) { p = &L[1] as *u8 }",
            "can't convert *far u8 to *u8: it has no room for the bank, which 'as u32' gives with the rest",
        ),
        (
            "fn t(a: addr) { a = &map[1] }",
            "expected addr, found *far u16: it has no room for the bank, which 'as u32' gives with the rest",
        ),
        ("fn t(p: *far u8) { p = &near[1] }", "expected *far u8, found *u8: convert it with 'as *far u8'"),
        (
            "fn t(p: *far u8, q: *u8) { if p == q { } }",
            "the two sides have different types, *far u8 and *u8: convert one with 'as'",
        ),
        ("const Q: *u8 = $7E0000", "$7E0000 is not in the first bank: only a '*far' pointer reaches it"),
        ("const Q: *far u8 = $1000000", "$1000000 is past the end of the machine's memory"),
        ("let big: [u8; 65537] in far", "'big' takes 65537 bytes, and what is far has to fit in a bank: 65536"),
        ("let big: [u8; 300] @ $7EFF00", "'big' would go past the end of its bank"),
        ("fn t() { let n: u8 in far }", "'far' is not a register a value can be in: they are a, x and y"),
        ("fn t(a: u32 in x) { }", "a value of type u32 can't be in x"),
        (
            "fn t() { asm { SEP #$20\nLDA #1\n} }",
            "an asm block has to end with A, X and Y 16 bits wide again, as after 'REP #$30'",
        ),
        (
            "const W: u8 = $20\nfn t() { asm { SEP #W\n} }",
            "'SEP' needs its number written out here, so that the widths are known",
        ),
    ]
    .iter()
    .map(|(s, e)| (format!("{top}{s}"), *e))
    .collect();
    for (source, e) in &each {
        let found = check("snes", &format!("{source}{MAIN}")).err().unwrap_or_else(|| panic!("no error in {source}"));
        assert!(found.len() == 1 && found[0].ends_with(e), "{source}\n{found:?}");
    }
    ok("snes", "fn t(a: u16 in a, x: bool in x) { asm { SEP #$30\nLDA #1\nREP #$20\n.i16\n} }");
    each_fails(&[
        ("let a: u8 in far", "1:14: only the Super Nintendo has memory for 'far' to name"),
        ("const A: [u8; 1] in far = [1]", "1:21: only the Super Nintendo has memory for 'far' to name"),
        ("fn t(p: *far u8) { }", "1:9: only the Super Nintendo has memory that needs a '*far' pointer"),
    ]);
    ok("nes", "struct far { x: u8 }\nfn t(p: *far) -> u8 { return p->x }");
}

#[test]
fn cartridges() {
    each_fails_on("c64", &[("cartridge { title: \"A\" }", "1:1: a program for c64 has no cartridge header")]);
    each_fails_on(
        "nes",
        &[
            (
                "cartridge { title: \"A\" }",
                "1:13: unknown cartridge field 'title': they are prg_roms, chr_roms, mapper, mirroring, battery",
            ),
            ("cartridge { mapper: 1, mapper: 2 }", "1:24: 'mapper' is given twice"),
            (
                "cartridge { mapper: 1 }\ncartridge { mapper: 1 }",
                "2:1: there is already a cartridge block at t.ghoul:1",
            ),
        ],
    );
    let wrong = "has to be a function that takes and returns nothing";
    each_fails_on(
        "neogeo",
        &[
            ("cartridge { player_start: 1 }", "1:27: this field is a function's name"),
            ("cartridge { player_start: go }", "1:27: this field is a function's name"),
            ("cartridge { player_start: go }\nfn go(a: u8) { }", &format!("1:27: 'go' {wrong}")),
            ("cartridge { demo_end: go }\nfn go() -> u8 { return 1 }", &format!("1:23: 'go' {wrong}")),
        ],
    );
    ok("neogeo", "cartridge { name: \"A\", ngh: 0x1234, player_start: go, coin_sound: go }\nfn go() { }");
}

#[test]
fn calls() {
    in_function(&[
        ("g = f()", "5: 'f' takes 1 value, not 0"),
        ("g = f(w)", "7: expected u8, found u16: convert it with 'as u8'"),
        ("g = n()", "5: 'n' returns nothing"),
        ("return 1", "8: 't' returns nothing"),
        ("main()", "1: 'main' can't be called"),
    ]);
    each_fails(&[
        ("fn f() -> u8 { }", "1:16: 'f' can end without returning a u8"),
        ("fn f() -> u8 { return }", "1:16: 'f' returns a u8"),
        ("fn f(a: u8) -> u8 { if a == 1 { return 1 } }", "1:44: 'f' can end without returning a u8"),
    ]);
    let p = ok("nes", "fn a(x: bool) -> u8 { if x { return 1 } else { return 2 } }\nfn b() -> u8 { while true { } }\nfn c() { a(true) }\nfn main() { b()\nwhile true { } }");
    assert_eq!(p.funcs.iter().map(|f| f.used).collect::<Vec<_>>(), [false, true, false, true]);
}

#[test]
fn main_does_not_end() {
    let end = "'main' has nowhere to return to: end it with 'while true { ... }', without 'break'";
    each_fails(&[
        ("let main: u8", "1:1: the program has no 'fn main()'"),
        ("fn main() { }", &format!("1:13: {end}")),
        ("let a: u8\nfn main() { while a == 0 { } }", &format!("2:30: {end}")),
        ("let a: u8\nfn main() { while true { if a == 1 { break } } }", &format!("2:48: {end}")),
        (
            "fn main() { while true { return } }",
            "1:26: 'main' has nowhere to return to: it ends with 'while true { ... }'",
        ),
        ("fn main(a: u8) { while true { } }", "1:4: 'main' takes nothing and returns nothing"),
    ]);
    ok("nes", "fn main() { while true { while true { break } } }");
}

#[test]
fn handlers() {
    each_fails_on(
        "nes",
        &[
            ("interrupt i @ $FFFC { }", "1:15: $FFFC is not an interrupt vector on nes: they are $FFFA, $FFFE"),
            ("interrupt i @ $FFFE { }\ninterrupt j @ $FFFE { }", "2:15: 'i' already handles $FFFE"),
            ("interrupt i @ true { }", "1:15: expected addr, found bool"),
            ("interrupt i @ $FFFE { }\nfn t() { i() }", "2:10: 'i' is an interrupt handler: only the machine calls it"),
            ("interrupt i @ $FFFE { return 1 }", "1:30: 'i' returns nothing"),
        ],
    );
    for t in ["atari2600", "apple2"] {
        each_fails_on(
            t,
            &[("interrupt i @ $FFFE { }", &format!("1:11: nothing raises an interrupt on {t}, so it has no handlers"))],
        );
    }
    ok("c64", "const V: addr = $0314\ninterrupt i @ V { return }\nfn main() { *CINV = i\nwhile true { } }");
}

#[test]
fn fixed_places_on_the_6502() {
    let calls = "on the 6502 the variables of a function have fixed places";
    let program = |s: &str| format!("{s}\nfn main() {{ a()\nwhile true {{ }} }}");
    let fails = |s: &str, e: String| {
        assert_eq!(check("nes", &program(s)).err().unwrap(), [e]);
        ok("genesis", &program(&s.replace("$FFFA", "$78").replace("$FFFE", "$70")));
    };
    fails("fn a() { a() }", format!("1:4: 'a' calls itself: {calls}"));
    fails("fn a() { b() }\nfn b() { a() }", format!("1:4: 'a' calls itself through 'b': {calls}"));
    let between = "and one can interrupt the other";
    fails(
        "fn a() { b() }\nfn b() { }\ninterrupt n @ $FFFA { b() }",
        format!("2:4: 'b' is called by 'a' in 'main' and by 'n', {between}: {calls}"),
    );
    fails(
        "fn a() { }\nfn b() { }\ninterrupt i @ $FFFE { b() }\ninterrupt n @ $FFFA { b() }",
        format!("2:4: 'b' is called by 'i' and by 'n', {between}: {calls}"),
    );
    // neither of the C64's IRQ handlers can interrupt the other
    ok("c64", "fn b() { }\ninterrupt i @ $0314 { b() }\ninterrupt j @ $FFFE { b() }");
}

#[test]
fn asm_names() {
    let p = ok(
        "nes",
        "const STEP: u8 = 3\nconst tab: [u8; 2] = [1, 2]\nlet total: u8\nfn helper() { }\nfn main() {\nlet tile: u8 = 65\nasm {\n  .loop: LDA tile ; total\n  ADC #STEP\n  STA total,X\n  LDA tab\n  JSR helper\n  BNE .loop\n  STA PPUCTRL\n}\nwhile true { } }",
    );
    let names: Vec<_> = p.asms[0].names.iter().map(|(s, n)| (s.line, s.col, n.clone())).collect();
    let at = |s| AsmName::Value(Value::Address(s, 0));
    assert_eq!(
        names,
        [
            (8, 14, AsmName::Local(0)),
            (9, 8, AsmName::Value(Value::Num(3))),
            (10, 7, at(Symbol::Var(0))),
            (11, 7, at(Symbol::Data(0))),
            (12, 7, at(Symbol::Func(0))),
        ]
    );
    assert!(p.funcs[0].used);
    each_fails_on(
        "nes",
        &[
            ("fn t() { asm {\nloop: NOP\n} }", "2:1: a label in asm is local to it: write '.loop:'"),
            ("fn t() { asm {\nloop\n} }", "2:1: 'loop' is not an instruction, and a label in asm is written '.loop:'"),
            ("fn t(x: u8) { asm { LDA x } }", "1:25: in asm 'x' is a register, so the program's 'x' needs another name"),
            ("fn t(inc: u8) { asm { LDA inc } }", "1:27: in asm 'inc' is an instruction, so the program's 'inc' needs another name"),
            ("let OAMDMA: u8\nfn t() { asm { LDA OAMDMA } }", "2:20: in asm 'OAMDMA' is the assembler's own name for a register, so the program's 'OAMDMA' needs another name"),
            ("fn t() { asm { JSR main } }\nfn main() { while true { } }", "1:20: 'main' can't be called"),
            ("fn t() { asm {\n  LDA #12z4 } }", "2:8: invalid number '12z4'"),
        ],
    );
}

#[test]
fn asm_on_the_r3000() {
    let fine = |body: &str| {
        ok("psx", &format!("let v: [u16; 4]\nfn t(n: u16) {{ asm {{\n{body}\n}} }}"));
    };
    fine("addiu $t0,n,1 # v; n\nsh $t0,v+2\nlw $ra,0($sp)");
    fine("addiu $sp,$sp,-8\nsw $s0,0($sp)\nli $s0,5\nmove $t0,$s0; lw $s0,0($sp); nop\naddiu $sp,8");
    fine("mtc0 $t0,$12\nmtc2 $s0,$9\nmult $s0,$s1\nbne $s0,$zero,.a\nnop\n.a: nop");
    fine("move $t0,$gp\nli $gp,0\nmove $gp,$t0");
    let e = |r: &str| {
        format!("{r} may be in use around this asm block: save it first, or use $v0, $v1, $a0 to $a3 or $t0 to $t9")
    };
    let slot = |w: &str| format!("the CPU also runs the instruction after '{w}': write it too, or a 'nop'");
    each_fails_on(
        "psx",
        &[
            ("fn t() { asm {\n  li $s3,1\n} }", &*format!("2:6: {}", e("$s3"))),
            ("fn t() { asm {\n  lw $30,0($t0)\n} }", &*format!("2:6: {}", e("$fp"))),
            ("fn t() { asm { nop; mflo $s0 } }", &*format!("1:26: {}", e("$s0"))),
            (
                "fn t() { asm { li $k0,1 } }",
                "1:19: $k0 belongs to the interrupt handlers, which can change it at any time",
            ),
            (
                "fn t() { asm { la $gp,0 } }",
                "1:19: $gp is how the program reaches its variables: save it first, or use another",
            ),
            ("fn t() { asm { move $sp,$t0 } }", "1:21: $sp can only move by a number here, and has to come back"),
            ("fn t() { asm {\n  .a: beq $t0,$zero,.a\n} }", &*format!("2:7: {}", slot("beq"))),
            ("fn g() { }\nfn t() { asm { jal g } }", &*format!("2:16: {}", slot("jal"))),
            (
                "fn t() { let b: u8 = 1\nasm { lbu $t0,b } }",
                "2:15: in asm 'b' is an instruction, so the program's 'b' needs another name",
            ),
        ],
    );
}

#[test]
fn asm_on_the_68000() {
    let fine = |body: &str| {
        ok("genesis", &format!("let v: [u16; 4]\nfn t(n: u16) {{ asm {{\n{body}\n}} }}"));
    };
    fine("  move.w n,d0\n  addq.w #1,n n is a comment\n  lea v,a0\n  move.w d0,(a0)+\n  cmp.w d0,d3\n  move.w #1,(a3)");
    fine("  movem.l d2-d4/a2,-(sp)\n  moveq #0,d3\n  move.w (a2)+,d0\n  movem.l (sp)+,d2-d4/a2");
    fine("  move.l d7,-(sp)\n.l: dbra d7,.l\n  move.l (sp)+,d7");
    fine("  dc.w $4E71\n  even");
    let e = |r: &str| format!("{r} may be in use around this asm block: save it first, or use d0, d1, a0 or a1");
    each_fails_on(
        "genesis",
        &[
            ("fn t() { asm {\n  moveq #0,d3\n} }", &format!("2:12: {}", e("d3"))),
            ("fn t() { asm {\n  move.w (a2)+,d0\n} }", &format!("2:11: {}", e("a2"))),
            ("fn t() { asm {\n  movem.l (sp)+,d0-d3\n} }", &format!("2:20: {}", e("d2"))),
            ("fn t() { asm {\n  exg d5,d0\n} }", &format!("2:7: {}", e("d5"))),
            ("fn t() { asm {\n  clr.l d2\n} }", &format!("2:9: {}", e("d2"))),
            (
                "fn g(p: *u8) { }\nfn t() { let b: u8 = 1\ng(&b)\nasm { move.b b,d0 } }",
                "4:14: asm can't use 'b', as it lives on the stack: its address is taken",
            ),
            (
                "fn t() { let b: [u8; 2]\nasm { lea b,a0 } }",
                "2:11: asm can't use 'b', as it lives on the stack: it is not a single value",
            ),
        ],
    );
}

#[test]
fn one_mistake_gives_one_error() {
    let e = check("nes", "const A: u8 = nope\nlet b: [u8; A]\nfn t() {\nlet c = A\nlet d = c + b[0]\nlet q: u8 = 300\nq = zip\n}\nfn main() { while true {} }").err().unwrap();
    assert_eq!(
        e,
        ["1:15: unknown name 'nope'", "6:13: 300 does not fit in u8, which holds 0 to 255", "7:5: unknown name 'zip'"]
    );
}
