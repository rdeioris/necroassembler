//! Writes random programs that are valid and whose results are all defined: every division is by an odd
//! number, every shift and index is masked, and every loop ends.

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        // neighbouring seeds give unrelated programs
        let mut n = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        n = (n ^ n >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        n = (n ^ n >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        Random((n ^ n >> 31) | 1)
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }
}

const NUMBERS: [&str; 6] = ["u8", "i8", "u16", "i16", "u32", "i32"];

fn bits(ty: &str) -> u32 {
    ty[1..].parse().unwrap()
}

#[derive(Clone)]
struct Name {
    text: String,
    ty: &'static str,
    /// Loop counters can be read only.
    fixed: bool,
}

struct Function {
    name: String,
    params: Vec<&'static str>,
    ret: Option<&'static str>,
}

struct Writer {
    r: Random,
    out: String,
    /// The locals in reach, `*S` pointers and bools included.
    names: Vec<Name>,
    functions: Vec<Function>,
    count: usize,
    indent: usize,
    loops: usize,
    /// What the function being written returns; None in `main`.
    ret: Option<Option<&'static str>>,
    /// Statements left to write in this function.
    left: usize,
}

/// The program of a seed. It has top-level variables of every type, arrays, an array of structs, constant
/// data and a few functions.
pub fn program(seed: u64) -> String {
    let mut w = Writer {
        r: Random::new(seed),
        out: String::new(),
        names: Vec::new(),
        functions: Vec::new(),
        count: 0,
        indent: 0,
        loops: 0,
        ret: None,
        left: 0,
    };
    w.line("struct S { a: u8, b: i16, c: [u8; 4], d: u32, e: i8, f: bool }");
    for ty in NUMBERS {
        let n = w.number(ty);
        w.line(&format!("let g{ty}: {ty} = {n}"));
        let list: Vec<String> = (0..8).map(|_| w.number(ty)).collect();
        w.line(&format!("const t{ty}: [{ty}; 8] = [{}]", list.join(", ")));
        w.line(&format!("let v{ty}: [{ty}; 8]"));
    }
    w.line("let gbool: bool = true");
    w.line("let ss: [S; 4]");
    w.line("let one: S");
    let functions = w.r.below(5);
    for i in 0..functions {
        w.function(i);
    }
    w.line("fn main() {");
    w.indent = 1;
    w.left = 8 + w.r.below(12);
    w.ret = None;
    while w.left > 0 {
        w.statement(3);
    }
    // whatever is left in locals shows in the results
    for n in w.names.clone() {
        if NUMBERS.contains(&n.ty) {
            w.line(&format!("g{0} = g{0} ^ {1}", n.ty, n.text));
        }
    }
    w.line("while true {}");
    w.indent = 0;
    w.line("}");
    w.out
}

impl Writer {
    fn line(&mut self, text: &str) {
        self.out.push_str(&"    ".repeat(self.indent));
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn name(&mut self, start: &str) -> String {
        self.count += 1;
        format!("{start}{}", self.count)
    }

    fn ty(&mut self) -> &'static str {
        if self.r.one_in(8) {
            "bool"
        } else {
            self.r.pick(&NUMBERS)
        }
    }

    fn function(&mut self, i: usize) {
        let mut params = Vec::new();
        self.names.clear();
        let mut text = Vec::new();
        for _ in 0..self.r.below(7) {
            let ty = if self.r.one_in(4) { "*S" } else { self.ty() };
            let name = self.name("p");
            text.push(format!("{name}: {ty}"));
            params.push(ty);
            self.names.push(Name { text: name, ty, fixed: false });
        }
        let ret = if self.r.one_in(4) { None } else { Some(self.ty()) };
        let arrow = ret.map_or(String::new(), |t| format!(" -> {t}"));
        self.line(&format!("fn f{i}({}){arrow} {{", text.join(", ")));
        self.indent = 1;
        self.ret = Some(ret);
        self.left = 1 + self.r.below(7);
        while self.left > 0 {
            self.statement(2);
        }
        if let Some(ty) = ret {
            let e = self.expr(ty, 3);
            self.line(&format!("return {e}"));
        }
        self.indent = 0;
        self.line("}");
        self.names.clear();
        self.functions.push(Function { name: format!("f{i}"), params, ret });
    }

