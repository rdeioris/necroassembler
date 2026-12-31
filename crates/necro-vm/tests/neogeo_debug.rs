//! Every kind of the Neo Geo's breakpoints stops a program (but `irq:3`: the system ROM acknowledges the reset's
//! interrupt before a cartridge runs), and the lines under a stop are the source's.

mod common;

use common::repo;
use necro_vm::neogeo::{Model, NeoGeo, Options, Roms};
use necro_vm::session::{Line, Session};
use necroassembler::source::StdFs;
use necroassembler::{assembler_for, Output};

fn assemble(name: &str, src: &str) -> Output {
    let fs = StdFs { include_paths: vec![repo("tests/vm/neogeo")] };
    assembler_for("neogeo", &fs).unwrap().assemble_source(name, src).unwrap_or_else(|f| {
        panic!("{name}:\n{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n"))
    })
}

fn program(name: &str) -> Output {
    let path = repo("tests/vm/neogeo").join(name).with_extension("s");
    assemble(&path.to_string_lossy(), &std::fs::read_to_string(&path).unwrap())
}

/// A session, its source lines those of the listing.
fn session(o: &Output, model: Model) -> Session<NeoGeo> {
    let m = NeoGeo::new(&o.bytes, Options { model, ..Options::default() }, Roms::default()).unwrap();
    let lines: Vec<Line> = (o.listing.iter().filter(|e| e.cpu.is_none()))
        .map(|e| Line {
            file: o.files[e.span.file as usize].clone(),
            line: e.span.line,
            address: e.address as u32,
            offset: e.offset as u32,
            length: e.len as u32,
            origin: None,
        })
        .collect();
    Session::new(m, &lines)
}

/// Where `s` stops with the one breakpoint `b`, within 40 frames.
fn stop(s: &mut Session<NeoGeo>, b: &str) -> String {
    s.set_breakpoints(&[b.to_string()]).unwrap();
    s.run(40 * 202_752)
}

#[test]
fn the_other_roms_data_takes_no_line_of_the_code_in_ram() {
    let src = " .vrom\n .fill $100010,1\n .prom\n dcb.l 64,0\n .cartridge 0\n .logical $100000\nram: nop\n .endlogical";
    let s = session(&assemble("main.s", src), Model::Aes);
    assert_eq!(s.line_of(necro_vm::neogeo::debuggable::RAM_KEY | 0x10_0000).map(|l| l.1), Some(7));
}

#[test]
fn a_timer_never_loaded_never_ends() {
    let mut s = session(&program("fix"), Model::Aes);
    let r = stop(&mut s, "timer");
    assert!(r.contains("\"stop\":null"), "{r}");
}

#[test]
fn the_systems_rom_loads_the_games_settings() {
    let src = " dc.l $10F300,$C00402\n dcb.l 62,start\n .cartridge start\n .cartridge_dips_us dips\nstart: move.b d0,$300001\n bra.s start\n\
        dips: dc.b \"GAME            \",$01,$30,$FF,$FF,$05,$FF,$24,$02,$13,0,0,0,0,0,0,0";
    for model in [Model::Aes, Model::Mvs] {
        let mut s = session(&assemble("main.s", src), model);
        s.run(40 * 202_752);
        let got: Vec<u8> = (0..16).map(|k| s.t.m.peek(0x10_FD84 + k)).collect();
        assert_eq!(got, [1, 0x30, 0xFF, 0xFF, 5, 0xFF, 2, 0, 1, 0, 0, 0, 0, 0, 0, 0], "{model:?}");
    }
}

