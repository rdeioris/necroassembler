//! The timeline: any cycle of a run can be revisited. A snapshot is taken every `every` cycles;
//! memories are stored as the pages written since the previous snapshot, with a full keyframe
//! every 16th. Going to a cycle restores the nearest snapshot at or before it and runs forward.
//! When the snapshots outgrow the budget, older ones are thinned (every second, then every
//! fourth...), merging their pages into the next, so the start always stays reachable.
//!
//! Runs record no events: `events` replays the range asked for (at most `every` cycles of extra
//! work) and caches it.

use crate::{Machine, Reader, Stop, Trace, Writer};

const KEYFRAME_EVERY: u32 = 16;
/// How far `find` looks past the furthest cycle reached, in snapshot intervals.
const FIND_AHEAD: u64 = 50;

pub struct Snapshot {
    pub cycle: u64,
    full: bool,
    state: Vec<u8>,
    /// (memory, page, bytes), sorted by memory and page.
    pages: Vec<(u8, u32, Box<[u8]>)>,
}

impl Snapshot {
    fn size(&self) -> usize {
        self.state.len() + self.pages.iter().map(|p| p.2.len() + 16).sum::<usize>()
    }
}

pub struct Timeline<M: Machine> {
    pub m: M,
    /// Cycles between snapshots.
    pub every: u64,
    /// Bytes the snapshots may use.
    pub budget: usize,
    snaps: Vec<Snapshot>,
    used: usize,
    frontier: u64,
    /// The next snapshot must be full: dirty bits are only relative to a restore.
    next_full: bool,
    since_full: u32,
    inputs: Vec<(u64, u32, u32)>,
    cache: Option<(u64, u64, Trace)>,
    /// Where the next thinning removal happens; persists so removals sweep the whole range.
    thin_at: usize,
}

impl<M: Machine> Timeline<M> {
    pub fn new(m: M) -> Self {
        let mut t = Timeline {
            m,
            every: 100_000,
            budget: 256 << 20,
            snaps: vec![],
            used: 0,
            frontier: 0,
            next_full: true,
            since_full: 0,
            inputs: vec![],
            cache: None,
            thin_at: 1,
        };
        t.frontier = t.m.cycle();
        t.snapshot();
        t
    }

    pub fn cycle(&self) -> u64 {
        self.m.cycle()
    }
    /// The furthest cycle reached.
    pub fn frontier(&self) -> u64 {
        self.frontier
    }
    pub fn snapshots(&self) -> usize {
        self.snaps.len()
    }

    fn snapshot(&mut self) {
        let full = self.next_full || self.since_full + 1 >= KEYFRAME_EVERY;
        let mut w = Writer::new();
        self.m.save(&mut w);
        let mut pages = vec![];
        for (i, mem) in self.m.memories().iter().enumerate() {
            let list: Vec<usize> = if full { (0..mem.pages()).collect() } else { mem.dirty_pages() };
            for p in list {
                pages.push((i as u8, p as u32, mem.page(p).to_vec().into_boxed_slice()));
            }
        }
        for mem in self.m.memories_mut() {
            mem.clear_dirty();
        }
        let s = Snapshot { cycle: self.m.cycle(), full, state: w.buf, pages };
        self.used += s.size();
        self.snaps.push(s);
        self.since_full = if full { 0 } else { self.since_full + 1 };
        self.next_full = false;
        if self.used > self.budget {
            self.thin();
        }
    }

    /// Removes every second snapshot, oldest first (keeping the first and the newest), and
    /// starts over when it reaches the end, until the snapshots fit the budget.
    fn thin(&mut self) {
        while self.used > self.budget && self.snaps.len() > 2 {
            if self.thin_at >= self.snaps.len() - 1 {
                self.thin_at = 1;
            }
            self.remove(self.thin_at);
            self.thin_at += 1;
        }
    }

