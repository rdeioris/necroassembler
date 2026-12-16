//! The timeline on the C64: any cycle reached through a snapshot is the same machine as reached by
//! running, and stepping back visits the same instructions as forwards. badlines.s rewrites YSCROLL
//! line by line from a raster IRQ (the snapshots fall in its badlines and its FLD lines); text.s
//! changes the colour RAM every frame; sprites.s moves its 8 sprites (snapshots in their DMA);
//! sid.s plays its three voices through the filter (snapshots mid-note, mid-sample). The trace and
//! the chips' breakpoints only look: with them on, the machine runs to the same state. Every
//! example runs in a debugger session: its events, state, memories and audio.

mod common;

use common::{assemble_for, repo, snapshots};
use necro_vm::c64::timing::CYCLES_PER_FRAME;
use necro_vm::c64::{Roms, C64};
use necro_vm::session::Session;
use necro_vm::{Debuggable, Machine, Trace};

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

/// Over two frames from the start (the stub, then the program's first frame) for badlines.s;
/// sprites.s and sid.s from their second frame, their DMA and their notes under way.
#[test]
fn stepping_back_over_a_frame_matches_forwards() {
    let badlines = prg("badlines.s");
    snapshots::stepping_back_matches_forwards(|| C64::new(&badlines, Roms::default()).unwrap(), 40_000, 2_000);
    for name in ["sprites.s", "sid.s"] {
        let file = prg(name);
        let make = || {
            let mut m = C64::new(&file, Roms::default()).unwrap();
            let mut t = Trace::default();
            while m.bus.vic.frame_count < 2 {
                m.tick(&mut t);
            }
            m
        };
        let from = make().cycle();
        snapshots::stepping_back_matches_forwards(make, from + CYCLES_PER_FRAME, 2_000);
    }
}

/// The trace on, or chip breakpoints set that never stop (`underflow:2B`: no example starts CIA
/// 2's timer B), the machine is the same at every frame as with neither.
#[test]
fn the_trace_and_the_chip_breakpoints_change_nothing() {
    for name in ["badlines.s", "sprites.s", "sid.s", "input.s"] {
        let prg = prg(name);
        let mut plain = C64::new(&prg, Roms::default()).unwrap();
        let mut traced = C64::new(&prg, Roms::default()).unwrap();
        let mut watched = C64::new(&prg, Roms::default()).unwrap();
        watched.set_breakpoints(&["underflow:2B".to_string(), "vicreg:3F".to_string()]).unwrap();
        let (mut off, mut on) = (Trace::default(), Trace::on());
        for frame in 0..6 {
            for _ in 0..CYCLES_PER_FRAME {
                plain.tick(&mut off);
                traced.tick(&mut on);
                let mut quiet = Trace::default();
                watched.tick(&mut quiet);
                assert!(watched.take_stop().is_none(), "{name}");
            }
            assert_eq!(plain.state_hash(), traced.state_hash(), "{name}, frame {frame}");
            assert_eq!(plain.state_hash(), watched.state_hash(), "{name}, frame {frame}");
            assert!(on.runs.iter().any(|r| r.lane == necro_vm::Lane::VicDma), "{name}");
            on.keep_open();
        }
    }
}

/// Each example in a session as the playground drives it: three frames, a step back and forth,
/// every lane's events over the last frame, the state (with its description's lanes and spaces),
/// each space's memory, the audio.
#[test]
fn every_example_runs_in_a_session() {
    let mut names: Vec<String> = std::fs::read_dir(repo("examples/c64"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    assert!(names.len() >= 7);
    let lanes: Vec<String> = C64::lanes().iter().map(|l| l.name()).collect();
    for name in names {
        let mut s = Session::new(C64::new(&prg(&name), Roms::default()).unwrap(), &[]);
        let r = s.run(3 * CYCLES_PER_FRAME);
        assert!(r.ends_with("\"stop\":null}"), "{name}: {r}");
        // to an instruction's end, then 3 back and 3 forwards
        let end = s.step_instr(1);
        s.step_instr(-3);
        s.step_instr(3);
        assert_eq!(s.t.cycle(), end, "{name}");
        let events = s.events(end - CYCLES_PER_FRAME, end, &lanes, 800);
        for lane in ["6502", "bus", "line"] {
            assert!(events.contains(&format!("\"lane\":\"{lane}\"")), "{name}: no {lane}");
        }
        let state = s.state();
        assert!(state.starts_with("{\"machine\":\"c64\","), "{name}");
        assert_eq!(state.matches('{').count(), state.matches('}').count(), "{name}");
        for space in C64::spaces() {
            assert_eq!(s.memory(0, 16, space).len(), 16, "{name}: {space}");
        }
        assert!(!s.audio(0, end).is_empty(), "{name}");
    }
}
