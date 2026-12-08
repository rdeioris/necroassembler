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
