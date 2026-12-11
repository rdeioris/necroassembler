//! The timeline on the Amiga, with copper.s and blitter.s booted through the stand-in Kickstart:
//! any cycle reached through a snapshot is the same machine as reached by running, and stepping
//! back over a frame visits the same instructions as forwards.

#[path = "common/amiga.rs"]
mod amiga_common;
mod common;

use amiga_common::{assemble_amiga, boot_rom};
use common::snapshots;
use necro_vm::amiga::Amiga;

fn rom(name: &str) -> Vec<u8> {
    boot_rom(&assemble_amiga(&format!("examples/amiga/{name}.s")))
}

#[test]
fn seeking_matches_running() {
    for name in ["copper", "blitter", "interrupts"] {
        let rom = rom(name);
        snapshots::seeking_matches_running(
            || Amiga::new(&rom).unwrap(),
            400_000,
            &[0, 99_999, 100_000, 100_001, 284_204, 399_999],
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom("blitter");
    snapshots::stepping_back_matches_forwards(|| Amiga::new(&rom).unwrap(), 142_102, 2_000);
}
