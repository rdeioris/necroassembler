//! The timeline on the Mega Drive, with sprites.s: any cycle reached through a snapshot is the
//! same machine as reached by running, and stepping back over a frame visits the same
//! instructions as forwards.

mod common;

use common::assemble_for;
use necro_vm::genesis::Genesis;

fn rom() -> Vec<u8> {
    assemble_for("genesis", "examples/genesis/sprites.s")
}

/// The two generic checks, a copy of the PlayStation's (psx_snapshots.rs) made generic over the
/// machine. They will be replaced by tests/common/snapshots when Task 4 lands.
mod snapshots {
    use necro_vm::{Machine, Timeline, Trace};

    /// Runs a timeline over `0..cycles`, then seeks to each of `at` and compares the machine's state
    /// with a fresh machine's run to that cycle.
    pub fn seeking_matches_running<M: Machine>(new: impl Fn() -> M, cycles: u64, at: &[u64]) {
        let by_running = |c: u64| {
            let mut m = new();
            let mut t = Trace::default();
            while m.cycle() < c {
                m.tick(&mut t);
            }
            m.state_hash()
        };
        let mut t = Timeline::new(new());
        t.run(cycles);
        for &c in at {
            t.seek(c);
            assert_eq!(t.m.state_hash(), by_running(c), "cycle {c}");
        }
    }

    /// Steps forward an instruction at a time up to cycle `to`, with a snapshot every `every`
    /// cycles, then back as many steps: the same cycles and instructions, in reverse.
    pub fn stepping_back_matches_forwards<M: Machine>(new: impl Fn() -> M, to: u64, every: u64) {
        let mut t = Timeline::new(new());
        // a step back replays from the snapshot before it: dense snapshots keep the steps fast, and
        // put many boundaries in the walk
        t.every = every;
        let mut forward = vec![];
        while t.cycle() < to {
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
}

#[test]
fn seeking_matches_running() {
    let rom = rom();
    snapshots::seeking_matches_running(
        || Genesis::new(&rom).unwrap(),
        400_000,
        &[0, 99_999, 100_000, 100_001, 256_011, 399_999],
    );
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom();
    snapshots::stepping_back_matches_forwards(|| Genesis::new(&rom).unwrap(), 128_005, 2_000);
}
