//! Every Apple II example assembles into a DOS 3.3 binary the machine runs for 60 frames without a
//! stop, to its recorded RAM and picture.

mod common;

use common::{assemble_for, repo};
use necro_vm::apple2::timing::{CPU_HZ, SAMPLE_CYCLES};
use necro_vm::apple2::Apple2;
use necro_vm::{Machine, Trace};

/// The examples' file names, from examples/apple2.
fn examples() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/apple2"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    names
}

/// What keyboard.s is typed: a key every 4 frames from frame 10, as `necro-vm apple2 --key` does.
const KEYS: &[u8] = b"HELLO\rWORLD";

/// Runs `name` until `frames` pictures are complete, typing `keys`.
fn run(name: &str, frames: u64, keys: &[u8]) -> Apple2 {
    let bin = assemble_for("apple2", &format!("examples/apple2/{name}"));
    let mut m = Apple2::new(&bin, None, None).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut t = Trace::default();
    while m.bus.video.frame_count < frames {
        let f = m.bus.video.frame_count;
        m.tick(&mut t);
        assert!(m.take_stop().is_none(), "{name} stopped at cycle {}", m.cycle());
        let f2 = m.bus.video.frame_count;
        if f2 != f && f2 >= 10 && (f2 - 10).is_multiple_of(4) {
            if let Some(&k) = keys.get(((f2 - 10) / 4) as usize) {
                m.input(0, k as u32);
            }
        }
    }
    m
}

/// Each example's hash of its 48 KB of RAM and its frame once 60 pictures are complete (about a
/// second), recorded 2026-12-14 after looking at each one's picture then (`necro-vm apple2 X.bin
/// --frames 60 --dump-frame X.ppm`), against its header comment:
/// - hires.s: the five bands (violet, green, blue, orange, white) and the four slanted lines of
///   lone dots in violet, green, blue and orange, over the two captions in the mixed mode's text
///   rows (with their colour fringes);
/// - keyboard.s (typed "HELLO", RETURN, "WORLD"): the title and its rule, HELLO and WORLD on rows
///   2 and 3, the cursor after WORLD (shown inverse: the flash's phase), "KEY $C4" for the D;
/// - lores.s: the diagonal stripes of the 16 colours, the chart of the 16 in order under them,
///   the caption and the digits 0-F in the text rows;
/// - speaker.s: the title, in the middle of row 10 (the sound is checked below);
/// - text.s: the inverse frame, the three normal lines, INVERSE LETTERS, FLASHING LETTERS (inverse
///   on that frame) and the line of digits and signs.
const AFTER_60_FRAMES: [(&str, u64); 5] = [
    ("hires.s", 1151839015329379875),
    ("keyboard.s", 6824150317681294376),
    ("lores.s", 8959860006546608655),
    ("speaker.s", 1536018620100799216),
    ("text.s", 991866838724825890),
];

#[test]
fn every_example_runs_60_frames_to_its_recorded_ram_and_frame() {
    let names = examples();
    let recorded: Vec<&str> = AFTER_60_FRAMES.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, recorded, "an example without a recorded hash, or one gone");
    let mut wrong = vec![];
    for (name, want) in AFTER_60_FRAMES {
        let keys = if name == "keyboard.s" { KEYS } else { &[] };
        let m = run(name, 60, keys);
        let h = necro_vm::fnv64(necro_vm::fnv64(necro_vm::FNV_START, m.bus.ram.bytes()), m.bus.video.frame.bytes());
        if h != want {
            wrong.push(format!("(\"{name}\", {h}),"));
        }
    }
    assert!(wrong.is_empty(), "hashes changed:\n{}", wrong.join("\n"));
}

/// The pictures web/apple2-view.js colours, pinned as its test computes them: 40 frames' cycles
/// (17,030 each) in, `render::rgb`'s RGB hashed h = h * 31 + c.
#[test]
fn the_playgrounds_pictures_are_pinned() {
    use necro_vm::apple2::render;
    use necro_vm::chips::font;
    for (name, want) in [("hires.s", 4288652784u32), ("lores.s", 2465649252), ("text.s", 3955135840)] {
        let bin = assemble_for("apple2", &format!("examples/apple2/{name}"));
        let mut m = Apple2::new(&bin, None, None).unwrap();
        let mut t = Trace::default();
        while m.cycle() < 17_030 * 40 {
            m.tick(&mut t);
        }
        let px = render::rgb(m.bus.video.frame.bytes(), &|c, r| font::glyph(render::ascii(c))[r]);
        let h = px.iter().fold(0u32, |h, &c| h.wrapping_mul(31).wrapping_add(c as u32));
        assert_eq!(h, want, "{name}");
    }
}

/// keyboard.s echoes what is typed and shows the last key's code.
#[test]
fn keyboard_echoes_the_keys() {
    let m = run("keyboard.s", 60, KEYS);
    let row = |r: usize| {
        let base = [0x400, 0x480, 0x500][r];
        m.bus.ram.bytes()[base..base + 5].iter().map(|b| (b & 0x7F) as char).collect::<String>()
    };
    assert_eq!(row(1), "-----");
    assert_eq!(row(2), "HELLO");
    let row3: String = m.bus.ram.bytes()[0x580..0x585].iter().map(|b| (b & 0x7F) as char).collect();
    assert_eq!(row3, "WORLD");
}

/// speaker.s's first ten seconds: listened to by its waveform, 2026-12-14 (`necro-vm apple2
/// speaker.bin --frames 600 --wav speaker.wav`, then an FFT of 8192-sample windows every 1/8 s):
/// the A is at 440.7 Hz (1,020,484 / 2 / (9 × 127 + 14) = 441.0, the windows' resolution 0.7 Hz),
/// then half a second of silence, then the melody's C4 261.3, G4 392.0, A4 440.7, F4 349.3, E4
/// 330.4, D4 293.2-294.5 (each within 1.2 Hz of 9 × pitch + 14 cycles a half wave). The hash is of
/// the first second's samples, left and right.
#[test]
fn speaker_plays_its_tone_and_melody() {
    let bin = assemble_for("apple2", "examples/apple2/speaker.s");
    let mut m = Apple2::new(&bin, None, None).unwrap();
    let mut t = Trace::default();
    let mut samples = vec![];
    while m.cycle() < CPU_HZ {
        m.tick(&mut t);
        if let Some((l, r)) = m.take_sample() {
            assert_eq!(l, r);
            samples.extend([l, r]);
        }
    }
    assert_eq!(samples.len() as u64, 2 * (CPU_HZ / SAMPLE_CYCLES));
    assert_eq!(m.samples_before(m.cycle()) * 2, samples.len());
    let (lo, hi) = (samples.iter().min().unwrap(), samples.iter().max().unwrap());
    assert!(*hi as i32 - *lo as i32 > 20_000, "not silent: {lo}..{hi}");
    // the A: 2 × 441 toggles a second, 14.7 a frame
    assert!((14..=15).contains(&m.bus.speaker.frame_toggles), "{}", m.bus.speaker.frame_toggles);
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(necro_vm::fnv64(necro_vm::FNV_START, &bytes), 12505898189181070809);
}
