//! The Mega Drive's sound, state and snapshots, byte for byte: what they were before its FM core
//! became a chip other machines share (`chips::opn`). A change here is a change to what a Mega
//! Drive program hears, or to the snapshot format; neither comes from sharing code.

mod common;

use common::assemble_for;
use necro_vm::genesis::Genesis;
use necro_vm::{fnv64, Machine, Timeline, Writer, FNV_START};

/// Cycles each program is looked at: the last two aren't a sample's end (144 ticks).
const AT: [u64; 3] = [144_000, 700_001, 2_000_055];

/// (program, at each cycle of `AT` the hashes of the audio log so far, the state JSON and the saved
/// components).
const EXPECTED: &[(&str, [[u64; 3]; 3])] = &[
    (
        "examples/genesis/fm.s",
        [
            [10730770211488164773, 12286839792264934293, 3525316816206670679],
            [9042303586879999797, 1692444873811517213, 15754249234616528933],
            [4316002517829970725, 11346534167590731473, 6137398776369109225],
        ],
    ),
    (
        "examples/genesis/audio.s",
        [
            [10730770211488164773, 241168721051767885, 15803498647183522895],
            [14592593631842137597, 7058245214412759016, 2108882911729832884],
            [6736867021041540029, 16181136555105724972, 12503514113856001243],
        ],
    ),
    (
        "examples/genesis/z80.s",
        [
            [10730770211488164773, 9280610019295527807, 5716389015512535925],
            [1708900383215927993, 15234269715862713049, 3336260744439915927],
            [6496352837933316049, 1360053403099664778, 6274878074674379428],
        ],
    ),
    (
        "tests/vm/genesis/ym_timers.s",
        [
            [10730770211488164773, 18202430258588527527, 14600889470849491741],
            [11143459900840697525, 11065307703248398910, 4475792408316317459],
            [5287643934946609141, 13140143420148622262, 12631999677873378550],
        ],
    ),
];

fn pins(program: &str) -> [[u64; 3]; 3] {
    let mut t = Timeline::new(Genesis::new(&assemble_for("genesis", program)).unwrap());
    AT.map(|at| {
        while t.cycle() < at {
            t.run(at - t.cycle());
        }
        let audio = t.audio.iter().fold(FNV_START, |h, s| fnv64(h, &s.to_le_bytes()));
        let state = fnv64(FNV_START, t.m.state_json(&|_| None).as_bytes());
        let mut w = Writer::new();
        t.m.save(&mut w);
        [audio, state, fnv64(FNV_START, &w.buf)]
    })
}

#[test]
fn sound_state_and_snapshots_are_what_they_were() {
    let wrong: Vec<String> = EXPECTED
        .iter()
        .filter_map(|(program, want)| {
            let got = pins(program);
            (got != *want).then(|| format!("    (\"{program}\", {got:?}),"))
        })
        .collect();
    assert!(wrong.is_empty(), "changed:\n{}", wrong.join("\n"));
}
