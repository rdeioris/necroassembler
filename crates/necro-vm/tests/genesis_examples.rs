//! Every Mega Drive example runs 31 frames with no stop, and draws what it drew when it was
//! checked (the hashes below; see each comment for how).
//!
//! 31 frames, not 3: the examples clear VRAM and build their tiles with the display off for the
//! first 4 to 11 frames, so at 3 every picture is still blank. The run ends as the VDP starts
//! frame 31: the frame buffer holds frame 30's picture (frames counted from 0) and frame 31's
//! line 0.
//!
//! How the pictures were checked: `NECRO_DUMP_FRAMES=1` writes each one to
//! `target/genesis-frames/<name>.ppm`; each was looked at, then compared with MAME 0.276's
//! snapshot of the same frame (`mame genesis`, a snapshot at the end of every frame, the ROM
//! padded to 128 KB): lines 1-223 pixel by pixel, the colours mapped one to one, and line 0 with
//! MAME's next frame.

mod common;

use common::assemble_for;
use necro_vm::genesis::Genesis;
use necro_vm::{fnv64, Lane, Machine, Trace, FNV_START};

/// The run ends as the VDP starts this frame.
const FRAMES: u64 = 31;

/// (example, hash of the frame buffer after `FRAMES` frames).
const EXPECTED: &[(&str, u64)] = &[
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees
    ("audio.s", 18266952661985324481),
    // checked against MAME's snapshot, 2026-12-08: all but 129 pixels agree, MAME's ball being one
    // step ahead (its sprite entry at F000h has y BAh and x E0h, B9h and DEh here), as for
    // sprites.s. Checked against BlastEm 1.0, 2026-12-08: work RAM, VRAM, CRAM and VSRAM agree
    // word for word after 31 frames (tools/vm/compare.py --target genesis --picture)
    ("bounce.s", 16021838586983096735),
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees with MAME's frame 29, not
    // 30. MAME does the start-up's 64 KB VRAM fill at once; here it takes one external slot a
    // byte (about 321 lines), so the program reaches its main loop a frame later and the
    // animation runs a frame behind MAME's. The rest of the start-up takes the same time in
    // both to within a few clocks (timed with MAME read taps at eight points)
    ("dma.s", 17009939551804458271),
    // with the DAC drum and the step display, 2026-12-10: every pixel agrees with MAME's snapshot;
    // work RAM, VRAM, CRAM and VSRAM agree with BlastEm 1.0's after 31 frames but for a stack word
    // (the step an interrupt lands on: the DAC loop's timing)
    ("fm.s", 8989762340156588203),
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees
    ("hscroll.s", 8961777158100775791),
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees
    ("input.s", 12295001585286858125),
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees
    ("interrupts.s", 15730237480580124459),
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees
    ("scroll.s", 4905758501214195289),
    // checked against MAME's snapshot, 2026-12-08: all but 346 pixels agree, MAME's picture being
    // one animation step ahead (its step at FF0000h reads 1Ch, 1Bh here): with DRAM refresh the
    // start-up takes a little longer. Checked against BlastEm 1.0, 2026-12-08: work RAM, VRAM,
    // CRAM and VSRAM agree word for word after 31 frames (tools/vm/compare.py --target genesis)
    ("sprites.s", 16107997880816244018),
    // checked against MAME's snapshot, 2026-12-08: every pixel agrees
    ("video.s", 5973504152266142647),
    // checked against MAME's snapshot, 2026-12-08: every pixel agreed but the step display's 93
    // (the two digits and the lit box), the Z80 being a stub then (step $00, box 0 lit, where
    // MAME's Z80 played the tune and showed step $03). 2026-12-10, the Z80 running: it plays the
    // tune and the display shows step $03 with box 3 lit; the picture differs from the stub's in
    // exactly those 93 pixels
    ("z80.s", 7430494653391338961),
];

