//! The Neo Geo test programs in tests/vm/neogeo: each ends with $600D at $100000, on both models.

mod common;

use common::{repo, PASS};
use necro_vm::mem::be16;
use necro_vm::neogeo::lspc::render::picture;
use necro_vm::neogeo::timing::{CARD_WAIT, P1_WAIT, P2_WAIT, TICKS_PER_FRAME};
use necro_vm::neogeo::{Breakpoint, Model, NeoGeo, Options, Region, Roms};
use necro_vm::{fnv64, Machine, Stop, Trace, FNV_START};
use necroassembler::source::StdFs;
use necroassembler::{assembler_for, Output};

const MODELS: [Model; 2] = [Model::Aes, Model::Mvs];

fn assemble(name: &str) -> Output {
    let path = repo("tests/vm/neogeo").join(name).with_extension("s");
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let fs = StdFs { include_paths: vec![path.parent().unwrap().to_path_buf()] };
    assembler_for("neogeo", &fs).unwrap().assemble_source(&path.to_string_lossy(), &src).unwrap_or_else(|f| {
        panic!("{name}:\n{}", f.diagnostics.iter().map(|d| d.render(&f.files)).collect::<Vec<_>>().join("\n"))
    })
}

fn machine(o: &Output, model: Model) -> NeoGeo {
    NeoGeo::new(&o.bytes, Options { model, region: Region::Us, dips: None }, Roms::default()).unwrap()
}

/// Runs until the program leaves a result, at most `frames` frames; a stop is a failure.
fn finish(m: &mut NeoGeo, name: &str, frames: u64) {
    let mut t = Trace::default();
    let end = m.cycle() + frames * TICKS_PER_FRAME;
    while m.cycle() < end && be16(&m.sys.ram, 0) == 0 {
        m.tick(&mut t);
        if let Some(s) = m.take_stop() {
            panic!("{name} on {} at ${:06X}, cycle {}: {s:?}", m.sys.opts.model.name(), m.cpu.ird_pc, m.cycle());
        }
    }
}

fn result(m: &NeoGeo, at: usize) -> u16 {
    be16(&m.sys.ram, 0x10 + at)
}

/// Runs `name` on both models and checks that it passes.
fn passes(name: &str, frames: u64) -> [NeoGeo; 2] {
    let o = assemble(name);
    MODELS.map(|model| {
        let mut m = machine(&o, model);
        finish(&mut m, name, frames);
        assert_eq!(be16(&m.sys.ram, 0) as u32, PASS, "{name} on {}: the check that failed", model.name());
        m
    })
}

#[test]
fn map() {
    passes("map", 60);
}

/// The bank's register is all of $200000-$2FFFFF, on the odd half of the bus only.
#[test]
fn the_bank_takes_a_word_or_an_odd_byte() {
    // each program sets bank 2 and then writes 0 its own way
    for (write, bank) in [("move.w #0,$200000", 0), ("move.b #0,$2B92F1", 0), ("move.b #0,$200000", 1)] {
        let src = format!(
            " dc.l $10F300,$C00402\n .org $100\n     .cartridge start\nstart: move.w #1,$200000\n {write}\n \
             move.w #1,$100000\n.done: bra.s .done\n .prom 1\n dc.w 0\n .prom 2\n dc.w 1"
        );
        let fs = StdFs { include_paths: vec![] };
        let asm = assembler_for("neogeo", &fs).unwrap();
        let mut m =
            machine(&asm.assemble_source("bank.s", &src).unwrap_or_else(|f| panic!("{:?}", f.diagnostics)), Model::Aes);
        finish(&mut m, write, 60);
        assert_eq!((be16(&m.sys.ram, 0), m.sys.cart.bank), (1, bank), "{write}");
    }
}

/// The clocks from the retirement of the instruction at `from` to that of the one at `to`.
fn clocks(m: &mut NeoGeo, o: &Output, from: &str, to: &str) -> u64 {
    let at = |n: &str| Some(o.symbols.iter().find(|s| s.0 == n).unwrap_or_else(|| panic!("no {n}")).1 as u32);
    let mut t = Trace::default();
    let mut start = 0;
    for _ in 0..TICKS_PER_FRAME * 20 {
        m.tick(&mut t);
        if m.retired() == at(from) {
            start = m.cycle();
        }
        if m.retired() == at(to) {
            return m.cycle() - start;
        }
    }
    panic!("never at {to}");
}

