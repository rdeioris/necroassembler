//! Every Neo Geo example runs 60 frames on both models with no stop, and draws and plays what it did when
//! it was checked (the hashes below).
//!
//! How they were checked: each picture was looked at, and `tools/vm/compare.py --target neogeo --picture
//! --wav` set each program against MAME's (60 frames on the AES, 120 on the MVS) on the same system ROM,
//! necroassembler's own. What it found is in EXPECTED's comments. `necro-vm --target neogeo X.neo --frames
//! 60 --picture X.ppm --wav X.wav` writes what the test hashes.

mod common;

use common::assemble_for;
use necro_vm::neogeo::timing::TICKS_PER_FRAME;
use necro_vm::neogeo::{Model, NeoGeo, Options, Region, Roms};
use necro_vm::{fnv64, Machine, Trace, FNV_START};

const FRAMES: u64 = 60;
const MODELS: [Model; 2] = [Model::Aes, Model::Mvs];

/// (example, on the AES the hashes of the frame buffer and of the samples, the same on the MVS); 0 for the
/// samples of one that must be silent.
const EXPECTED: &[(&str, [(u64, u64); 2])] = &[
    // every pixel agrees, and the sound: 0.9 or more in nearly every frame at the best alignment
    ("adpcm.s", [(12246679799841162696, 2398407663504904561), (13553959246883949880, 16229465942059868861)]),
    // every pixel agrees; the sound at 0.998 on the AES, and on the MVS up to the frame 26, where MAME's timer B
    // waits 16 samples more, once: the tune is then that much later against the chords, each voice at 0.99 or more
    ("fm.s", [(6038015556139191895, 341162975309027753), (9738225414498068903, 6472320610356607969)]),
    // every pixel agrees
    ("hello.s", [(7872921048692564373, 0), (3141092435123202633, 0)]),
    // every pixel agrees
    ("input.s", [(16466052730777537173, 0), (16466052730777537173, 0)]),
    // every pixel agrees; the sound at 0.998 on the AES. On the MVS an SSG note's phase differs from the frame 83
    // on: a new period's two bytes come less than a sample apart, and MAME misses the short one between
    ("music.s", [(5677777966364098932, 7934424669812981533), (2588990775764314756, 18211082102833934944)]),
    // every pixel agrees, and every instruction of the system ROM's and the example's
    ("mvs.s", [(5230002383632134719, 0), (8104587589376223260, 0)]),
    // every pixel agrees
    ("raster.s", [(9765990894141611143, 0), (6196370500307725623, 0)]),
    // every pixel agrees
    ("scroll.s", [(16754897218535057593, 0), (5106036387769903317, 0)]),
    // every pixel agrees
    ("shrink.s", [(6622445787399825072, 0), (10277276068462709392, 0)]),
    // every pixel agrees
    ("sprite.s", [(1242035715151606476, 0), (12122967006299002828, 0)]),
];

/// Runs the example on a model, with the breakpoints a debugger starts with (unmapped addresses, video RAM
/// written too fast, the watchdog) and none may stop it: the frame buffer's hash and the samples', 0 when they are all 0.
fn run(name: &str, neo: &[u8], model: Model) -> (u64, u64) {
    let mut m = NeoGeo::new(neo, Options { model, region: Region::Us, dips: None }, Roms::default()).unwrap();
    let mut t = Trace::default();
    let (mut audio, mut silent) = (FNV_START, true);
    while m.cycle() < FRAMES * TICKS_PER_FRAME {
        m.tick(&mut t);
        if let Some((l, r)) = m.take_sample() {
            silent &= l == 0 && r == 0;
            audio = fnv64(fnv64(audio, &l.to_le_bytes()), &r.to_le_bytes());
        }
        if let Some(s) = m.take_stop() {
            panic!("{name} on {}: {s:?}", model.name());
        }
        assert!(m.halted().is_none(), "{name} on {}: {:?}", model.name(), m.halted());
    }
    (fnv64(FNV_START, m.sys.lspc.frame_buffer.bytes()), if silent { 0 } else { audio })
}

#[test]
fn every_example_draws_its_picture_and_plays_its_sound() {
    let mut names: Vec<String> = std::fs::read_dir(common::repo("examples/neogeo"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        // the Z80's programs are parts of the others
        .filter(|n| n.ends_with(".s") && !n.ends_with("_sound.s") && !n.ends_with("_driver.s"))
        .collect();
    names.sort();
    let found: Vec<_> = std::thread::scope(|scope| {
        let runs: Vec<_> = names
            .iter()
            .map(|name| {
                scope.spawn(move || {
                    let neo = assemble_for("neogeo", &format!("examples/neogeo/{name}"));
                    (name.as_str(), MODELS.map(|m| run(name, &neo, m)))
                })
            })
            .collect();
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    });
    let changed: Vec<_> = found.iter().filter(|f| !EXPECTED.contains(f)).collect();
    assert!(changed.is_empty() && found.len() == EXPECTED.len(), "changed: {changed:#?}");
}
