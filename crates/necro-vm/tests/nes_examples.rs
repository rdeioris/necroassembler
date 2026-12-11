//! Every NES example assembles into an iNES file the machine loads and runs without a stop.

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

#[test]
fn every_example_loads_and_runs_a_frame() {
    let names = examples();
    assert!(names.len() >= 9, "{names:?}");
    for name in names {
        let rom = assemble_for("nes", &format!("examples/nes/{name}"));
        let mut nes = Nes::new(&rom).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut t = Trace::default();
        for _ in 0..timing::CPU_PER_FRAME {
            nes.tick(&mut t);
            assert!(nes.take_stop().is_none(), "{name} stopped at cycle {}", nes.cycle());
        }
    }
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