#[test]
fn waits() {
    let o = assemble("waits");
    let mut m = machine(&o, Model::Aes);
    // a NOP is one fetch: 4 clocks and the memory's waits
    assert_eq!(clocks(&mut m, &o, "p1_from", "p1_to"), 32 * (4 + P1_WAIT as u64));
    assert_eq!(clocks(&mut m, &o, "p2_from", "p2_to"), 32 * (4 + P2_WAIT as u64));
    assert_eq!(clocks(&mut m, &o, "ram_from", "ram_to"), 32 * 4);
    // TST.W with a long address is 16 clocks, and the NOP after it 4
    assert_eq!(clocks(&mut m, &o, "card_from", "card_to"), 20 + CARD_WAIT as u64);
    assert_eq!(clocks(&mut m, &o, "data_from", "data_to"), 20);
}

#[test]
fn irq() {
    passes("irq", 80);
}

#[test]
fn pads() {
    let o = assemble("pads");
    for model in MODELS {
        let mut m = machine(&o, model);
        m.input(0, 1 << 0 | 1 << 4 | 1 << 8);
        m.input(1, 1 << 3 | 1 << 7 | 1 << 9);
        finish(&mut m, "pads", 60);
        assert_eq!(be16(&m.sys.ram, 0) as u32, PASS, "on {}", model.name());
        let mvs = model == Model::Mvs;
        let (b, sys) = if mvs { (0xF6, 0xBF) } else { (0x76, 0xFF) };
        assert_eq!(result(&m, 2) >> 8, b, "REG_STATUS_B");
        assert_eq!(result(&m, 2) & 0x3F, 0x3F, "REG_STATUS_A: no coin");
        assert_eq!(result(&m, 4), sys << 8 | 0xFF, "REG_SYSTYPE and REG_DIPSW");
    }
}

#[test]
fn bios_calls() {
    let o = assemble("bios_calls");
    for model in MODELS {
        let mut m = machine(&o, model);
        let mvs = model == Model::Mvs;
        finish(&mut m, "bios_calls", 60);
        assert_eq!(be16(&m.sys.ram, 0), 0, "on {}: a check failed", model.name());
        if mvs {
            m.input(2, 1);
            finish(&mut m, "bios_calls", 2);
            m.input(2, 0);
            finish(&mut m, "bios_calls", 2);
        }
        m.input(0, 1 << 8);
        finish(&mut m, "bios_calls", 3);
        assert_eq!(be16(&m.sys.ram, 0) as u32, PASS, "on {}", model.name());
        let asked: Vec<u8> = (0x100..0x103).map(|a| m.sys.ram.read8(a)).collect();
        assert_eq!(asked, if mvs { [0, 2, 3] } else { [0, 2, 0] });
        assert_eq!(m.sys.ram.read8(0x10A), 1, "player 1 asked");
    }
}

#[test]
fn vram() {
    passes("vram", 60);
}

#[test]
fn palette() {
    passes("palette", 60);
}

#[test]
fn raster() {
    for m in passes("raster", 60) {
        assert_eq!(result(&m, 0), 264);
    }
}

#[test]
fn timer() {
    passes("timer", 80);
}

#[test]
fn autoanim() {
    passes("autoanim", 80);
}

#[test]
fn z80_banks() {
    passes("z80_banks", 80);
}

#[test]
fn sound_cmd() {
    passes("sound_cmd", 80);
}

#[test]
fn ym_timers() {
    for m in passes("ym_timers", 80) {
        // turns of 66 clocks of the YM2610: 512 samples of 144 are 1117, 256 are 558, less the flag's reset
        // (where in a turn the flag comes up is a turn either way)
        let (a, b) = (result(&m, 0), result(&m, 2));
        assert!((1113..=1114).contains(&a) && b == 555, "{a} {b}");
    }
}

// Their sound is compared with MAME's by tools/vm/compare.py --target neogeo --wav

#[test]
fn ssg() {
    passes("ssg", 80);
}

#[test]
fn fm() {
    passes("fm", 80);
}

#[test]
fn adpcm_a() {
    passes("adpcm_a", 80);
}

#[test]
fn mix() {
    passes("mix", 80);
}

#[test]
fn adpcm_b() {
    passes("adpcm_b", 80);
}

