//! The timeline on the Atari 2600: any cycle reached through a snapshot is the same machine as
//! reached by running, and stepping back visits the same instructions as forwards. players.s
//! repositions its players with RESP0/RESP1 and HMOVE every frame; collisions.s latches and clears
//! collisions; sound.s plays both channels; all of them hold the CPU with WSYNC on every line.

mod common;

use common::{assemble_for, snapshots};
use necro_vm::atari2600::Atari2600;

fn rom(name: &str) -> Vec<u8> {
    assemble_for("atari2600", &format!("examples/atari2600/{name}"))
}

#[test]
fn seeking_matches_running() {
    for name in ["players.s", "collisions.s", "sound.s"] {
        let rom = rom(name);
        snapshots::seeking_matches_running(
            || Atari2600::new(&rom).unwrap(),
            300_000,
            &[0, 99_999, 100_000, 100_001, 123_457, 299_999],
        );
    }
}

#[test]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom("players.s");
    snapshots::stepping_back_matches_forwards(|| Atari2600::new(&rom).unwrap(), 40_000, 2_000);
}
