//! The timeline on a real program: any cycle reached through a snapshot is the same machine as
//! reached by running, and stepping back over a frame visits the same instructions as forwards.

mod common;

use common::assemble;
use necro_vm::psx::Psx;
use necro_vm::timeline::Found;
use necro_vm::{Machine, Timeline, Trace};

fn program() -> Vec<u8> {
    assemble("examples/psx/interrupts.s")
}

fn hash_by_running(exe: &[u8], cycles: u64) -> u64 {
    let mut p = Psx::new(exe, None).unwrap();
    let mut t = Trace::default();
    while p.cycle() < cycles {
        p.tick(&mut t);
    }
    p.state_hash()
}

#[test]
fn seeking_matches_running() {
    let exe = program();
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    t.run(1_500_000);
    for c in [0, 99_999, 100_000, 100_001, 777_777, 1_234_567] {
        t.seek(c);
        assert_eq!(t.m.state_hash(), hash_by_running(&exe, c), "cycle {c}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn stepping_back_over_a_frame_matches_forwards() {
    let exe = program();
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    // a step back replays from the snapshot before it: dense snapshots keep a frame's worth of
    // steps (about 300,000) fast, and put many boundaries in the walk
    t.every = 2_000;
    let mut forward = vec![];
    while t.cycle() < 571_212 {
        forward.push((t.step_instr(), t.m.retired()));
    }
    forward.pop(); // the last one is the start of the walk back
    let mut back = vec![];
    while back.len() < forward.len() {
        let c = t.step_back_instr();
        back.push((c, t.m.retired()));
    }
    back.reverse();
    assert_eq!(forward, back);
}

/// Where each run of `kind` starts in cycles `0..cycles`, from one trace of the whole range.
fn run_starts(exe: &[u8], cycles: u64, kind: &str) -> Vec<u64> {
    let mut p = Psx::new(exe, None).unwrap();
    let mut t = Trace::on();
    while p.cycle() < cycles {
        p.tick(&mut t);
    }
    let mut starts: Vec<u64> = t.runs.iter().filter(|r| r.kind == kind).map(|r| r.from).collect();
    starts.sort();
    starts.dedup();
    starts
}

/// Chains searches as the debugger's Next and Previous buttons do, going on after each stop.
fn chain(t: &mut Timeline<Psx>, from: u64, forward: bool, kind: &str, until: impl Fn(u64) -> bool) -> Vec<u64> {
    let mut hits = vec![];
    let mut c = from;
    loop {
        match t.find(c, forward, &|k, _| k == kind) {
            Found::At(n) if !until(n) => {
                hits.push(n - 1);
                c = n;
            }
            Found::Stopped(n) if !until(n) => c = n,
            _ => return hits,
        }
    }
}

#[test]
fn chained_searches_find_each_run_once_where_it_starts() {
    let exe = assemble("examples/psx/dma.s");
    // dma.s stalls every few cycles from about 70,000 on
    let (start, end) = (80_000, 100_000);
    let stalls: Vec<u64> = run_starts(&exe, end, "stall").into_iter().filter(|&c| c >= start).collect();
    assert!(stalls.len() > 1000, "dma.s stalls: {}", stalls.len());
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    // short intervals, so searches go on across many piece boundaries
    t.every = 200;
    t.run(end);
    let forward = chain(&mut t, start, true, "stall", |n| n > end);
    assert_eq!(forward, stalls, "forwards");
    let mut back = chain(&mut t, end + 1, false, "stall", |n| n <= start);
    back.reverse();
    assert_eq!(back, stalls, "backwards");
    assert_eq!(t.cycle(), end, "the cursor stays");
}

#[test]
fn the_stall_at_a_snapshot_is_the_one_seen_running() {
    let exe = assemble("examples/psx/dma.s");
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    t.every = 97; // dma.s stalls in a loop of 6 cycles: snapshots must not keep its phase
    t.run(80_000);
    let mut seen = vec![];
    while t.cycle() < 100_000 {
        t.run(1);
        if t.cycle().is_multiple_of(97) {
            seen.push((t.cycle(), t.m.cpu.stall_now));
        }
    }
    assert!(seen.iter().filter(|s| s.1.is_some()).count() > 5, "stalls at snapshot cycles: {seen:?}");
    for &(c, stall) in &seen {
        t.seek(0);
        t.seek(c); // lands on the snapshot taken at c
        assert_eq!(t.m.cpu.stall_now, stall, "cycle {c}");
    }
}

#[test]
fn seeking_into_gpu_work_matches_running() {
    let exe = assemble("examples/psx/polygons.s");
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    // a snapshot every 1,000 cycles, and a budget big enough to keep them all: a keyframe is a
    // few MB, so the default budget would thin out most of them. Only seek(c) restores a
    // snapshot; seek(c + 1) and seek(c + 3000) replay forward from it.
    t.every = 1_000;
    t.budget = 1 << 30;
    t.run(1_200_000);
    // snapshot cycles where the GPU is drawing, has words in its FIFO, or has an upload in
    // progress, found by running; state_json is slow, so it is only asked at snapshot cycles, and
    // picks are kept more than 50,000 cycles apart. polygons.s never has a download in progress,
    // so downloads are covered by the gpu/mod.rs unit tests.
    let mut p = Psx::new(&exe, None).unwrap();
    let mut tr = Trace::default();
    let mut picks: Vec<(u64, &str)> = vec![];
    while p.cycle() < 1_190_000 && picks.len() < 8 {
        p.tick(&mut tr);
        let c = p.cycle();
        if !c.is_multiple_of(1_000) || picks.last().is_some_and(|&(last, _)| c <= last + 50_000) {
            continue;
        }
        let s = p.state_json(&|_| None);
        let kind = if !s.contains("\"upload\":null") {
            "upload"
        } else if !s.contains("\"drawing\":null") {
            "drawing"
        } else if !s.contains("\"depth\":0,\"fifo\"") {
            "fifo"
        } else {
            continue;
        };
        picks.push((c, kind));
    }
    assert!(picks.len() >= 3, "the example keeps the GPU busy: {picks:?}");
    let kept = t.snapshot_cycles();
    assert_eq!(kept.len(), 1_201, "every snapshot is kept: {} taken", t.snapshots());
    for (c, kind) in picks {
        assert!(kept.contains(&c), "no snapshot at {c} ({kind})");
        for target in [c, c + 1, c + 3000] {
            t.seek(target);
            assert_eq!(t.m.state_hash(), hash_by_running(&exe, target), "cycle {target} (from {kind} at {c})");
        }
    }
}

#[test]
fn audio_is_the_same_whether_run_or_replayed() {
    let exe = assemble("examples/psx/audio.s");
    let mut a = Timeline::new(Psx::new(&exe, None).unwrap());
    a.run(3_000_000);
    let mut b = Timeline::new(Psx::new(&exe, None).unwrap());
    b.run(1_000_000);
    b.seek(200_000);
    b.run(2_800_000);
    assert_eq!(a.audio.len(), 2 * (3_000_000 / 768) as usize);
    assert_eq!(a.audio, b.audio);
    assert!(a.audio.iter().any(|&s| s != 0), "audio.s makes sound");
    b.seek(2_000_000);
    assert_eq!(b.m.state_hash(), {
        let mut c = Timeline::new(Psx::new(&exe, None).unwrap());
        c.seek(2_000_000);
        c.m.state_hash()
    });
}
