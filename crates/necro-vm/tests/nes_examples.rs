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
