//! OpenBIOS on the machine: it boots to the shell, where the program is side-loaded, and the
//! test programs and examples then run as they do without a BIOS. Skipped (with a message) when
//! build/bios/openbios.bin hasn't been built; release builds only, since the boot takes tens of
//! millions of cycles.

mod common;

use common::{assemble, openbios, repo, result, PASS};
use necro_vm::psx::breakpoint::Breakpoint;
use necro_vm::psx::Psx;
use necro_vm::{Stop, Timeline};

const BOOT_LIMIT: u64 = 100_000_000;

/// The machine booted through OpenBIOS, stopped just after the side-load; None without OpenBIOS.
fn booted(source: &str) -> Option<Timeline<Psx>> {
    let Some(bios) = openbios() else {
        eprintln!("skipped: build/bios/openbios.bin is missing (tools/bios/build-openbios.sh builds it)");
        return None;
    };
    let mut t = Timeline::new(Psx::new(&assemble(source), Some(bios)).unwrap());
    t.m.breakpoints.push(Breakpoint::SideLoad);
    match t.run(BOOT_LIMIT) {
        Some(Stop::Breakpoint(why)) if why.contains("side-loaded") => {}
        other => panic!("OpenBIOS did not reach the shell: {other:?} at cycle {}", t.cycle()),
    }
    t.m.breakpoints.retain(|b| *b != Breakpoint::SideLoad);
    Some(t)
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn openbios_boots_to_the_shell_and_the_test_programs_pass() {
    for name in ["cpu", "exceptions", "irq_timers", "dma"] {
        let Some(mut t) = booted(&format!("tests/vm/psx/{name}.s")) else { return };
        eprintln!("{name}: side-loaded at cycle {}", t.cycle());
        for _ in 0..200 {
            if let Some(s) = t.run(100_000) {
                panic!("{name}: stopped at cycle {}: {s:?}", t.cycle());
            }
            if result(&t.m) != 0 {
                break;
            }
        }
        assert_eq!(result(&t.m), PASS, "{name}: check {} failed through OpenBIOS", result(&t.m));
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn every_example_runs_two_frames_through_openbios() {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/psx"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    let mut failures = vec![];
    for name in names {
        let Some(mut t) = booted(&format!("examples/psx/{name}")) else { return };
        match t.run(2 * 571_212) {
            None => {}
            Some(Stop::Error(e)) if e.contains("GTE") => {}
            Some(s) => failures.push(format!("{name}: cycle {}: {s:?}", t.cycle())),
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