/// The frame buffer as a PPM: each 3-bit level times 36, a shadow halving it, a highlight adding
/// half the range.
fn ppm(fb: &[u8]) -> Vec<u8> {
    let mut out = b"P6 320 240 255\n".to_vec();
    for w in fb.chunks(2) {
        let p = u16::from_be_bytes([w[0], w[1]]);
        let shade = p >> 9 & 3;
        for c in [p & 7, p >> 3 & 7, p >> 6 & 7] {
            let v = c as u32 * 36;
            out.push(match shade {
                1 => v / 2,
                2 => 126 + v / 2,
                _ => v,
            } as u8);
        }
    }
    out
}

/// Runs example `name` for `FRAMES` frames: `Some("name: hash")` if its picture changed.
fn run(name: &str, dump: bool) -> Option<String> {
    let mut g = Genesis::new(&assemble_for("genesis", &format!("examples/genesis/{name}"))).unwrap();
    let mut t = Trace::default();
    while g.sys.vdp.frame < FRAMES {
        g.tick(&mut t);
        if let Some(s) = g.take_stop() {
            panic!("{name}: {s:?}");
        }
        assert!(g.halted().is_none(), "{name}: {:?}", g.halted());
    }
    let fb = g.sys.vdp.frame_buffer.bytes();
    if dump {
        let dir = common::repo("target/genesis-frames");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name.replace(".s", ".ppm")), ppm(fb)).unwrap();
    }
    let hash = fnv64(FNV_START, fb);
    let want = EXPECTED.iter().find(|e| e.0 == name).unwrap_or_else(|| panic!("{name}: no expected picture")).1;
    (hash != want).then(|| format!("{name}: {hash}"))
}

#[test]
fn every_example_runs_and_draws_its_picture() {
    let dir = common::repo("examples/genesis");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".s") && n != "z80_sound.s") // z80.s's Z80 code, no ROM of its own
        .collect();
    names.sort();
    assert_eq!(names.len(), EXPECTED.len(), "an example without an expected picture");
    let dump = std::env::var("NECRO_DUMP_FRAMES").is_ok();
    // one thread per example; a stop panics its thread, and the scope then panics with it
    let changed: Vec<String> = std::thread::scope(|scope| {
        let runs: Vec<_> = names.iter().map(|name| scope.spawn(move || run(name, dump))).collect();
        runs.into_iter().filter_map(|r| r.join().unwrap()).collect()
    });
    assert!(changed.is_empty(), "pictures changed: {changed:?}");
}

/// z80.s's music is the Z80's: the 68000 never writes the PSG, so every PSG lane point there is a
/// Z80 write through $7F11. The first steps play A4 (period 0FEh) on tone 0 and A2 (3F9h) on tone
/// 1, then fade them, and the start silences all four channels.
#[test]
fn z80s_psg_writes_show_on_the_psg_lane() {
    let mut g = Genesis::new(&assemble_for("genesis", "examples/genesis/z80.s")).unwrap();
    let mut t = Trace::on();
    let mut psg = vec![];
    while g.sys.vdp.frame < 12 {
        g.tick(&mut t);
        assert!(g.take_stop().is_none() && g.halted().is_none());
        if g.cycle().is_multiple_of(10_000) {
            psg.extend(t.points.iter().filter(|p| p.lane == Lane::Psg).map(|p| p.text.clone()));
            t.keep_open();
        }
    }
    psg.extend(t.points.iter().filter(|p| p.lane == Lane::Psg).map(|p| p.text.clone()));
    let psg: Vec<&str> = psg.iter().map(|s| s.as_str()).collect();
    assert_eq!(psg[..4], ["volume 0 15", "volume 1 15", "volume 2 15", "noise volume 15"], "{psg:?}");
    for text in ["tone 0 period 0FEh", "tone 1 period 3F9h", "volume 0 0", "volume 0 1", "volume 1 2"] {
        assert!(psg.contains(&text), "{text} not on the PSG lane: {psg:?}");
    }
}