    // --- values ---------------------------------------------------------------------------------

    fn number(&mut self, ty: &str) -> String {
        let bits = bits(ty);
        let (low, high) = if ty.starts_with('i') {
            (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1)
        } else {
            (0, (1i64 << bits) - 1)
        };
        let n = match self.r.below(8) {
            0 => low,
            1 => high,
            2 => 1 << self.r.below(bits as usize - 1),
            3 | 4 => self.r.below(12) as i64,
            5 if low < 0 => -1 - self.r.below(12) as i64,
            _ => low + ((self.r.below(1 << 30) as i64) << 4) % (high - low + 1),
        };
        n.to_string()
    }

    fn index(&mut self, mask: usize, depth: usize) -> String {
        if self.r.one_in(3) {
            return self.r.below(mask + 1).to_string();
        }
        let ty = *self.r.pick(&["u8", "u8", "u16", "u32"]);
        format!("{} & {mask}", self.expr(ty, depth))
    }

    /// A struct: a variable, an element, or through a pointer. With the text that goes before a field.
    fn structure(&mut self, depth: usize) -> (String, &'static str) {
        let pointers: Vec<String> = self.names.iter().filter(|n| n.ty == "*S").map(|n| n.text.clone()).collect();
        match self.r.below(4) {
            0 => ("one".into(), "."),
            1 | 2 if !pointers.is_empty() => (self.r.pick(&pointers).clone(), "->"),
            _ => (format!("ss[{}]", self.index(3, depth)), "."),
        }
    }

    /// Something of type `ty` that can be read, and written if `write`.
    fn place(&mut self, ty: &'static str, write: bool, depth: usize) -> String {
        let mut choices: Vec<String> =
            self.names.iter().filter(|n| n.ty == ty && !(write && n.fixed)).map(|n| n.text.clone()).collect();
        choices.extend(choices.clone());
        choices.push(format!("g{ty}"));
        let field = match ty {
            "u8" => ["a", "c"][self.r.below(2)],
            "i16" => "b",
            "u32" => "d",
            "i8" => "e",
            "bool" => "f",
            _ => "",
        };
        match self.r.below(4) {
            0 if ty != "bool" => {
                let array = if !write && self.r.one_in(3) { "t" } else { "v" };
                format!("{array}{ty}[{}]", self.index(7, depth))
            }
            1 if !field.is_empty() => {
                let (s, dot) = self.structure(depth);
                let last = if field == "c" { format!("[{}]", self.index(3, depth)) } else { String::new() };
                format!("{s}{dot}{field}{last}")
            }
            _ => self.r.pick(&choices).clone(),
        }
    }

