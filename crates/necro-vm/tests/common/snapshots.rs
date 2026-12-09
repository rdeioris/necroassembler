//! The timeline checks every machine must pass, generic over the machine.

use necro_vm::{Machine, Timeline, Trace};

/// A cycle reached through the timeline (snapshots and replay) is the same machine as reached by
/// running from the start: same `state_hash` at each of `cycles`, after running `run_to` cycles.
pub fn seeking_matches_running<M: Machine>(make: impl Fn() -> M, run_to: u64, cycles: &[u64]) {
    let by_running = |c: u64| {
        let mut m = make();
        let mut t = Trace::default();
        while m.cycle() < c {
            m.tick(&mut t);
        }
        m.state_hash()
    };
    let mut t = Timeline::new(make());
    t.run(run_to);
    for &c in cycles {
        t.seek(c);
        assert_eq!(t.m.state_hash(), by_running(c), "cycle {c}");
    }
}

/// Stepping back one instruction at a time over `cycles` visits the same (cycle, retired) pairs as
/// stepping forwards. `every` is the snapshot interval used (small, to cross many boundaries).
pub fn stepping_back_matches_forwards<M: Machine>(make: impl Fn() -> M, cycles: u64, every: u64) {
    let mut t = Timeline::new(make());
    // a step back replays from the snapshot before it: dense snapshots keep the steps fast, and
    // put many boundaries in the walk
    t.every = every;
    let mut forward = vec![];
    while t.cycle() < cycles {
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