/// The scenes' pictures, looked at and the same in MAME (tools/vm/compare.py --target neogeo --picture).
#[test]
fn pictures() {
    let mut wrong = vec![];
    for (name, hash) in [
        ("sprites", 5418984271912362603),
        ("chain", 10935513818342413981),
        ("shrink", 1022968762352940558),
        ("limit", 4136485166615725220),
        ("fix", 3286921446698119303),
    ] {
        for m in passes(name, 60) {
            let now = fnv64(FNV_START, &picture(m.sys.lspc.frame_buffer.bytes()));
            if now != hash {
                wrong.push(format!("{name} on {}: {now}", m.sys.opts.model.name()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The picture's pixel at (x, y).
fn pixel(m: &NeoGeo, x: usize, y: usize) -> [u8; 3] {
    let p = picture(m.sys.lspc.frame_buffer.bytes());
    p[(y * 320 + x) * 3..][..3].try_into().unwrap()
}

fn frames(m: &mut NeoGeo, n: u64) {
    let mut t = Trace::default();
    let end = m.cycle() + n * TICKS_PER_FRAME;
    while m.cycle() < end {
        m.tick(&mut t);
    }
}

#[test]
fn the_latch_darkens_the_picture() {
    let [mut m, _] = passes("fix", 60);
    let before = pixel(&m, 160, 100);
    m.sys.latch.write(0x3A_0011);
    frames(&mut m, 2);
    assert_eq!(pixel(&m, 160, 100), before.map(|v| v / 2));
}

#[test]
fn sprites_dropped_stop_at_their_breakpoint() {
    let o = assemble("limit");
    let mut m = machine(&o, Model::Aes);
    m.breakpoints.push(Breakpoint::parse("spriteoverflow").unwrap());
    let mut t = Trace::default();
    let why = loop {
        m.tick(&mut t);
        if let Some(Stop::Breakpoint(why)) = m.take_stop() {
            break why;
        }
        assert!(m.cycle() < 60 * TICKS_PER_FRAME, "never");
    };
    // the table's later sprites aren't there yet: the 97th alone crosses the line
    assert!(why.contains("picture line"), "{why}");
}

#[test]
fn card() {
    use necro_vm::neogeo::card::INPUT_CARD;
    let o = assemble("card");
    for model in MODELS {
        let mut m = machine(&o, model);
        m.input(INPUT_CARD, 1);
        finish(&mut m, "card", 120);
        assert_eq!(be16(&m.sys.ram, 0) as u32, PASS, "on {}: the check that failed", model.name());
        assert_eq!(&m.sys.card.mem.bytes()[0x20..0x30], b"N\0E\0O\0-\0G\0E\0O\0\x80\0");
    }
}

#[test]
fn mvs_io() {
    let [_, m] = passes("mvs_io", 200);
    // four cycles of 64 Hz are 750,000 ticks: 976.6 lines
    assert!((976..=977).contains(&result(&m, 0)), "{}", result(&m, 0));
}

#[test]
fn watchdog() {
    use necro_vm::neogeo::timing::WATCHDOG_TICKS;
    let mut m = machine(&assemble("watchdog"), Model::Mvs);
    m.breakpoints.clear();
    finish(&mut m, "watchdog", 80);
    assert_eq!(be16(&m.sys.ram, 0) as u32, PASS);
    let turns = (result(&m, 0) as u64) << 16 | result(&m, 2) as u64;
    // as in MAME
    assert_eq!(turns, 38_619);
    assert!((WATCHDOG_TICKS / 42).abs_diff(turns) <= 2);
    // and on both, a program that stops writing REG_DIPSW is stopped at that breakpoint
    let src = " dc.l $10F300,$C00402\n .org $100\n .cartridge start\nstart: move.b d0,REG_DIPSW\n move.w #1,$100000\n\
               .done: bra.s .done\n";
    let fs = StdFs { include_paths: vec![] };
    let o = assembler_for("neogeo", &fs).unwrap().assemble_source("w.s", src);
    let o = o.unwrap_or_else(|f| panic!("{:?}", f.diagnostics));
    for model in MODELS {
        let mut m = machine(&o, model);
        finish(&mut m, "w", 60);
        let (from, mut t) = (m.cycle(), Trace::default());
        let why = loop {
            m.tick(&mut t);
            if let Some(why) = m.take_stop() {
                break why;
            }
        };
        assert!(matches!(&why, Stop::Breakpoint(w) if w.contains("watchdog")), "{why:?}");
        let ticks = m.cycle() - from;
        assert!((WATCHDOG_TICKS - 40..WATCHDOG_TICKS).contains(&ticks), "{ticks}");
        // the machine starts over: work RAM is cleared, then the program runs again
        m.breakpoints.clear();
        (0..500_000).for_each(|_| m.tick(&mut t));
        assert_eq!(be16(&m.sys.ram, 0), 0);
        finish(&mut m, "w again", 60);
    }
}

/// The answers no document gives are MAME's (tools/vm/compare.py).
#[test]
fn edges() {
    for m in passes("edges", 80) {
        let got: Vec<u8> = (0x10..0x1C).map(|a| m.sys.ram.read8(a)).collect();
        assert_eq!(got, [0, 0, 0, 0x80, 0, 0x80, 0, 1, 2, 2, 2, 2]);
    }
}