    fn expr(&mut self, ty: &'static str, depth: usize) -> String {
        if depth == 0 || self.r.one_in(5) {
            if self.r.one_in(4) {
                return if ty == "bool" { ["true", "false"][self.r.below(2)].into() } else { self.typed_number(ty) };
            }
            return self.place(ty, false, 0);
        }
        let depth = depth - 1;
        if self.r.one_in(6) {
            let able: Vec<usize> = (0..self.functions.len()).filter(|i| self.functions[*i].ret == Some(ty)).collect();
            if !able.is_empty() {
                let f = *self.r.pick(&able);
                return self.call(f, depth);
            }
        }
        if ty == "bool" {
            return match self.r.below(6) {
                0 => format!("!{}", self.atom("bool", depth)),
                1 | 2 => {
                    let op = ["&&", "||"][self.r.below(2)];
                    format!("({} {op} {})", self.atom("bool", depth), self.atom("bool", depth))
                }
                _ => {
                    let of = *self.r.pick(&NUMBERS);
                    let op = *self.r.pick(&["==", "!=", "<", "<=", ">", ">="]);
                    let right = self.right(of, depth);
                    format!("({} {op} {right})", self.atom(of, depth))
                }
            };
        }
        let mask = bits(ty) - 1;
        match self.r.below(14) {
            0 => format!("-{}", self.atom(ty, depth)),
            1 => format!("~{}", self.atom(ty, depth)),
            2 | 3 => {
                let from = self.ty();
                format!("({} as {ty})", self.atom(from, depth))
            }
            4 => {
                let op = ["/", "%"][self.r.below(2)];
                let by = if self.r.one_in(2) {
                    let n = self.number(ty);
                    if n == "0" {
                        "7".into()
                    } else {
                        n
                    }
                } else {
                    format!("({} | 1)", self.atom(ty, depth))
                };
                format!("({} {op} {by})", self.atom(ty, depth))
            }
            5 | 6 => {
                let op = ["<<", ">>"][self.r.below(2)];
                let by = if self.r.one_in(2) {
                    self.r.below(mask as usize + 1).to_string()
                } else {
                    format!("({} & {mask})", self.atom(ty, depth))
                };
                format!("({} {op} {by})", self.atom(ty, depth))
            }
            _ => {
                let op = *self.r.pick(&["+", "+", "-", "-", "*", "&", "|", "^"]);
                let right = self.right(ty, depth);
                format!("({} {op} {right})", self.atom(ty, depth))
            }
        }
    }

    fn typed_number(&mut self, ty: &str) -> String {
        format!("({} as {ty})", self.number(ty))
    }

    /// An expression that needs no parentheses.
    fn atom(&mut self, ty: &'static str, depth: usize) -> String {
        let e = self.expr(ty, depth);
        if e.starts_with(['-', '~', '!']) {
            format!("({e})")
        } else {
            e
        }
    }

    fn right(&mut self, ty: &'static str, depth: usize) -> String {
        if self.r.one_in(3) {
            self.number(ty)
        } else {
            self.atom(ty, depth)
        }
    }

    fn call(&mut self, f: usize, depth: usize) -> String {
        let params = self.functions[f].params.clone();
        let mut args = Vec::new();
        for ty in params {
            args.push(if ty == "*S" { self.pointer(depth) } else { self.expr(ty, depth.min(1)) });
        }
        format!("{}({})", self.functions[f].name, args.join(", "))
    }

    fn pointer(&mut self, depth: usize) -> String {
        match self.structure(depth) {
            (s, "->") => s,
            (s, _) => format!("&{s}"),
        }
    }

    // --- statements -----------------------------------------------------------------------------

    fn body(&mut self, depth: usize) {
        let names = self.names.len();
        self.indent += 1;
        for _ in 0..1 + self.r.below(3) {
            self.statement(depth);
        }
        self.indent -= 1;
        self.names.truncate(names);
    }

    fn looped(&mut self, depth: usize) {
        self.loops += 1;
        self.body(depth);
        self.loops -= 1;
        self.line("}");
    }

