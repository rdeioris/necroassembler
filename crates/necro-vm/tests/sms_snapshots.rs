//! The timeline on the Master System and the Game Gear: any cycle reached through a snapshot is the
//! same machine as reached by running, on every model and on PAL, and stepping back over a frame
//! visits the same instructions as forwards; a sound example replays to the same audio log.
//!
//! sprites.s turns the display on and starts its frame interrupt 1,053,214 T-states in (frame
//! 17): the seeks cross that and run into the drawn frames.

mod common;

use common::{assemble_for, snapshots};
use necro_vm::sms::{Model, Options, Region, Sms, Video};
use necro_vm::{Debuggable, Machine, Timeline};

fn rom() -> Vec<u8> {
    assemble_for("sms", "examples/sms/sprites.s")
}

fn opts(model: Model, video: Video) -> Options {
    Options { model, video, region: Region::Export, fm: false }
}

/// The cycles each seek checks: around the snapshots at multiples of 100,000, and in the frames
/// drawn after the start.
const SEEKS: &[u64] = &[0, 99_999, 100_000, 100_001, 256_011, 1_099_999, 1_100_123, 1_199_999];

#[test]
fn seeking_matches_running_on_the_master_system_ii() {
    let rom = rom();
    snapshots::seeking_matches_running(|| Sms::new(&rom, opts(Model::Sms2, Video::Ntsc)).unwrap(), 1_200_000, SEEKS);
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn seeking_matches_running_on_the_first_master_system() {
    let rom = rom();
    snapshots::seeking_matches_running(|| Sms::new(&rom, opts(Model::Sms1, Video::Ntsc)).unwrap(), 1_200_000, SEEKS);
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn seeking_matches_running_on_the_game_gear() {
    let rom = rom();
    snapshots::seeking_matches_running(|| Sms::new(&rom, opts(Model::Gg, Video::Ntsc)).unwrap(), 1_200_000, SEEKS);
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn seeking_matches_running_on_pal() {
    let rom = rom();
    snapshots::seeking_matches_running(|| Sms::new(&rom, opts(Model::Sms2, Video::Pal)).unwrap(), 1_200_000, SEEKS);
}

/// A frame of sprites.s drawing (frame 18, its ghosts moving), stepped back an instruction at a
/// time from a snapshot every 2,000 cycles.
#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let rom = rom();
    let frame = 59_736;
    let mut t = Timeline::new(Sms::new(&rom, opts(Model::Sms2, Video::Ntsc)).unwrap());
    t.run(18 * frame);
    let start = t.m.state_hash();
    // the harness starts from its machine's start: a machine run to frame 18
    let at18 = || {
        let mut m = Sms::new(&rom, opts(Model::Sms2, Video::Ntsc)).unwrap();
        let mut tr = necro_vm::Trace::default();
        while m.cycle() < 18 * frame {
            m.tick(&mut tr);
        }
        m
    };
    assert_eq!(at18().state_hash(), start);
    snapshots::stepping_back_matches_forwards(at18, 19 * frame, 2_000);
}

/// audio.s plays the PSG from frame 13 (819,035 T-states in). A replay from a snapshot taken in the middle of a
/// sample (every 100,000 cycles, which 72 doesn't divide) makes the same state and the same audio
/// log as the run that made it.
#[test]
fn a_replay_from_a_snapshot_mid_sample_makes_the_same_audio() {
    let rom = assemble_for("sms", "examples/sms/audio.s");
    const RUN: u64 = 1_250_000;
    let mut t = Timeline::new(Sms::new(&rom, Options::from_header(&rom)).unwrap());
    t.run(RUN);
    let first = t.audio.clone();
    let hash = t.m.state_hash();
    assert_eq!(first.len(), 2 * (RUN / Sms::SAMPLE_CYCLES) as usize);
    assert!(first.iter().filter(|&&v| v.unsigned_abs() > 500).count() > 1000, "audio.s is playing");
    let snap = 1_200_000;
    assert_ne!(snap % Sms::SAMPLE_CYCLES, 0);
    assert!(t.snapshot_cycles().contains(&snap), "{:?}", t.snapshot_cycles());
    // back to just after the snapshot, before the end of the sample it falls in; the same input
    // again drops the future, audio included, so that sample is made again from the restored
    // mid-sample sums
    let at = snap + 20;
    assert_eq!(at / Sms::SAMPLE_CYCLES, snap / Sms::SAMPLE_CYCLES, "the same sample");
    t.seek(at);
    t.set_input(0, 0);
    assert_eq!(t.audio.len(), 2 * (at / Sms::SAMPLE_CYCLES) as usize);
    assert_eq!(t.frontier(), at);
    t.run(RUN - at);
    assert_eq!(t.cycle(), RUN);
    assert!(t.audio == first, "the audio after the snapshot differs");
    assert_eq!(t.m.state_hash(), hash, "the state after the replay differs");
}