    /// Removes snapshot `j`, giving the pages the next one lacks to it.
    fn remove(&mut self, j: usize) {
        let gone = self.snaps.remove(j);
        self.used -= gone.size();
        let next = &mut self.snaps[j];
        self.used -= next.size();
        for page in gone.pages {
            if next.pages.binary_search_by_key(&(page.0, page.1), |p| (p.0, p.1)).is_err() {
                next.pages.push(page);
            }
        }
        next.pages.sort_by_key(|p| (p.0, p.1));
        next.full |= gone.full;
        self.used += next.size();
    }

    fn restore(&mut self, k: usize) {
        self.m.restore(&mut Reader::new(&self.snaps[k].state));
        let mut mems = self.m.memories_mut();
        let mut done: Vec<Vec<bool>> = mems.iter().map(|m| vec![false; m.pages()]).collect();
        let mut j = k;
        loop {
            for (mi, p, data) in &self.snaps[j].pages {
                let (mi, p) = (*mi as usize, *p as usize);
                if !done[mi][p] {
                    mems[mi].set_page(p, data);
                    done[mi][p] = true;
                }
            }
            if self.snaps[j].full || j == 0 {
                break;
            }
            j -= 1;
        }
        for m in mems.iter_mut() {
            m.clear_dirty();
        }
        self.next_full = true;
    }

    /// One cycle, applying the inputs logged for it and taking a snapshot when one is due.
    fn step_with(&mut self, trace: &mut Trace) -> Option<Stop> {
        let c = self.m.cycle();
        for k in 0..self.inputs.len() {
            let (ic, port, v) = self.inputs[k];
            if ic == c {
                self.m.input(port, v);
            }
        }
        self.m.tick(trace);
        let stop = self.m.take_stop();
        let c = self.m.cycle();
        if c > self.frontier {
            self.frontier = c;
            if c % self.every == 0 {
                self.snapshot();
            }
        }
        stop
    }

    /// Runs up to `max` cycles; stops early at a breakpoint or error.
    pub fn run(&mut self, max: u64) -> Option<Stop> {
        let mut quiet = Trace::default();
        for _ in 0..max {
            if let Some(why) = self.m.halted() {
                return Some(Stop::Error(why));
            }
            if let Some(s) = self.step_with(&mut quiet) {
                return Some(s);
            }
        }
        None
    }

    /// Goes to `target` (breakpoints are ignored on the way). Stops early if the machine halts.
    pub fn seek(&mut self, target: u64) {
        let c = self.m.cycle();
        if target < c || target - c > self.every {
            let k = self.snaps.partition_point(|s| s.cycle <= target).max(1) - 1;
            if !(target >= c && self.snaps[k].cycle <= c) {
                self.restore(k);
            }
        }
        let mut quiet = Trace::default();
        while self.m.cycle() < target && self.m.halted().is_none() {
            self.step_with(&mut quiet);
        }
    }

    /// Runs until an instruction finishes; returns the cycle.
    pub fn step_instr(&mut self) -> u64 {
        let mut quiet = Trace::default();
        for _ in 0..10_000_000 {
            if self.m.halted().is_some() {
                break;
            }
            self.step_with(&mut quiet);
            if self.m.retired().is_some() {
                break;
            }
        }
        self.cycle()
    }

    /// Goes back to the last cycle before this one where an instruction finished.
    pub fn step_back_instr(&mut self) -> u64 {
        let cur = self.cycle();
        let mut end = cur;
        let mut quiet = Trace::default();
        loop {
            let k = self.snaps.partition_point(|s| s.cycle < end).max(1) - 1;
            let start = self.snaps[k].cycle;
            self.seek(start);
            let mut last = None;
            while self.cycle() < end && self.m.halted().is_none() {
                self.step_with(&mut quiet);
                if self.m.retired().is_some() && self.cycle() < cur {
                    last = Some(self.cycle());
                }
            }
            if let Some(c) = last {
                self.seek(c);
                return c;
            }
            if k == 0 {
                self.seek(start);
                return start;
            }
            end = start;
        }
    }

    /// The events of cycles `from..to`, replayed; the cursor doesn't move.
    pub fn events(&mut self, from: u64, to: u64) -> &Trace {
        let hit = matches!(&self.cache, Some((f, t, _)) if *f == from && *t == to);
        if !hit {
            let cur = self.cycle();
            self.seek(from);
            let mut t = Trace::on();
            while self.cycle() < to && self.m.halted().is_none() {
                self.step_with(&mut t);
            }
            self.seek(cur);
            self.cache = Some((from, to, t));
        }
        &self.cache.as_ref().unwrap().2
    }

