//! The timeline on the Mega Drive, with sprites.s: any cycle reached through a snapshot is the
//! same machine as reached by running, and stepping back over a frame visits the same
//! instructions as forwards.

mod common;

use common::{assemble_for, snapshots};
use necro_vm::genesis::Genesis;

fn rom() -> Vec<u8> {
    assemble_for("genesis", "examples/genesis/sprites.s")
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

/// fm.s plays the YM2612, its FM channels and its DAC (the drum from the first step on). A replay
/// from a snapshot taken in the middle of a YM2612 sample (every 100,000 cycles, which 144 doesn't
/// divide) makes the same state and the same audio log as the run that made it.
#[test]
fn a_replay_from_a_snapshot_mid_sample_makes_the_same_audio() {
    use necro_vm::Timeline;
    use necro_vm::{Debuggable, Machine};
    let rom = assemble_for("genesis", "examples/genesis/fm.s");
    const RUN: u64 = 700_000;
    let mut t = Timeline::new(Genesis::new(&rom).unwrap());
    t.run(RUN);
    let first = t.audio.clone();
    let hash = t.m.state_hash();
    assert!(t.m.sys.sound.ym.regs[0][0x2B] & 0x80 != 0, "the DAC is on");
    assert_eq!(first.len(), 2 * (RUN / Genesis::SAMPLE_CYCLES) as usize);
    assert!(first.iter().filter(|&&v| v != 0).count() > 1000, "fm.s is playing");
    let snap = 600_000;
    assert_ne!(snap % Genesis::SAMPLE_CYCLES, 0);
    assert!(t.snapshot_cycles().contains(&snap), "{:?}", t.snapshot_cycles());
    // back to just after the snapshot, before the end of the sample it falls in; the same input
    // again drops the future, audio included, so that sample is made again from the restored
    // mid-sample sums (the channels' accumulators, the PSG's sums)
    let at = snap + 20;
    assert_eq!(at / Genesis::SAMPLE_CYCLES, snap / Genesis::SAMPLE_CYCLES, "the same sample");
    t.seek(at);
    t.set_input(0, 0);
    assert_eq!(t.audio.len(), 2 * 4166);
    assert_eq!(t.frontier(), at);
    t.run(RUN - at);
    assert_eq!(t.cycle(), RUN);
    assert!(t.audio == first, "the audio after the snapshot differs");
    assert_eq!(t.m.state_hash(), hash, "the state after the replay differs");
}
