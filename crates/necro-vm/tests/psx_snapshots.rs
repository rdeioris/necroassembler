//! The timeline on a real program: any cycle reached through a snapshot is the same machine as
//! reached by running, and stepping back over a frame visits the same instructions as forwards.

mod common;

use common::assemble;
use necro_vm::psx::Psx;
use necro_vm::{Machine, Timeline, Trace};

fn program() -> Vec<u8> {
    assemble("examples/psx/interrupts.s")
}

fn hash_by_running(exe: &[u8], cycles: u64) -> u64 {
    let mut p = Psx::new(exe, None).unwrap();
    let mut t = Trace::default();
    while p.cycle() < cycles {
        p.tick(&mut t);
    }
    p.state_hash()
}

#[test]
fn seeking_matches_running() {
    let exe = program();
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    t.run(1_500_000);
    for c in [0, 99_999, 100_000, 100_001, 777_777, 1_234_567] {
        t.seek(c);
        assert_eq!(t.m.state_hash(), hash_by_running(&exe, c), "cycle {c}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let exe = program();
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    // a step back replays from the snapshot before it: dense snapshots keep a frame's worth of
    // steps (about 300,000) fast, and put many boundaries in the walk
    t.every = 2_000;
    let mut forward = vec![];
    while t.cycle() < 571_212 {
        forward.push((t.step_instr(), t.m.retired()));
    }
    forward.pop(); // the last one is the start of the walk back
    let mut back = vec![];
    while back.len() < forward.len() {
        let c = t.step_back_instr();
        back.push((c, t.m.retired()));
    }
    back.reverse();
    assert_eq!(forward, back);
}
