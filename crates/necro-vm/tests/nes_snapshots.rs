//! The timeline on the NES: any cycle reached through a snapshot is the same machine as reached by
//! running, and stepping back visits the same instructions as forwards. dma.s moves its sprites by
//! OAM DMA every frame (the CPU halted for 513 or 514 cycles); split.s waits on sprite 0 hit;
//! audio.s plays the pulses, the triangle and the noise.

mod common;

use common::{assemble_for, snapshots};
use necro_vm::nes::Nes;

fn rom(name: &str) -> Vec<u8> {
    assemble_for("nes", &format!("examples/nes/{name}"))
}

#[test]
fn seeking_matches_running() {
    for name in ["dma.s", "split.s", "audio.s"] {
        let rom = rom(name);
        snapshots::seeking_matches_running(
            || Nes::new(&rom).unwrap(),
            300_000,
            &[0, 99_999, 100_000, 100_001, 123_457, 299_999],
        );
    }
}

#[test]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom("dma.s");
    snapshots::stepping_back_matches_forwards(|| Nes::new(&rom).unwrap(), 60_000, 2_000);
}
