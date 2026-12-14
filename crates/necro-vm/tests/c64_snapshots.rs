//! The timeline on the C64: any cycle reached through a snapshot is the same machine as reached by
//! running, and stepping back visits the same instructions as forwards. badlines.s rewrites YSCROLL
//! line by line from a raster IRQ (the snapshots fall in its badlines and its FLD lines); text.s
//! changes the colour RAM every frame; sprites.s moves its 8 sprites (snapshots in their DMA);
//! sid.s plays its three voices through the filter (snapshots mid-note, mid-sample).

mod common;

use common::{assemble_for, snapshots};
use necro_vm::c64::{Roms, C64};

fn prg(name: &str) -> Vec<u8> {
    assemble_for("c64", &format!("examples/c64/{name}"))
}

#[test]
fn seeking_matches_running() {
    for name in ["badlines.s", "text.s", "sprites.s", "sid.s"] {
        let prg = prg(name);
        snapshots::seeking_matches_running(
            || C64::new(&prg, Roms::default()).unwrap(),
            300_000,
            &[0, 99_999, 100_000, 100_001, 123_457, 299_999],
        );
    }
}

#[test]
fn stepping_back_over_a_frame_matches_forwards() {
    let prg = prg("badlines.s");
    snapshots::stepping_back_matches_forwards(|| C64::new(&prg, Roms::default()).unwrap(), 40_000, 2_000);
}