#[test]
fn every_breakpoint_hits() {
    // the program, the breakpoint, and what the stop says
    let cases: &[(&str, &[(&str, &str)])] = &[
        ("irq", &[("irq:1", "level 1 interrupt taken"), ("irq:2", "level 2")]),
        ("timer", &[("timer", "the timer reached zero")]),
        ("limit", &[("spriteoverflow", "sprites on picture line"), ("vram:8200-83FF", "VRAM $82")]),
        ("map", &[("bank", "P ROM bank"), ("read:100000-10FFFF", "read at 10"), ("write:100000", "write at 100000")]),
        ("palette", &[("latch:PALBANK1", "REG_PALBANK1 written"), ("lspcreg:00", "video register $3C0000 written")]),
        ("bios_calls", &[("bios:SYSTEM_IO", "system call SYSTEM_IO")]),
        ("z80_banks", &[("z80bank", "the Z80 chose bank"), ("z80pc:0000", "Z80 breakpoint at $0000")]),
        (
            "sound_cmd",
            &[
                ("soundcmd", "to the Z80"),
                ("nmi", "the Z80 took the NMI"),
                ("reply", "the Z80 replied"),
                ("z80write:F800-FFFF", "the Z80 wrote $F"),
                ("z80read:0000-FFFF", "the Z80 read $"),
                ("z80step", "Z80 step"),
            ],
        ),
        ("fm", &[("fmkey", "FM 1 key on"), ("fmkey:2", "FM 2 key on"), ("ymreg:028", "register $28 of A")]),
        ("adpcm_a", &[("adpcma", "ADPCM-A 1 started"), ("sampleend:1", "ADPCM-A 1 ended")]),
        ("adpcm_b", &[("adpcmb", "ADPCM-B started"), ("sampleend", "ADPCM-B ended")]),
    ];
    std::thread::scope(|scope| {
        for (name, list) in cases {
            scope.spawn(move || {
                let o = program(name);
                for (b, want) in *list {
                    let got = stop(&mut session(&o, Model::Mvs), b);
                    assert!(got.contains(r#""kind":"breakpoint""#) && got.contains(want), "{name}, {b}: {got}");
                }
            });
        }
    });
}

const HEAD: &str = " dc.l $10F300,$C00402\n .org $100\n .cartridge start\n";

#[test]
fn a_programs_mistakes_stop_it_from_the_start() {
    for (code, b, want) in [
        (" move.w $D80000,d0", "unmapped", "D80000"),
        (" lea $3C0000,a0\n move.w #$8200,(a0)\n move.w 2(a0),d0", "vramfast", "VRAM"),
        (" illegal", "exception", "illegal instruction at"),
        (" divu.w #0,d0", "exception", "division by zero at"),
    ] {
        let o = assemble("a.s", &format!("{HEAD}start: nop\n{code}\n.done: move.b d0,REG_DIPSW\n bra.s .done\n"));
        let got = stop(&mut session(&o, Model::Aes), b);
        assert!(got.contains(want), "{b}: {got}");
        if b != "exception" {
            // on without being asked for
            let got = session(&o, Model::Aes).run(8_000_000);
            assert!(got.contains(want), "{b}, on from the start: {got}");
        }
    }
}

/// Lines of the first megabyte, of two banks at one address, and of code copied to work RAM: each stops at its own.
#[test]
fn line_breakpoints_know_the_banks_and_the_ram() {
    let src = format!(
        "{HEAD}start:\n lea copy,a0\n lea $101000,a1\n moveq #7,d0\n.next: move.w (a0)+,(a1)+\n dbra d0,.next\n \
         jsr $101000\n move.w #0,$200000\n jsr bank1\n move.w #1,$200000\n jsr bank2\n.done: move.b d0,REG_DIPSW\n bra.s .done\n\
         copy:\n .phase $101000\n nop\n moveq #5,d1\n rts\n .dephase\n .prom 1\nbank1: nop\n moveq #1,d2\n rts\n \
         .prom 2\nbank2: nop\n moveq #2,d2\n rts\n"
    );
    let o = assemble("a.s", &src);
    let line = |text: &str| 1 + src.lines().position(|l| l.contains(text)).unwrap() as u32;
    let entry = |n: u32| o.listing.iter().find(|e| e.span.line == n && e.len > 0).unwrap();
    for (text, d2, pc) in [("moveq #1,d2", 1, 0x20_0002), ("moveq #2,d2", 2, 0x20_0002), ("moveq #5,d1", 0, 0x10_1002)]
    {
        let n = line(text);
        let e = entry(n);
        let ram = (0x10_0000..0x20_0000).contains(&e.address);
        let b = if ram { format!("pc:{:08X}", e.address) } else { format!("rom:{:06X}", e.offset) };
        let mut s = session(&o, Model::Aes);
        let got = stop(&mut s, &b);
        assert!(got.contains(r#""kind":"breakpoint""#), "{b}: {got}");
        assert_eq!((s.t.m.cpu.retired, s.t.m.cpu.d[2] & 0xFF), (Some(pc), d2), "{text}");
        let state = s.state();
        assert!(state.contains(&format!(r#""line":{n}"#)), "{text}: line {n} isn't in {}", &state[..1200]);
        let got = stop(&mut s, &b);
        assert!(got.contains(r#""stop":null"#), "{text}: once only: {got}");
    }
}
