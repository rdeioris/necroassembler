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
