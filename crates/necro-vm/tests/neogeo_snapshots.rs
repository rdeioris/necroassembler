//! The timeline on the Neo Geo: a cycle reached through a snapshot is the same machine as reached by running,
//! on both models, and stepping back visits the same instructions as forwards.

mod common;

use common::{assemble_for, snapshots};
use necro_vm::neogeo::timing::TICKS_PER_FRAME;
use necro_vm::neogeo::{Model, NeoGeo, Options, Roms};

fn make(rom: &[u8], model: Model) -> NeoGeo {
    let mut m = NeoGeo::new(rom, Options { model, ..Options::default() }, Roms::default()).unwrap();
    m.breakpoints.clear();
    m
}

/// Around the snapshots at multiples of 100,000, and in the middle of a line, a round of slots and a frame.
const SEEKS: &[u64] = &[0, 99_999, 100_000, 100_001, 256_011, 1_099_999, 1_100_123, 1_199_999];

#[test]
fn seeking_matches_running() {
    let rom = assemble_for("neogeo", "tests/vm/neogeo/limit.s");
    // the AES has set itself up and draws by frame 5
    let first = 5 * TICKS_PER_FRAME + 12_345;
    snapshots::seeking_matches_running(|| make(&rom, Model::Mvs), 1_200_000, SEEKS);
    snapshots::seeking_matches_running(
        || make(&rom, Model::Aes),
        first + 300_000,
        &[first - 1, first, first + 250_001],
    );
}

#[test]
fn stepping_back_matches_forwards() {
    let rom = assemble_for("neogeo", "tests/vm/neogeo/irq.s");
    snapshots::stepping_back_matches_forwards(|| make(&rom, Model::Aes), 30_000, 1_000);
}

/// mix.s has all fourteen channels sounding. A replay from a snapshot in the middle of a sample (100,000 isn't a
/// multiple of 216) makes the same audio log and the same state.
#[test]
fn a_replay_from_a_snapshot_mid_sample_makes_the_same_audio() {
    use necro_vm::{Machine, Timeline};
    let rom = assemble_for("neogeo", "tests/vm/neogeo/mix.s");
    let mut t = Timeline::new(make(&rom, Model::Aes));
    const RUN: u64 = 2_150_000;
    t.run(RUN);
    let (first, hash) = (t.audio.clone(), t.m.state_hash());
    assert_eq!(first.len(), 2 * (RUN / 216) as usize);
    let snap = 2_000_000;
    assert_ne!(snap % 216, 0);
    assert!(t.snapshot_cycles().contains(&snap), "{:?}", t.snapshot_cycles());
    let from = 2 * (snap / 216) as usize;
    assert!(first[from..].iter().filter(|&&v| v.unsigned_abs() > 500).count() > 1000, "mix.s is playing");
    t.seek(snap + 20);
    t.set_input(0, 0);
    assert_eq!(t.audio.len(), from);
    t.run(RUN - snap - 20);
    assert!(t.audio == first, "the audio after the snapshot differs");
    assert_eq!(t.m.state_hash(), hash);
}

/// card.s formats and fills the card that goes in at a cycle of its own: a replay has the same card, and the
/// MVS's clock at the same place of its second.
#[test]
fn a_replay_has_the_card_and_the_clock() {
    use necro_vm::neogeo::card::{INPUT_BYTES, INPUT_CARD};
    use necro_vm::{Machine, Timeline};
    let rom = assemble_for("neogeo", "tests/vm/neogeo/card.s");
    let mut t = Timeline::new(make(&rom, Model::Mvs));
    t.run(1_000_001);
    (0..0x800).for_each(|k| t.set_input(INPUT_BYTES + k, k & 0xFF));
    t.set_input(INPUT_CARD, 1);
    assert!(t.m.sys.card.mem.bytes().iter().all(|b| *b == 0), "on the next cycle");
    t.run(1);
    assert!(t.m.sys.card.mem.bytes().iter().enumerate().all(|(k, b)| *b == k as u8));
    t.run(2_999_999);
    let card = |t: &Timeline<NeoGeo>| (t.m.sys.card.mem.bytes().to_vec(), t.m.sys.rtc.time, t.m.state_hash());
    let first = card(&t);
    assert_eq!(first.0[0x20], b'N', "card.s has formatted it");
    for back in [1_000_000, 2_600_000] {
        t.seek(back);
        assert_eq!(t.m.sys.card.inserted, back > 1_000_001);
        t.run(4_000_001 - back);
        assert!(card(&t) == first, "from {back}");
    }
}
