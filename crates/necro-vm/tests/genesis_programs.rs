//! The Mega Drive test programs in tests/vm/genesis: each ends with $600D at $FF0000.

mod common;

use common::{assemble_for, PASS};
use necro_vm::genesis::{be16, Genesis};
use necro_vm::{Machine, Trace};

/// Runs `path` for `frames` frames (or until a stop) and returns the result word.
fn result_of(path: &str, frames: u64) -> u16 {
    let mut g = Genesis::new(&assemble_for("genesis", path)).unwrap();
    let mut t = Trace::default();
    let cycles = frames * necro_vm::genesis::timing::CPU_PER_FRAME;
    while g.cycle() < cycles && g.halted().is_none() {
        g.tick(&mut t);
        if let Some(s) = g.take_stop() {
            panic!("{path} stopped: {s:?}");
        }
    }
    be16(&g.sys.ram, 0)
}

#[test]
fn cpu() {
    assert_eq!(result_of("tests/vm/genesis/cpu.s", 2) as u32, PASS);
}
