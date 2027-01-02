//! Source that is being typed is wrong most of the time. Whatever it is, the compiler must answer with
//! errors that point into it, and never crash.

use necroassembler::source::NoFs;

/// A small generator, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn pieces(source: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    let kind = |c: char| {
        if c.is_alphanumeric() || c == '_' || c == '$' {
            0
        } else if c == ' ' {
            1
        } else {
            2
        }
    };
    for (i, c) in source.char_indices().skip(1) {
        let before = source[from..].chars().next().unwrap();
        if kind(c) != kind(before) || kind(c) == 2 {
            out.push(&source[from..i]);
            from = i;
        }
    }
    out.push(&source[from..]);
    out
}

#[test]
fn mangled_programs_give_errors() {
    let programs = [
        ("genesis", include_str!("programs/sprite.ghoul")),
        ("amiga", include_str!("programs/copper.ghoul")),
        ("nes", include_str!("programs/nes_start.ghoul")),
        ("gameboy", include_str!("programs/ghost.gameboy.ghoul")),
    ];
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let all: Vec<&str> = programs.iter().flat_map(|p| pieces(p.1)).collect();
    let (mut failed, mut passed) = (0, 0);
    for round in 0..8000 {
        let (target, source) = programs[round / 2 % 4];
        // half as they are typed, cut short; half with pieces changed
        let mut list = pieces(source);
        if round % 2 == 0 {
            list.truncate(random.below(list.len()));
        }
        for _ in 0..random.below(4) {
            if list.is_empty() {
                break;
            }
            let at = random.below(list.len());
            match random.below(3) {
                0 => drop(list.remove(at)),
                1 => list.insert(at, all[random.below(all.len())]),
                _ => list[at] = all[random.below(all.len())],
            }
        }
        let mangled = list.concat();
        let lines = mangled.lines().count().max(1) as u32;
        // a panic shows the source
        let result = std::panic::catch_unwind(|| ghoul::check("t.ghoul", &mangled, target, &[], &NoFs).map(|_| ()));
        match result.unwrap_or_else(|_| panic!("round {round} crashed on {target}:\n{mangled}")) {
            Ok(()) => passed += 1,
            Err(f) => {
                failed += 1;
                assert!(!f.diagnostics.is_empty(), "round {round}: no error for\n{mangled}");
                for d in &f.diagnostics {
                    assert!(
                        (1..=lines + 1).contains(&d.span.line) && !d.message.is_empty(),
                        "round {round}: {d}\n{mangled}"
                    );
                }
            }
        }
    }
    assert!(failed > 4000 && passed > 100, "{failed} failed, {passed} passed");
}
