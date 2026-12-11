//! Every Master System example runs 60 frames on the machine its header names with no stop (the
//! `unmapped` and `vdplost` breakpoints on, as the machine starts), and draws and plays what it
//! did when it was checked: the hashes of its frame buffer and of its audio log below. Each also
//! runs as long on every other model and on PAL with no stop: a Master System cartridge on both
//! Master Systems, NTSC and PAL, and on the Game Gear unless it reads ports the Game Gear doesn't
//! have (fm.s's detection reads $F2: a Game Gear runs it in its Master System mode, not emulated);
//! a Game Gear cartridge (gamegear.s) only on the Game Gear, its ports $00 and $06 being the Master
//! System's port $3E there. fm.s, pinned on the Japanese Master System with the FM unit its header
//! names, is pinned too on the Master System II without it, where it says so and plays the PSG;
//! its YM2413 writes come no sooner than the manual asks. gamegear.s lights its Start lamp while
//! Start is held.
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
//! (sprites.s); the title, "YM2413 FOUND" and the six meters, or "NO FM UNIT" and the PSG's
//! labels (fm.s, with and without the unit); the gold frame on the window's edge, the title, the
//! 16-step gradient and the lamps, right lit (gamegear.s, only the 160 x 144 window drawn).
//! Their sounds were written with `necro-vm --wav` and measured: fm.s's drums every step over its
//! three channels, on the FM and on the PSG; gamegear.s's tone left, on both sides, right, on both.

mod common;

use common::assemble_for;
use necro_vm::sms::vdp::render::{FB_ACTIVE_X, FB_WIDTH};
use necro_vm::sms::{Model, Options, Sms, Video};
use necro_vm::{fnv64, Lane, Machine, Point, Trace, FNV_START};

/// The run ends as the VDP starts this frame.
const FRAMES: u64 = 60;

/// The audio log of 60 silent frames: the PSG's four channels at volume 15 from power on.
const SILENT: u64 = 2073714521698862949;

/// (example, hash of the frame buffer, hash of the audio log, after `FRAMES` frames). interrupts.s
/// and raster.s were re-pinned when the line interrupt moved to the line's start (Task 26, where
/// MAME and BlastEm have it: sms/timing.rs's LINE_COUNTER_PIXEL), a line's split and scroll a
/// line's end earlier.
const EXPECTED: &[(&str, u64, u64)] = &[
    ("audio.s", 13910965103910785137, 13559869063474067953),
    ("dma.s", 8419464995443951047, SILENT),
    ("fm.s", 6112500714455487957, 15891079654390637017),
    ("gamegear.s", 7096247989649969832, 11960882530363158683),
    ("input.s", 7339498344523359776, SILENT),
    ("interrupts.s", 13105248683903265642, SILENT),
    ("palette.s", 13220087928316043365, SILENT),
    ("raster.s", 2782080628819000216, SILENT),
    ("scroll.s", 14001295626547850565, SILENT),
    ("sprites.s", 17701001051077751081, SILENT),
    ("video.s", 4149021839912262281, SILENT),
];

/// fm.s on the Master System II, without the FM unit: its picture and the PSG's tune.
const FM_FALLBACK: (u64, u64) = (6615212666279909720, 9349155966892433193);

/// Examples a Game Gear doesn't run in its own mode, with why.
const NOT_ON_THE_GAME_GEAR: &[&str] = &["fm.s"]; // the FM detection reads $F2, unmapped there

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
    run_with(name, rom, opts, frames, 0, None)
}

