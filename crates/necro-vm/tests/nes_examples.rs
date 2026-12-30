//! Every NES example assembles into an iNES file the machine loads and runs for 120 frames without a
//! stop, to its recorded RAM and picture; some are checked more closely.

mod common;

use common::{assemble_for, repo};
use necro_vm::nes::{timing, Nes};
use necro_vm::{Machine, Trace};

/// The examples' file names, from examples/nes.
fn examples() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/nes"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    names
}

/// Each example's hash of its 2 KB of RAM and its frame buffer once the PPU begins frame 120 (two
/// seconds), recorded 2026-12-11 after looking at each one's frame then (`necro-vm nes X.nes
/// --frames 120 --dump-frame X.ppm`): what its header comment says it draws (interrupts.s has
/// counted 116 NMIs and 115 frame IRQs).
const AFTER_120_FRAMES: [(&str, u64); 9] = [
    ("audio.s", 3469355002427883410),
    ("dma.s", 14267287480260007659),
    ("input.s", 4742367128585479384),
    ("interrupts.s", 15015395106710724401),
    ("palette.s", 8715833125952483335),
    ("scroll.s", 7590916317684509363),
    ("split.s", 2235560301150127746),
    ("sprites.s", 17277396319228786060),
    ("video.s", 1878875160410690395),
];

#[test]
fn every_example_runs_120_frames_to_its_recorded_ram_and_frame() {
    let names = examples();
    let recorded: Vec<&str> = AFTER_120_FRAMES.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, recorded, "an example without a recorded hash, or one gone");
    let mut wrong = vec![];
    for (name, want) in AFTER_120_FRAMES {
        let rom = assemble_for("nes", &format!("examples/nes/{name}"));
        let mut nes = Nes::new(&rom).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut t = Trace::default();
        while nes.bus.ppu.frame_count < 120 {
            nes.tick(&mut t);
            assert!(nes.take_stop().is_none(), "{name} stopped at cycle {}", nes.cycle());
        }
        let h = necro_vm::fnv64(necro_vm::fnv64(necro_vm::FNV_START, nes.bus.ram.bytes()), nes.bus.ppu.frame.bytes());
        if h != want {
            wrong.push(format!("(\"{name}\", {h}),"));
        }
    }
    assert!(wrong.is_empty(), "hashes changed:\n{}", wrong.join("\n"));
}

/// Runs `name` until the PPU begins frame `frames`; the hash of the frame buffer then (the frame
/// drawn last, as palette indices and emphasis).
fn frame_hash(name: &str, frames: u64) -> u64 {
    let rom = assemble_for("nes", &format!("examples/nes/{name}"));
    let mut nes = Nes::new(&rom).unwrap();
    let mut t = Trace::default();
    while nes.bus.ppu.frame_count < frames {
        nes.tick(&mut t);
        assert!(nes.take_stop().is_none(), "{name} stopped at cycle {}", nes.cycle());
    }
    necro_vm::fnv64(necro_vm::FNV_START, nes.bus.ppu.frame.bytes())
}

/// video.s draws its title screen: checked by eye, 2026-12-11 (`necro-vm nes video.nes --frames 10
/// --dump-frame video.ppm`): the text in its four palettes, the swatches, the grass and the bricks.
#[test]
fn video_draws_its_title_screen() {
    assert_eq!(frame_hash("video.s", 10), 17901576315934228038);
}

/// sprites.s's four ghosts: checked by eye, 2026-12-11 (as video.s): each 16x16 of four sprites in
/// its own palette, the eyes facing their way (the flipped ones too), over the text.
#[test]
fn sprites_draws_its_ghosts() {
    assert_eq!(frame_hash("sprites.s", 10), 4522653849085267005);
}

/// split.s's status bar over the city: checked by eye, 2026-12-11 (as video.s): the bar unscrolled,
/// the city below scrolled from the sprite 0 hit on.
#[test]
fn split_scrolls_below_the_sprite_0_hit() {
    assert_eq!(frame_hash("split.s", 10), 16967428554985999376);
}

/// audio.s's first second: listened to by its waveform, 2026-12-11 (`necro-vm nes audio.nes --frames
/// 300 --wav audio.wav`): every row of the song's pulse and triangle notes is at its period's
/// frequency (1,789,773 / 16 / (t + 1) for the pulses, / 32 for the triangle), decaying with its
/// envelope, the drums between. The hash is of the samples, left and right.
#[test]
fn audio_plays_its_song() {
    let rom = assemble_for("nes", "examples/nes/audio.s");
    let mut nes = Nes::new(&rom).unwrap();
    let mut t = Trace::default();
    let mut samples = vec![];
    while nes.cycle() < timing::CPU_HZ {
        nes.tick(&mut t);
        if let Some((l, r)) = nes.take_sample() {
            assert_eq!(l, r);
            samples.extend([l, r]);
        }
    }
    assert_eq!(samples.len() as u64, 2 * timing::CPU_HZ / timing::SAMPLE_CYCLES);
    assert_eq!(nes.samples_before(nes.cycle()) * 2, samples.len());
    let (lo, hi) = (samples.iter().min().unwrap(), samples.iter().max().unwrap());
    assert!(hi - lo > 10_000, "not silent: {lo}..{hi}");
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(necro_vm::fnv64(necro_vm::FNV_START, &bytes), 10163516661481339085);
}