    /// The cursor just after the first event (forwards) or the last one (backwards) from `from`
    /// whose kind and text match. Forwards it looks up to 50 snapshot intervals past the
    /// furthest cycle reached.
    pub fn find(&mut self, from: u64, forward: bool, pred: &dyn Fn(&str, &str) -> bool) -> Option<u64> {
        let chunk = self.every;
        let hits = |t: &Trace, a: u64, b: u64| -> Vec<u64> {
            let p = t.points.iter().filter(|p| p.cycle >= a && p.cycle < b && pred(p.kind, &p.text)).map(|p| p.cycle);
            let r = t.runs.iter().filter(|r| r.from >= a && r.from < b && pred(r.kind, &r.text)).map(|r| r.from);
            p.chain(r).collect()
        };
        if forward {
            let limit = self.frontier.max(from) + FIND_AHEAD * chunk;
            let mut a = from;
            while a < limit {
                let b = a + chunk;
                let t = self.events(a, b).clone();
                if let Some(c) = hits(&t, a, b).into_iter().min() {
                    return Some(c + 1);
                }
                if self.m.halted().is_some() && self.frontier < b {
                    return None;
                }
                a = b;
            }
        } else {
            let mut b = from.saturating_sub(1);
            while b > 0 {
                let a = b.saturating_sub(chunk);
                let t = self.events(a, b).clone();
                if let Some(c) = hits(&t, a, b).into_iter().max() {
                    return Some(c + 1);
                }
                b = a;
            }
        }
        None
    }

    /// Changes an input at the cursor. Later snapshots are dropped: the future changed.
    pub fn set_input(&mut self, port: u32, value: u32) {
        let c = self.cycle();
        self.inputs.retain(|&(ic, p, _)| !(ic >= c && p == port));
        self.inputs.push((c, port, value));
        self.inputs.sort_by_key(|i| i.0);
        while self.snaps.len() > 1 && self.snaps.last().unwrap().cycle > c {
            let s = self.snaps.pop().unwrap();
            self.used -= s.size();
        }
        self.frontier = c;
        self.next_full = true;
        self.cache = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Lane, PagedMem, Reader, Writer};

    /// Writes a pseudo-random word every cycle; "retires" an instruction every third cycle.
    struct Toy {
        cycle: u64,
        x: u32,
        mem: PagedMem,
        retired: Option<u32>,
        halt_at: u64,
        stop: Option<Stop>,
    }

    impl Toy {
        fn new() -> Toy {
            Toy { cycle: 0, x: 0x1234_5678, mem: PagedMem::new(64 * 1024), retired: None, halt_at: u64::MAX, stop: None }
        }
    }