    fn statement(&mut self, depth: usize) {
        self.left = self.left.saturating_sub(1);
        // at most two loops in one another, to end in good time
        let choice = self.r.below(if depth == 0 { 11 } else { 18 });
        match choice {
            0..=4 => {
                let ty = self.ty();
                let to = self.place(ty, true, 1);
                let e = self.expr(ty, 3);
                self.line(&format!("{to} = {e}"));
            }
            5 | 6 => {
                let ty = *self.r.pick(&NUMBERS);
                let to = self.place(ty, true, 1);
                let op = *self.r.pick(&["+", "-", "*", "&", "|", "^", "+", "-"]);
                let e = self.right(ty, 2);
                self.line(&format!("{to} {op}= {e}"));
            }
            7 | 8 => {
                let ty = if self.r.one_in(5) { "*S" } else { self.ty() };
                let e = if ty == "*S" { self.pointer(1) } else { self.expr(ty, 3) };
                let name = self.name("l");
                self.line(&format!("let {name}: {ty} = {e}"));
                self.names.push(Name { text: name.clone(), ty, fixed: false });
                if self.r.one_in(6) && NUMBERS.contains(&ty) {
                    // one that lives in memory
                    let p = self.name("q");
                    self.line(&format!("let {p} = &{name}"));
                    let e = self.expr(ty, 1);
                    self.line(&format!("*{p} = {e}"));
                }
            }
            9 => {
                if self.functions.is_empty() {
                    return;
                }
                let f = self.r.below(self.functions.len());
                let call = self.call(f, 2);
                self.line(&call);
            }
            10 => {
                let (to, dot) = self.structure(1);
                let to = if dot == "->" { format!("*{to}") } else { to };
                if self.r.one_in(2) {
                    let (from, dot) = self.structure(1);
                    let from = if dot == "->" { format!("*{from}") } else { from };
                    self.line(&format!("{to} = {from}"));
                } else {
                    let list: Vec<String> = (0..4).map(|_| self.expr("u8", 1)).collect();
                    let (a, b, d, e, f) = (
                        self.expr("u8", 2),
                        self.expr("i16", 2),
                        self.expr("u32", 2),
                        self.expr("i8", 1),
                        self.expr("bool", 1),
                    );
                    self.line(&format!(
                        "{to} = S {{ b: {b}, a: {a}, c: [{}], e: {e}, d: {d}, f: {f} }}",
                        list.join(", ")
                    ));
                }
            }
            11..=13 => {
                let cond = self.expr("bool", 3);
                self.line(&format!("if {cond} {{"));
                self.body(depth - 1);
                if self.r.one_in(2) {
                    self.line("} else {");
                    self.body(depth - 1);
                }
                self.line("}");
            }
            14 if self.loops < 2 => {
                let name = self.name("n");
                let names = self.names.len();
                let (range, ty) = match self.r.below(4) {
                    0 => (format!("{}..{}", self.r.below(3), self.r.below(9)), "u8"),
                    1 => (format!("{}..256", 250 + self.r.below(5)), "u8"),
                    2 => (format!("-3 as i16..({} & 7)", self.expr("i16", 1)), "i16"),
                    _ => (format!("0..({} & 7)", self.expr("u32", 1)), "u32"),
                };
                self.line(&format!("for {name} in {range} {{"));
                self.names.push(Name { text: name, ty, fixed: true });
                self.looped(depth - 1);
                self.names.truncate(names);
            }
            15 if self.loops < 2 => {
                let name = self.name("e");
                let names = self.names.len();
                self.line(&format!("for {name} in ss {{"));
                self.names.push(Name { text: name, ty: "*S", fixed: true });
                self.looped(depth - 1);
                self.names.truncate(names);
            }
            16 if self.loops < 2 => {
                let name = self.name("w");
                let names = self.names.len();
                let (start, end) = (self.r.below(4), self.r.below(9));
                self.line(&format!("let {name}: u8 = {start}"));
                self.names.push(Name { text: name.clone(), ty: "u8", fixed: true });
                let more = if self.r.one_in(3) { format!(" && {}", self.atom("bool", 1)) } else { String::new() };
                self.line(&format!("while {name} < {end}{more} {{"));
                self.indent += 1;
                self.line(&format!("{name} += 1"));
                self.indent -= 1;
                self.looped(depth - 1);
                // still in reach after the loop, unlike what the loop declared
                self.names.truncate(names + 1);
            }
            _ => {
                let cond = self.expr("bool", 2);
                let word = match self.ret {
                    _ if self.loops > 0 => ["break", "continue"][self.r.below(2)].to_string(),
                    Some(Some(ty)) => format!("return {}", self.expr(ty, 2)),
                    Some(None) => "return".into(),
                    None => return,
                };
                self.line(&format!("if {cond} {{ {word} }}"));
            }
        }
    }
}
