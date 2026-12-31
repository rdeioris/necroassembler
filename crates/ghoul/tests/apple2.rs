//! Compiled programs on necro-vm's Apple II+.

mod common;

use common::*;
use necro_vm::apple2::Apple2;
use necro_vm::{fnv64, Machine, Trace, FNV_START};

fn run(bin: &[u8], what: &str, until: impl Fn(&Apple2) -> bool) -> Apple2 {
    let mut m = Apple2::new(bin, None, None).unwrap();
    let mut t = Trace::default();
    while !until(&m) {
        m.tick(&mut t);
        assert!(m.take_stop().is_none() && m.halted().is_none(), "{what}: stopped at cycle {}", m.cycle());
        assert!(m.bus.video.frame_count < 500, "{what}: goes on for too long");
    }
    m
}

/// The variables start at $6000.
#[test]
fn a_program_runs() {
    let source = "let big: [u16; 200]\nlet result: u16 @ $5000\nfn main() { result = 0\nlet s: u16 = 0\n\
                  for i in 0..200 { big[i] = i as u16 * i as u16 }\nfor e in big { s += *e }\n\
                  if s == 25260 && &big[0] as addr == $6000 as addr { result = 0x600D } else { result = 1 }\nwhile true {} }";
    let result = |m: &Apple2| u16::from_le_bytes([m.peek(0x5000), m.peek(0x5001)]);
    let m = run(&build(source, "apple2").bytes, source, |m| m.bus.video.frame_count == 30);
    assert_eq!(result(&m), PASS);
}

/// Hi-res page 1 is at $2000: a program that reaches it is told so, and is made all the same.
#[test]
fn a_program_over_the_hires_page() {
    let source = |n: usize| {
        format!(
            "let n: u8\nconst data: [u8; {n}] = asm {{ .fill {n},7 }}\nfn main() {{ n = data[n]\nwhile true {{}} }}"
        )
    };
    let o = build(&source(0x1700), "apple2");
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
    let o = build(&source(0x1800), "apple2");
    assert_eq!(o.warnings.len(), 1, "{:?}", o.warnings);
    assert!(o.warnings[0].message.contains("$1FFF"), "{:?}", o.warnings);
}

/// Hi-res graphics. Looked at on 2026-12-30: a frame around the screen and a parabola in it, its top a
/// white line and its sides dots of violet and green, the colours that lone dots have.
#[test]
fn plotted_curve() {
    let m = run(&program("plot.ghoul", "apple2").bytes, "plot.ghoul", |m| m.bus.video.frame_count == 400);
    let rgb = m.picture();
    dump("plot", 560, 192, &rgb);
    assert_eq!(fnv64(FNV_START, &rgb), 13009005348832100241);
}