    impl Machine for Toy {
        fn cycle(&self) -> u64 {
            self.cycle
        }
        fn tick(&mut self, t: &mut Trace) {
            if self.halted().is_some() {
                return;
            }
            self.x ^= self.x << 13;
            self.x ^= self.x >> 17;
            self.x ^= self.x << 5;
            let a = (self.x as usize % (self.mem.len() / 4)) * 4;
            self.mem.write32(a, self.cycle as u32);
            self.retired = (self.cycle % 3 == 0).then_some(self.cycle as u32);
            let c = self.cycle;
            t.point(Lane::Bios, c, "write", || format!("{a:x}"));
            self.cycle += 1;
            if self.cycle == self.halt_at {
                self.stop = Some(Stop::Error("halt".into()));
            }
        }
        fn retired(&self) -> Option<u32> {
            self.retired
        }
        fn take_stop(&mut self) -> Option<Stop> {
            self.stop.take()
        }
        fn halted(&self) -> Option<String> {
            (self.cycle >= self.halt_at).then(|| "halt".to_string())
        }
        fn save(&self, w: &mut Writer) {
            w.u64(self.cycle);
            w.u32(self.x);
            w.opt_u32(self.retired);
        }
        fn restore(&mut self, r: &mut Reader) {
            self.cycle = r.u64();
            self.x = r.u32();
            self.retired = r.opt_u32();
        }
        fn memories(&self) -> Vec<&PagedMem> {
            vec![&self.mem]
        }
        fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
            vec![&mut self.mem]
        }
    }

    fn hash_at(c: u64) -> u64 {
        let mut m = Toy::new();
        let mut t = Trace::default();
        while m.cycle() < c {
            m.tick(&mut t);
        }
        m.state_hash()
    }

    fn timeline() -> Timeline<Toy> {
        let mut t = Timeline::new(Toy::new());
        t.every = 1000;
        t
    }

    #[test]
    fn seeking_back_gives_the_same_state_as_running_forward() {
        let mut t = timeline();
        assert_eq!(t.run(10_500), None);
        t.seek(7_250);
        assert_eq!(t.cycle(), 7_250);
        assert_eq!(t.m.state_hash(), hash_at(7_250));
        t.seek(10_400);
        assert_eq!(t.m.state_hash(), hash_at(10_400));
    }

    #[test]
    fn thinning_keeps_every_cycle_reachable() {
        let mut t = timeline();
        t.budget = 400 * 1024; // a full snapshot of the toy is 64 KB
        t.run(50_000);
        assert!(t.snapshots() < 50, "thinned: {} snapshots", t.snapshots());
        for c in [0, 1, 12_345, 31_000, 49_999] {
            t.seek(c);
            assert_eq!(t.m.state_hash(), hash_at(c), "cycle {c}");
        }
    }

    #[test]
    fn thinning_spreads_the_snapshots_over_the_whole_run() {
        let mut t = timeline();
        t.budget = 1000 * 1024;
        t.run(50_000);
        let cycles: Vec<u64> = t.snaps.iter().map(|s| s.cycle).collect();
        let gap = cycles.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert!(gap <= 12_500, "largest gap {gap} in {cycles:?}");
    }

    #[test]
    fn going_past_the_frontier_after_a_seek_still_snapshots_correctly() {
        let mut t = timeline();
        t.run(5_000);
        t.seek(2_500);
        t.run(5_000); // to 7,500: snapshots after 5,000 follow a restore
        t.seek(6_100);
        assert_eq!(t.m.state_hash(), hash_at(6_100));
    }

    #[test]
    fn steps_by_instruction() {
        let mut t = timeline();
        t.run(1000);
        // instructions finish on reaching cycles 1, 4, 7, ... 997, 1000
        assert_eq!(t.step_back_instr(), 997);
        assert_eq!(t.step_back_instr(), 994);
        assert_eq!(t.step_instr(), 997);
        t.seek(1001); // snapshot boundary at 1000: the previous one is in the window before
        assert_eq!(t.step_back_instr(), 1000);
    }

    #[test]
    fn events_are_replayed_without_moving_the_cursor() {
        let mut t = timeline();
        t.run(3000);
        let e = t.events(500, 600).clone();
        assert_eq!(e.points.len(), 100);
        assert_eq!(e.points[0].cycle, 500);
        assert_eq!(t.cycle(), 3000);
    }

    #[test]
    fn find_goes_both_ways() {
        let mut t = timeline();
        t.run(3000);
        let text = t.events(250, 251).points[0].text.clone();
        let q = text.clone();
        assert_eq!(t.find(100, true, &|k, s| k == "write" && s == q), Some(251));
        assert_eq!(t.find(2000, false, &|k, s| k == "write" && s == text), Some(251));
    }

    #[test]
    fn a_halted_machine_stops_the_run() {
        let mut m = Toy::new();
        m.halt_at = 5000;
        let mut t = Timeline::new(m);
        t.every = 1000;
        assert_eq!(t.run(10_000), Some(Stop::Error("halt".into())));
        assert_eq!(t.cycle(), 5000);
        assert_eq!(t.run(10), Some(Stop::Error("halt".into())));
        t.seek(4000); // before the halt: running again works
        assert_eq!(t.run(10), None);
    }
}
