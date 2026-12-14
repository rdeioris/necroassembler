//! Every C64 example assembles into a PRG the machine runs for 60 frames without a stop, to its
//! recorded RAM and frame; and badlines.s's FLD moves the text down by its frame's count of lines.

mod common;

use common::{assemble_for, repo};
use necro_vm::c64::timing::{BORDER_LEFT, FIRST_X, FRAME_WIDTH, X_WRAP};
use necro_vm::c64::{Roms, C64};
use necro_vm::{Machine, Trace};

/// The examples' file names, from examples/c64.
fn examples() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/c64"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    names
}

fn machine(name: &str) -> C64 {
    let prg = assemble_for("c64", &format!("examples/c64/{name}"));
    C64::new(&prg, Roms::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Runs `name` until `frames` frames have ended.
fn run(name: &str, frames: u64) -> C64 {
    let mut m = machine(name);
    let mut t = Trace::default();
    while m.bus.vic.frame_count < frames {
        m.tick(&mut t);
        assert!(m.take_stop().is_none(), "{name} stopped at cycle {}", m.cycle());
    }
    m
}

/// Each example's hash of its 64 KB of RAM and its frame once 60 frames have ended, recorded
/// 2026-12-14 after looking at each one's picture then (`necro-vm c64 X.prg --frames 60
/// --dump-frame X.ppm`), against its header comment:
/// - badlines.s: the 25 rows of "FLD: NO BADLINE, NO TEXT ROW. ROW $nn" in their colours, pushed
///   down by that frame's FLD lines, the gap above them the background's black, the border blue;
/// - bitmap.s: the frame, the two diagonals and the sine wave, each cell row in its own colour;
/// - input.s: the title, the 8x8 grid of the keys' characters (no key down), the caption and the
///   ball in the middle;
/// - raster.s: the three bars of colour lines across the blank screen's border;
/// - sid.s: the title on a black screen and border (ENV3 reads 0 until the SID has voices);
/// - sprites.s: the eight balls on the circle in their colours, sprites 0 (red) and 7 (white)
///   twice as wide and tall, sprite 5 (light green) over sprite 7 where they cross;
/// - text.s: the title, the coloured lines, the 256 screen codes in their two halves and the two
///   captions, in their colours, on dark grey in a black border.
const AFTER_60_FRAMES: [(&str, u64); 7] = [
    ("badlines.s", 18178914206024522062),
    ("bitmap.s", 4672944673755690962),
    ("input.s", 13295262886721423068),
    ("raster.s", 10399648467689713818),
    ("sid.s", 6710185127712974519),
    ("sprites.s", 1715633131880549787),
    ("text.s", 4956516244788571668),
];

#[test]
fn every_example_runs_60_frames_to_its_recorded_ram_and_frame() {
    let names = examples();
    let recorded: Vec<&str> = AFTER_60_FRAMES.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, recorded, "an example without a recorded hash, or one gone");
    let mut wrong = vec![];
    for (name, want) in AFTER_60_FRAMES {
        let m = run(name, 60);
        let h = necro_vm::fnv64(necro_vm::fnv64(necro_vm::FNV_START, m.bus.mem.ram.bytes()), m.bus.vic.frame.bytes());
        if h != want {
            wrong.push(format!("(\"{name}\", {h}),"));
        }
    }
    assert!(wrong.is_empty(), "hashes changed:\n{}", wrong.join("\n"));
}

/// badlines.s: the raster IRQ on line $2E keeps YSCROLL off the line for N lines (N from its
/// bounce table, in $03), so the first badline, and the first text row, is the first line from
/// $2E + N (and $30, where badlines may begin) whose low 3 bits are 3. Above it the window shows
/// the idle state's $3FFF byte, 0 here: the background, black.
#[test]
fn badlines_s_moves_the_text_down_by_its_fld_lines() {
    let mut m = machine("badlines.s");
    let mut t = Trace::default();
    while m.bus.vic.frame_count < 3 {
        m.tick(&mut t);
    }
    let mut distances = std::collections::BTreeSet::new();
    for _ in 0..64 {
        let f = m.bus.vic.frame_count;
        let (mut n, mut first) = (None, None);
        while m.bus.vic.frame_count == f {
            let line = m.bus.vic.line;
            if (line, m.bus.vic.cycle) == (0x2E, 1) {
                n = Some(m.bus.mem.ram.read8(0x03) as u16);
            }
            m.tick(&mut t);
            if m.bus.vic.badline && first.is_none() {
                first = Some(line);
            }
        }
        let n = n.unwrap();
        let want = ((0x2E + n).max(0x30)..).find(|l| l & 7 == 3).unwrap();
        assert_eq!(first, Some(want), "{n} FLD lines");
        let frame = m.bus.vic.frame.bytes();
        let left = ((BORDER_LEFT[1] + X_WRAP - FIRST_X) % X_WRAP) as usize;
        let window = |l: u16| &frame[l as usize * FRAME_WIDTH + left..][..320];
        assert!((0x33..want).all(|l| window(l).iter().all(|&p| p == 0)), "{n} FLD lines: the gap");
        assert!((want..want + 8).any(|l| window(l).iter().any(|&p| p != 0)), "{n} FLD lines: the text");
        distances.insert(n);
    }
    assert!(distances.len() >= 25, "it bounces: {distances:?}");
}
