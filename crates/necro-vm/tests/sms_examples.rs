//! Every Master System example runs 60 frames on the machine its header names with no stop (the
//! `unmapped` and `vdplost` breakpoints on, as the machine starts), and draws and plays what it
//! did when it was checked: the hashes of its frame buffer and of its audio log below. Each also
//! runs as long on every other model and on PAL with no stop.
//!
//! 60 frames, not the spec's 3: the examples clear VRAM and build their tiles with the display off
//! for their first 10 to 30 frames (dma.s draws its texture in RAM for 28), so at 3 every picture
//! is still blank and every sound silent. The run ends as the VDP starts frame 60: the frame
//! buffer holds frame 59's picture, borders included.
//!
//! How the pictures were checked: `NECRO_DUMP_FRAMES=1` writes each one's active display to
//! `target/sms-frames/<name>.ppm` (the 12-bit colours, each 4-bit level times 17); each was looked
//! at against what its header comment says it shows, 2026-12-11: the title screen, its text, the
//! gem border and the 16 colours (video.s); the meters and the step marker (audio.s); the sliding
//! texture behind the two timings, 37 lines with OUTI and 48 with OTIR (dma.s); the lamps, the
//! ball and the Pause count (input.s); the counters and colour 0 turning red below the split line
//! (interrupts.s); the rainbow stripes (palette.s); the still title, the waving band and the
//! stripes (raster.s); the scrolled chequer behind its text (scroll.s); four ghosts over the bricks
//! (sprites.s).

mod common;

use common::assemble_for;
use necro_vm::sms::vdp::render::{FB_ACTIVE_X, FB_WIDTH};
use necro_vm::sms::{Model, Options, Sms, Video};
use necro_vm::{fnv64, Machine, Trace, FNV_START};

/// The run ends as the VDP starts this frame.
const FRAMES: u64 = 60;

/// The audio log of 60 silent frames: the PSG's four channels at volume 15 from power on.
const SILENT: u64 = 2073714521698862949;

/// (example, hash of the frame buffer, hash of the audio log, after `FRAMES` frames).
const EXPECTED: &[(&str, u64, u64)] = &[
    ("audio.s", 13910965103910785137, 13559869063474067953),
    ("dma.s", 8419464995443951047, SILENT),
    ("input.s", 7339498344523359776, SILENT),
    ("interrupts.s", 16528672370964404344, SILENT),
    ("palette.s", 13220087928316043365, SILENT),
    ("raster.s", 537409974784400219, SILENT),
    ("scroll.s", 14001295626547850565, SILENT),
    ("sprites.s", 17701001051077751081, SILENT),
    ("video.s", 4149021839912262281, SILENT),
];

/// The active display (256 x 192) as a PPM.
fn ppm(m: &Sms) -> Vec<u8> {
    let mut out = b"P6 256 192 255\n".to_vec();
    for y in 0..192 {
        for x in 0..256 {
            let p = m.sys.vdp.fb(FB_ACTIVE_X + x, y);
            for c in [p & 15, p >> 4 & 15, p >> 8 & 15] {
                out.push(c as u8 * 17);
            }
        }
    }
    out
}

/// Runs `rom` on `opts` for `frames` frames, panicking on a stop: the machine and its audio log.
fn run(name: &str, rom: &[u8], opts: Options, frames: u64) -> (Sms, Vec<i16>) {
    let mut m = Sms::new(rom, opts).unwrap();
    let mut t = Trace::default();
    let mut audio = vec![];
    while m.cycle() < frames * m.frame_ticks() {
        m.tick(&mut t);
        if let Some((l, r)) = m.take_sample() {
            audio.extend([l, r]);
        }
        if let Some(s) = m.take_stop() {
            panic!(
                "{name} on {opts:?}: {s:?} at cycle {}, line {} pixel {}, {}",
                m.cycle(),
                m.sys.vdp.line,
                m.sys.vdp.pixel,
                m.instr_text()
            );
        }
        assert!(m.halted().is_none(), "{name}: {:?}", m.halted());
    }
    (m, audio)
}

/// Runs example `name`: `Some("name: hashes")` if its picture or its sound changed.
fn check(name: &str, dump: bool) -> Option<String> {
    let rom = assemble_for("sms", &format!("examples/sms/{name}"));
    let opts = Options::from_header(&rom);
    let (m, audio) = run(name, &rom, opts, FRAMES);
    if dump {
        let dir = common::repo("target/sms-frames");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name.replace(".s", ".ppm")), ppm(&m)).unwrap();
    }
    let fb = fnv64(FNV_START, m.sys.vdp.frame.bytes());
    let bytes: Vec<u8> = audio.iter().flat_map(|s| s.to_le_bytes()).collect();
    let sound = fnv64(FNV_START, &bytes);
    assert_eq!(m.sys.vdp.frame.bytes().len(), FB_WIDTH * 313 * 2);
    // the other machines, a frame each
    for model in Model::ALL {
        for video in [Video::Ntsc, Video::Pal] {
            let other = Options { model, video, ..Options::default() };
            if other.check().is_ok() && other != opts {
                run(name, &rom, other, FRAMES);
            }
        }
    }
    let want = EXPECTED.iter().find(|e| e.0 == name).unwrap_or_else(|| panic!("{name}: no expected hashes"));
    (fb != want.1 || sound != want.2).then(|| format!("(\"{name}\", {fb}, {sound})"))
}

#[test]
fn every_example_runs_draws_and_plays_as_it_did() {
    let dir = common::repo("examples/sms");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    assert_eq!(names.len(), EXPECTED.len(), "an example without expected hashes");
    let dump = std::env::var("NECRO_DUMP_FRAMES").is_ok();
    // one thread per example; a stop panics its thread, and the scope then panics with it
    let changed: Vec<String> = std::thread::scope(|scope| {
        let runs: Vec<_> = names.iter().map(|name| scope.spawn(move || check(name, dump))).collect();
        runs.into_iter().filter_map(|r| r.join().unwrap()).collect()
    });
    assert!(changed.is_empty(), "pictures or sounds changed:\n{}", changed.join("\n"));
}
