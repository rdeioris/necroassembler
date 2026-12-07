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
        if t.cycle() % 97 == 0 {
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
    t.run(1_200_000);
    // cycles where the GPU is drawing, found by running; state_json is slow, so it is only asked
    // at every 97th cycle, and picks are kept more than 100,000 cycles apart so they fall in
    // different snapshot ranges
    let mut p = Psx::new(&exe, None).unwrap();
    let mut tr = Trace::default();
    let mut picks: Vec<u64> = vec![];
    while p.cycle() < 1_200_000 && picks.len() < 6 {
        p.tick(&mut tr);
        let c = p.cycle();
        if c % 97 != 0 || picks.last().is_some_and(|&last| c <= last + 100_000) {
            continue;
        }
        let s = p.state_json(&|_| None);
        if !s.contains("\"drawing\":null") {
            picks.push(c);
        }
    }
    assert!(!picks.is_empty(), "the example keeps the GPU busy");
    for c in picks {
        t.seek(c);
        assert_eq!(t.m.state_hash(), hash_by_running(&exe, c), "cycle {c}");
    }
}
