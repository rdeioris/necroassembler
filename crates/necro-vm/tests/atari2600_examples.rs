//! Every Atari 2600 example assembles into a cartridge the machine runs for 60 frames without a
//! stop, to its recorded RAM and picture.

mod common;

use common::{assemble_for, repo};
use necro_vm::atari2600::timing::{CPU_PER_LINE, LINES_NTSC};
use necro_vm::atari2600::Atari2600;
use necro_vm::{Machine, Trace};

/// The examples' file names, from examples/atari2600.
fn examples() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/atari2600"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    names
}

/// Runs `name` until `frames` frames have ended (VSYNC turned off that many times).
fn run(name: &str, frames: u64) -> Atari2600 {
    let rom = assemble_for("atari2600", &format!("examples/atari2600/{name}"));
    let mut vcs = Atari2600::new(&rom).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut t = Trace::default();
    while vcs.bus.tia.frame_count < frames {
        vcs.tick(&mut t);
        assert!(vcs.take_stop().is_none(), "{name} stopped at cycle {}", vcs.cycle());
        assert!(vcs.cycle() < (frames + 1) * LINES_NTSC * CPU_PER_LINE, "{name} doesn't end its frames");
    }
    vcs
}

/// Each example's hash of its 128 bytes of RAM and its frame buffer once 60 frames have ended
/// (one second), recorded 2026-12-14 after looking at each one's frame then (`necro-vm atari2600
/// X.bin --frames 60 --dump-frame X.ppm`), against its header comment:
/// - collisions.s: the grey maze (reflected walls, the 16-pixel side walls), the yellow ship at the
///   bottom left, the 4 × 4 ball, the dark grey background (no ball caught yet);
/// - players.s: the yellow ship at x 40 and the light blue double-width one at x 111 (110 plus the
///   wide player's one-pixel delay), both pointing up, on dark grey;
/// - playfield.s: the red 00 and the blue 00 in score mode over the green reflected field (the
///   seconds' 01 comes on frame 61);
/// - sound.s: all black, as it should be on that frame: the melody is in a rest (background 0) and
///   both volumes are 0 (frame 50 shows the purple background of G4 and both bars, each twice since
///   the playfield isn't reflected).
const AFTER_60_FRAMES: [(&str, u64); 4] = [
    ("collisions.s", 2271838675263207364),
    ("players.s", 9494780923467116518),
    ("playfield.s", 2601592615411688210),
    ("sound.s", 5399150781930336208),
];

#[test]
fn every_example_runs_60_frames_to_its_recorded_ram_and_frame() {
    let names = examples();
    let recorded: Vec<&str> = AFTER_60_FRAMES.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, recorded, "an example without a recorded hash, or one gone");
    let mut wrong = vec![];
    for (name, want) in AFTER_60_FRAMES {
        let vcs = run(name, 60);
        let h =
            necro_vm::fnv64(necro_vm::fnv64(necro_vm::FNV_START, vcs.bus.riot.ram.bytes()), vcs.bus.tia.frame.bytes());
        if h != want {
            wrong.push(format!("(\"{name}\", {h}),"));
        }
    }
    assert!(wrong.is_empty(), "hashes changed:\n{}", wrong.join("\n"));
}

/// playfield.s counts the seconds in player 0's score (BCD at $81) and the fire button's presses
/// in player 1's ($82), through INPT4.
#[test]
fn playfield_counts_seconds_and_presses() {
    let rom = assemble_for("atari2600", "examples/atari2600/playfield.s");
    let mut vcs = Atari2600::new(&rom).unwrap();
    let mut t = Trace::default();
    let mut press = 0;
    while vcs.bus.tia.frame_count < 150 {
        let f = vcs.bus.tia.frame_count;
        vcs.tick(&mut t);
        if vcs.bus.tia.frame_count != f {
            // press for 5 frames, release for 5
            press = (press + 1) % 10;
            vcs.input(0, if press < 5 { necro_vm::atari2600::input::FIRE as u32 } else { 0 });
        }
    }
    let ram = vcs.bus.riot.ram.bytes();
    assert_eq!(ram[1], 0x02, "two seconds");
    // a press every 10 frames from frame 1, but the first isn't counted: fire_was starts at 0 (the
    // cleared RAM), which is "held"
    assert_eq!(ram[2], 0x14, "14 presses in 150 frames");
}

/// players.s moves player 0 with joystick 0 and player 1 with joystick 1: right and up, once a
/// frame after VSYNC, so 29 times when the 30th frame ends.
#[test]
fn players_moves_with_the_joystick() {
    let rom = assemble_for("atari2600", "examples/atari2600/players.s");
    let mut vcs = Atari2600::new(&rom).unwrap();
    vcs.input(0, necro_vm::atari2600::input::RIGHT as u32 | (necro_vm::atari2600::input::UP as u32) << 8);
    let mut t = Trace::default();
    while vcs.bus.tia.frame_count < 30 {
        vcs.tick(&mut t);
    }
    let ram = vcs.bus.riot.ram.bytes();
    assert_eq!(ram[0], 40 + 29, "x0");
    assert_eq!(ram[3], 90 + 29, "y1");
}

/// sound.s's first ten seconds: listened to by its waveform, 2026-12-14 (`necro-vm atari2600
/// sound.bin --frames 600 --wav sound.wav`, then a Goertzel scan of 4096-sample windows): channel
/// 0's notes are at AUDC 12's 31,399 / 6 / (AUDF + 1) Hz, C4 261.7, D4 290.7, E4 327.1, F4 348.9
/// and G4 402.6 (each window's peak within 0.3 Hz of them), the noise drum between. The hash is of
/// the samples, left and right.
#[test]
fn sound_plays_its_melody() {
    use necro_vm::atari2600::timing::{CPU_HZ, SAMPLE_CYCLES};
    let rom = assemble_for("atari2600", "examples/atari2600/sound.s");
    let mut vcs = Atari2600::new(&rom).unwrap();
    let mut t = Trace::default();
    let mut samples = vec![];
    while vcs.cycle() < CPU_HZ {
        vcs.tick(&mut t);
        if let Some((l, r)) = vcs.take_sample() {
            assert_eq!(l, r);
            samples.extend([l, r]);
        }
    }
    assert_eq!(samples.len() as u64, 2 * (CPU_HZ / SAMPLE_CYCLES));
    assert_eq!(vcs.samples_before(vcs.cycle()) * 2, samples.len());
    let (lo, hi) = (samples.iter().min().unwrap(), samples.iter().max().unwrap());
    assert!(hi - lo > 10_000, "not silent: {lo}..{hi}");
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(necro_vm::fnv64(necro_vm::FNV_START, &bytes), 8049562806807504061);
}
