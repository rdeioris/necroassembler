//! Every examples/psx program runs for 2 frames without stopping, except on the GTE, which is not
//! emulated yet.

mod common;

use common::{assemble, repo};
use necro_vm::psx::Psx;
use necro_vm::{Stop, Timeline};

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
            Some(Stop::Error(e)) if e.contains("GTE") => {}
            Some(s) => failures.push(format!("{name}: cycle {}: {s:?}", t.cycle())),
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// Three NTSC frames: enough for every example to draw a whole frame.
const LOSS_CYCLES: u64 = 3 * 571_212;

/// No example loses a GP0 word: their senders wait for room in the GPU's FIFO (GPUSTAT bit 28).
/// An example that stops on the GTE (not emulated yet) is checked up to where it stops. Slow
/// with the trace on (about 2.5 minutes in debug), so it runs in release only.
#[test]
#[cfg_attr(debug_assertions, ignore)]
fn no_example_loses_a_gp0_word() {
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
        let end = match t.run(LOSS_CYCLES) {
            None => LOSS_CYCLES,
            Some(Stop::Error(e)) if e.contains("GTE") => t.cycle(),
            Some(s) => {
                failures.push(format!("{name}: cycle {}: {s:?}", t.cycle()));
                continue;
            }
        };
        let lost = t.events(0, end).points.iter().filter(|p| p.kind == "lost").count();
        println!("{name}: {lost} words lost in {end} cycles");
        if lost > 0 {
            failures.push(format!("{name}: {lost} GP0 words lost"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
