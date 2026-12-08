//! CPU load times by memory region against a real console: tests/data/access-time.s measures them
//! as ps1-tests' cpu/access-time does (ps1-tests by Jakub Czekański, MIT, commit
//! f727802fead11f1daa7549285548392ef87749cb), and HARDWARE holds that test's results from its
//! psx.log. The log prints the remainder of cycles / 100 left-justified, so its "3.8" is 3.08.

mod common;

use common::{assemble, result, PASS};
use necro_vm::psx::Psx;
use necro_vm::Timeline;

/// Cycles a load takes, by size (8, 16, 32 bits), from cpu/access-time's psx.log.
const HARDWARE: [(&str, [f64; 3]); 17] = [
    ("RAM", [5.21, 5.03, 5.14]),
    ("BIOS", [7.06, 12.94, 24.94]),
    ("scratchpad", [1.05, 1.01, 0.94]),
    ("expansion 1", [6.94, 13.07, 25.07]),
    ("expansion 2", [10.99, 25.99, 55.98]),
    ("expansion 3", [6.07, 6.01, 9.95]),
    ("DPCR", [3.08, 3.08, 3.01]),
    ("JOY_STAT", [3.01, 3.01, 3.02]),
    ("SIO_STAT", [3.02, 3.02, 2.92]),
    ("RAM_SIZE", [3.04, 3.04, 3.18]),
    ("I_STAT", [3.08, 3.08, 3.01]),
    ("timer 0", [3.01, 3.01, 3.02]),
    ("CD-ROM", [8.00, 14.00, 25.93]),
    ("GPUSTAT", [2.93, 2.92, 3.08]),
    ("MDEC", [3.08, 3.08, 3.01]),
    ("SPUCNT", [17.99, 17.99, 38.94]),
    ("cache control", [0.95, 1.09, 1.09]),
];

/// How far a measured time may be from the console's. Where a loop lands in the instruction cache
/// moves a time by up to 0.07 here and by up to 0.18 on the console (its RAM_SIZE and cache
/// control times should be whole numbers), and RAM loads take 5 cycles here while the console's
/// 5.03..5.21 include DRAM refresh, which is not emulated. A wrong time is off by a cycle or more.
const TOLERANCE: f64 = 0.3;

#[test]
fn loads_take_as_long_as_on_hardware() {
    let exe = assemble("crates/necro-vm/tests/data/access-time.s");
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    while result(&t.m) == 0 {
        if let Some(s) = t.run(100_000) {
            panic!("stopped at cycle {}: {s:?}", t.cycle());
        }
        assert!(t.cycle() < 20_000_000, "the probe did not finish");
    }
    assert_eq!(result(&t.m), PASS);
    let mut wrong = vec![];
    let mut at = 0x10_0000;
    for (name, hw) in HARDWARE {
        for (k, bits) in [8, 16, 32].into_iter().enumerate() {
            let empty = t.m.sys.ram.read32(at) as f64;
            let loads = t.m.sys.ram.read32(at + 4) as f64;
            at += 8;
            let ours = (loads - empty) / 100.0;
            if (ours - hw[k]).abs() > TOLERANCE {
                wrong.push(format!("{name} {bits}-bit: {ours:.2} cycles, the console {:.2}", hw[k]));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