/// `run` with the console's buttons held (`console`, as `Machine::input`'s port 2 takes them) and,
/// with `points`, a trace on: `points` gets each frame's points, then the trace forgets them.
fn run_with(
    name: &str,
    rom: &[u8],
    opts: Options,
    frames: u64,
    console: u32,
    mut points: Option<&mut dyn FnMut(&[Point])>,
) -> (Sms, Vec<i16>) {
    let mut m = Sms::new(rom, opts).unwrap();
    m.input(2, console);
    let mut t = if points.is_some() { Trace::on() } else { Trace::default() };
    let mut audio = vec![];
    while m.cycle() < frames * m.frame_ticks() {
        m.tick(&mut t);
        if let Some(points) = points.as_mut().filter(|_| m.cycle() % m.frame_ticks() == 0) {
            points(&t.points);
            t.keep_open();
        }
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

/// The hashes of `m`'s frame buffer and of `audio`, writing the picture to
/// `target/sms-frames/<ppm>` if `dump`.
fn hashes(m: &Sms, audio: &[i16], dump: bool, ppm_name: &str) -> (u64, u64) {
    if dump {
        let dir = common::repo("target/sms-frames");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(ppm_name), ppm(m)).unwrap();
    }
    assert_eq!(m.sys.vdp.frame.bytes().len(), FB_WIDTH * 313 * 2);
    let bytes: Vec<u8> = audio.iter().flat_map(|s| s.to_le_bytes()).collect();
    (fnv64(FNV_START, m.sys.vdp.frame.bytes()), fnv64(FNV_START, &bytes))
}

/// Runs example `name`: `Some("name: hashes")` if its picture or its sound changed.
fn check(name: &str, dump: bool) -> Option<String> {
    let rom = assemble_for("sms", &format!("examples/sms/{name}"));
    let opts = Options::from_header(&rom);
    let (m, audio) = run(name, &rom, opts, FRAMES);
    let (fb, sound) = hashes(&m, &audio, dump, &name.replace(".s", ".ppm"));
    // the other machines, as long each: a Game Gear cartridge only on the Game Gear
    for model in Model::ALL {
        for video in [Video::Ntsc, Video::Pal] {
            let other = Options { model, video, ..Options::default() };
            let gg = (opts.model == Model::Gg, model == Model::Gg);
            let skip = gg.0 != gg.1 && (gg.0 || NOT_ON_THE_GAME_GEAR.contains(&name));
            if other.check().is_ok() && other != opts && !skip {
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

#[test]
fn fm_plays_the_psg_without_the_unit_and_waits_between_its_writes() {
    let rom = assemble_for("sms", "examples/sms/fm.s");
    let (m, audio) = run("fm.s", &rom, Options::default(), FRAMES);
    let got = hashes(&m, &audio, std::env::var("NECRO_DUMP_FRAMES").is_ok(), "fm-psg.ppm");
    assert_eq!(got, FM_FALLBACK, "fm.s without the FM unit drew or played something else");
    // with the unit, every YM2413 write as long after the last as the manual asks
    let mut writes = 0;
    let mut soon = vec![];
    let opts = Options::from_header(&rom);
    assert!(opts.fm);
    let mut fm_points = |points: &[Point]| {
        for p in points.iter().filter(|p| p.lane == Lane::Fm) {
            writes += (p.kind == "fm") as usize;
            if p.kind == "soon" {
                soon.push(format!("{}: {}", p.cycle, p.text));
            }
        }
    };
    run_with("fm.s", &rom, opts, 120, 0, Some(&mut fm_points));
    assert!(writes > 100, "only {writes} YM2413 writes");
    assert!(soon.is_empty(), "written too soon:\n{}", soon.join("\n"));
}

#[test]
fn gamegear_lights_its_start_lamp_while_start_is_held() {
    let rom = assemble_for("sms", "examples/sms/gamegear.s");
    let opts = Options::from_header(&rom);
    assert_eq!(opts.model, Model::Gg);
    // the lamp's middle tile: column 17 of row 18, so pixel 140 of line 148
    let lamp = |m: &Sms| m.sys.vdp.fb(FB_ACTIVE_X + 140, 148) & 0xFFF;
    let (up, _) = run("gamegear.s", &rom, opts, FRAMES);
    let (down, _) = run_with("gamegear.s", &rom, opts, FRAMES, 1, None);
    assert_eq!((lamp(&up), lamp(&down)), (0x333, 0x4F2), "the Start lamp off, then lit");
}
