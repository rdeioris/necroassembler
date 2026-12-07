//! Every examples/psx program runs for 2 frames without stopping.

mod common;

use common::{assemble, repo};
use necro_vm::psx::Psx;
use necro_vm::Timeline;

/// Two NTSC frames.
const CYCLES: u64 = 2 * 571_212;

#[test]
fn every_example_runs_two_frames() {
    let mut failures = vec![];
    let mut names: Vec<_> = std::fs::read_dir(repo("examples/psx"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "s"))
        .collect();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let exe = assemble(&format!("examples/psx/{name}"));
        let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
        match t.run(CYCLES) {
            None => {}
            Some(s) => failures.push(format!("{name}: cycle {}: {s:?}", t.cycle())),
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
