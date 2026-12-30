//! The timeline on the Apple II: any cycle reached through a snapshot is the same machine as
//! reached by running, and stepping back visits the same instructions as forwards. lores.s
//! redraws its stripes from a loop that flips no switch; speaker.s clicks the speaker (its filter's
//! state crosses the snapshots); hires.s draws in mixed hi-res, so the frame holds both modes'
//! bytes.

mod common;

use common::{assemble_for, snapshots};
use necro_vm::apple2::Apple2;

fn bin(name: &str) -> Vec<u8> {
    assemble_for("apple2", &format!("examples/apple2/{name}"))
}

#[test]
fn seeking_matches_running() {
    for name in ["lores.s", "speaker.s", "hires.s"] {
        let bin = bin(name);
        snapshots::seeking_matches_running(
            || Apple2::new(&bin, None, None).unwrap(),
            300_000,
            &[0, 99_999, 100_000, 100_001, 123_457, 299_999],
        );
    }
}

#[test]
fn stepping_back_over_a_frame_matches_forwards() {
    let bin = bin("speaker.s");
    snapshots::stepping_back_matches_forwards(|| Apple2::new(&bin, None, None).unwrap(), 40_000, 2_000);
}
