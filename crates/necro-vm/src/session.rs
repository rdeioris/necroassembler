//! A debugging session on a program, as the playground's debugger uses it through WASM
//! (crates/necro-wasm/src/debugger.rs). It owns the timeline and the program's line table, and
//! answers in JSON. It works on any machine that is `Debuggable`: what differs between machines
//! (their lanes, memory spaces, breakpoints and state) the machine says itself.

use crate::json::{arr, obj, str};
use crate::timeline::Found;
use crate::{merge, Debuggable, Lane, Stop, Timeline};
use std::collections::HashMap;

/// The default widest range `events` replays (`Debuggable::EVENTS_MAX`); wider views get nothing
/// until zoomed in. The PlayStation's pipeline starts a run almost every cycle, so this many cycles
/// already make a couple of million runs.
pub const EVENTS_MAX: u64 = 500_000;
/// The most points `events` returns.
pub const POINTS_MAX: usize = 5000;

/// One line of the assembler's listing.
pub struct Line {
    pub file: String,
    pub line: u32,
    pub address: u32,
    /// Where the line's bytes are in the assembler's output (a ROM offset on a cartridge).
    pub offset: u32,
    pub length: u32,
}

fn stop_json(cycle: u64, stop: Option<Stop>) -> String {
    let stop = match stop {
        None => "null".to_string(),
        Some(Stop::Breakpoint(w)) => obj(&[("kind", str("breakpoint")), ("text", str(&w))]),
        Some(Stop::Error(w)) => obj(&[("kind", str("error")), ("text", str(&w))]),
    };
    obj(&[("cycle", cycle.to_string()), ("stop", stop)])
}

pub struct Session<M: Debuggable> {
    pub t: Timeline<M>,
    /// The line key (`Debuggable::listing_key`) of each word of code or data -> (file, line).
    lines: HashMap<u32, (String, u32)>,
}

impl<M: Debuggable> Session<M> {
    pub fn new(m: M, listing: &[Line]) -> Session<M> {
        let mut lines = HashMap::new();
        for l in listing.iter().filter(|l| l.length > 0 && m.lists(l)) {
            for k in (0..l.length).step_by(M::CODE_STEP as usize) {
                lines.entry(M::listing_key(l, k)).or_insert_with(|| (l.file.clone(), l.line));
            }
        }
        let mut t = Timeline::new(m);
        t.every = M::SNAPSHOT_EVERY;
        t.find_budget = M::FIND_BUDGET;
        Session { t, lines }
    }

    /// The source line at `pc`, looked up by `Debuggable::line_key(pc)`; a machine that keys its
    /// listing by something else passes its own keys here (see `Debuggable::listing_key`).
    pub fn line_of(&self, pc: u32) -> Option<(String, u32)> {
        self.lines.get(&M::line_key(pc)).cloned()
    }

    pub fn run(&mut self, max: u64) -> String {
        let stop = self.t.run(max);
        stop_json(self.t.cycle(), stop)
    }

    /// Back to the last breakpoint hit (or error) before the cursor; with none, to the start.
    pub fn run_back(&mut self) -> String {
        let stop = self.t.run_back();
        stop_json(self.t.cycle(), stop)
    }

    /// Forwards (stopping at a breakpoint) or backwards by `n` cycles.
    pub fn step_cycle(&mut self, n: i64) -> u64 {
        if n >= 0 {
            self.t.run(n as u64);
        } else {
            self.t.seek(self.t.cycle().saturating_sub(n.unsigned_abs()));
        }
        self.t.cycle()
    }

    pub fn step_instr(&mut self, n: i64) -> u64 {
        for _ in 0..n.unsigned_abs() {
            if n > 0 {
                self.t.step_instr();
            } else {
                self.t.step_back_instr();
            }
        }
        self.t.cycle()
    }

    pub fn seek(&mut self, cycle: u64) {
        self.t.seek(cycle);
    }

    /// An input (a controller's buttons) from the cursor on. The change is recorded, so replays
    /// see it; whatever was recorded after the cursor is gone.
    pub fn set_input(&mut self, port: u32, value: u32) {
        self.t.set_input(port, value);
    }

    /// Replaces the breakpoints (each machine parses its own forms).
    pub fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.t.m.set_breakpoints(list)
    }

    pub fn state(&self) -> String {
        let s = self.t.m.state_json(&|pc| self.line_of(pc));
        format!("{},\"frontier\":{},\"audiofull\":{}}}", &s[..s.len() - 1], self.t.frontier(), self.t.audio_full)
    }

    /// The audio log's samples made in cycles `from..to`, interleaved left and right.
    pub fn audio(&self, from: u64, to: u64) -> Vec<i16> {
        let log = &self.t.audio;
        let a = ((from / M::SAMPLE_CYCLES) as usize * 2).min(log.len());
        let b = ((to / M::SAMPLE_CYCLES) as usize * 2).min(log.len()).max(a);
        log[a..b].to_vec()
    }

    /// The audio's lowest and highest sample per pixel over `from..to`: minL, maxL, minR, maxR.
    pub fn audio_peaks(&self, from: u64, to: u64, width: u32) -> Vec<i16> {
        let mut out = vec![0i16; width as usize * 4];
        let span = (to.saturating_sub(from)).max(1) as f64 / width.max(1) as f64;
        for px in 0..width as u64 {
            let a = from + (px as f64 * span) as u64;
            let b = (from + ((px + 1) as f64 * span) as u64).max(a + M::SAMPLE_CYCLES);
            let s = self.audio(a, b);
            if s.is_empty() {
                continue;
            }
            let (l, r): (Vec<i16>, Vec<i16>) = s.chunks(2).map(|c| (c[0], c[1])).unzip();
            let o = &mut out[px as usize * 4..px as usize * 4 + 4];
            o.copy_from_slice(&[
                *l.iter().min().unwrap(),
                *l.iter().max().unwrap(),
                *r.iter().min().unwrap(),
                *r.iter().max().unwrap(),
            ]);
        }
        out
    }

    /// Bytes without side effects from one of the machine's spaces (`Debuggable::spaces`; an
    /// unknown one reads as the first, the CPU's). At most `MEMORY_MAX` bytes (the largest
    /// space's size) are read, so a huge `len` from the page cannot exhaust the WASM memory.
    pub fn memory(&self, addr: u32, len: u32, space: &str) -> Vec<u8> {
        let space = if M::spaces().contains(&space) { space } else { M::spaces()[0] };
        (0..len.min(M::MEMORY_MAX)).map(|k| self.t.m.peek(space, addr.wrapping_add(k))).collect()
    }

    /// The runs (merged to `width` pixels) and points of `lanes` in cycles `from..to`, up to
    /// the furthest cycle reached.
    pub fn events(&mut self, from: u64, to: u64, lanes: &[String], width: u32) -> String {
        let empty = |wide: bool| obj(&[("runs", "[]".into()), ("points", "[]".into()), ("too_wide", wide.to_string())]);
        if to.saturating_sub(from) > M::EVENTS_MAX {
            return empty(true);
        }
        let to = to.min(self.t.frontier().max(self.t.cycle()));
        if to <= from {
            return empty(false);
        }
        let all = M::lanes();
        let want: Vec<Lane> = lanes.iter().filter_map(|l| Lane::parse(l, &all)).collect();
        let trace = self.t.events(from, to);
        let runs = trace.runs.iter().filter(|r| want.contains(&r.lane));
        let runs = arr(merge(runs, from, to - 1, width).iter().map(|r| {
            obj(&[
                ("lane", str(&r.lane.name())),
                ("from", r.from.to_string()),
                ("to", r.to.to_string()),
                ("kind", str(r.kind)),
                ("text", str(&r.text)),
            ])
        }));
        let points = arr(trace.points.iter().filter(|p| want.contains(&p.lane)).take(POINTS_MAX).map(|p| {
            obj(&[
                ("lane", str(&p.lane.name())),
                ("cycle", p.cycle.to_string()),
                ("kind", str(p.kind)),
                ("text", str(&p.text)),
            ])
        }));
        obj(&[("runs", runs), ("points", points), ("too_wide", "false".into())])
    }

    /// The cycle just after the next (or previous) event of `kind` (any if empty) whose text
    /// contains `query` (any case); see Timeline::find, which stops after a budget of replays.
    pub fn find(&mut self, kind: &str, query: &str, from: u64, forward: bool) -> Found {
        let q = query.to_lowercase();
        self.t.find(from, forward, &|k, text| {
            (kind.is_empty() || k == kind) && (q.is_empty() || text.to_lowercase().contains(&q))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx::exe::tests::exe_bytes;
    use crate::psx::Psx;
    use crate::{Machine, PagedMem, Reader, Trace, Writer};

    /// Every machine's description gives its EVENTS_MAX as `eventsMax`, which the playground's and
    /// VS Code's timelines read: the two can't drift apart.
    #[test]
    fn descriptions_give_their_events_max() {
        fn check<M: Debuggable>() {
            let d = M::DESCRIPTION.expect(M::TARGET);
            assert!(d.contains(&format!(r#""eventsMax":{},"#, M::EVENTS_MAX)), "{}: {d}", M::TARGET);
        }
        check::<Psx>();
        check::<crate::genesis::Genesis>();
        check::<crate::neogeo::NeoGeo>();
        check::<crate::nes::Nes>();
        check::<crate::atari2600::Atari2600>();
        check::<crate::apple2::Apple2>();
        check::<crate::c64::C64>();
    }

    /// A machine that only counts cycles, with its own snapshot interval and search budget.
    struct Counter {
        cycle: u64,
        mem: PagedMem,
    }

    impl Machine for Counter {
        fn cycle(&self) -> u64 {
            self.cycle
        }
        fn tick(&mut self, _t: &mut Trace) {
            self.cycle += 1;
        }
        fn retired(&self) -> Option<u32> {
            None
        }
        fn take_stop(&mut self) -> Option<Stop> {
            None
        }
        fn halted(&self) -> Option<String> {
            None
        }
        fn save(&self, w: &mut Writer) {
            w.u64(self.cycle);
        }
        fn restore(&mut self, r: &mut Reader) {
            self.cycle = r.u64();
        }
        fn memories(&self) -> Vec<&PagedMem> {
            vec![&self.mem]
        }
        fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
            vec![&mut self.mem]
        }
    }

    impl Debuggable for Counter {
        const TARGET: &'static str = "counter";
        const CODE_STEP: u32 = 1;
        const SNAPSHOT_EVERY: u64 = 100;
        const FIND_BUDGET: u64 = 3;
        const SAMPLE_CYCLES: u64 = 1;
        const MEMORY_MAX: u32 = 16;
        fn lanes() -> Vec<Lane> {
            vec![]
        }
        fn line_key(addr: u32) -> u32 {
            addr
        }
        fn spaces() -> &'static [&'static str] {
            &["cpu"]
        }
        fn peek(&self, _space: &str, _addr: u32) -> u8 {
            0
        }
        fn state_json(&self, _line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
            "{}".to_string()
        }
        fn set_breakpoints(&mut self, _list: &[String]) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_machines_snapshot_interval_and_search_budget_reach_its_timeline() {
        let mut s = Session::new(Counter { cycle: 0, mem: PagedMem::new(16) }, &[]);
        assert_eq!((s.t.every, s.t.find_budget), (100, 3));
        assert_ne!(Counter::FIND_BUDGET, crate::timeline::FIND_BUDGET);
        // nothing ever matches: one search replays 3 intervals of 100 cycles, and says where it got to
        assert_eq!(s.find("nothing", "", 1, true), Found::Stopped(301));
    }

    /// The counter running banked code: its listing is keyed by the bytes' offset in the output,
    /// as the Master System's is, and its `line_key` leaves those keys as they are.
    struct Banked(Counter);

    impl Machine for Banked {
        fn cycle(&self) -> u64 {
            self.0.cycle()
        }
        fn tick(&mut self, t: &mut Trace) {
            self.0.tick(t)
        }
        fn retired(&self) -> Option<u32> {
            None
        }
        fn take_stop(&mut self) -> Option<Stop> {
            None
        }
        fn halted(&self) -> Option<String> {
            None
        }
        fn save(&self, w: &mut Writer) {
            self.0.save(w)
        }
        fn restore(&mut self, r: &mut Reader) {
            self.0.restore(r)
        }
        fn memories(&self) -> Vec<&PagedMem> {
            self.0.memories()
        }
        fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
            self.0.memories_mut()
        }
    }

    impl Debuggable for Banked {
        const TARGET: &'static str = "banked";
        const CODE_STEP: u32 = 1;
        const SAMPLE_CYCLES: u64 = 1;
        const MEMORY_MAX: u32 = 16;
        fn lanes() -> Vec<Lane> {
            vec![]
        }
        fn line_key(key: u32) -> u32 {
            key
        }
        fn listing_key(l: &Line, k: u32) -> u32 {
            l.offset.wrapping_add(k)
        }
        fn spaces() -> &'static [&'static str] {
            &["cpu"]
        }
        fn peek(&self, _space: &str, _addr: u32) -> u8 {
            0
        }
        fn state_json(&self, _line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
            "{}".to_string()
        }
        fn set_breakpoints(&mut self, _list: &[String]) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_machine_can_key_its_lines_by_their_offset_in_the_output() {
        // two banks' code at the same address $8000: ROM offsets $8000 and $C000
        let listing = [
            Line { file: "bank2.s".into(), line: 5, address: 0x8000, offset: 0x8000, length: 2 },
            Line { file: "bank3.s".into(), line: 9, address: 0x8000, offset: 0xC000, length: 3 },
        ];
        let s = Session::new(Banked(Counter { cycle: 0, mem: PagedMem::new(16) }), &listing);
        assert_eq!(s.line_of(0x8001), Some(("bank2.s".into(), 5)));
        assert_eq!(s.line_of(0xC002), Some(("bank3.s".into(), 9)));
        assert_eq!(s.line_of(0xC003), None);
        // the default keys by address: the first line listed at $8000 wins
        let c = Session::new(Counter { cycle: 0, mem: PagedMem::new(16) }, &listing);
        assert_eq!(c.line_of(0x8000), Some(("bank2.s".into(), 5)));
        assert_eq!(c.line_of(0xC000), None);
    }

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// li $t0, 0x12345 (two words, line 3); loop: addiu $t1, $t1, 1 (line 4); b loop; nop
    fn session() -> Session<Psx> {
        let code = [0x3C08_0001, 0x3508_2345, 0x2529_0001, 0x1000_FFFE, 0];
        let listing = [
            Line { file: "main.s".into(), line: 3, address: 0x8001_0000, offset: 0, length: 8 },
            Line { file: "main.s".into(), line: 4, address: 0x8001_0008, offset: 8, length: 4 },
            Line { file: "main.s".into(), line: 2, address: 0x8001_0000, offset: 0, length: 0 }, // a label
        ];
        Session::new(Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap(), &listing)
    }

    #[test]
    fn run_back_returns_to_the_previous_breakpoint_as_json() {
        let mut s = session();
        s.set_breakpoints(&["pc:80010008".into()]).unwrap();
        let first = s.run(1_000_000);
        assert!(first.contains("80010008"), "{first}");
        let hit = s.step_cycle(0);
        // the program loops through that address: the next hit is a later cycle
        let second = s.run(1_000_000);
        assert!(second.contains("80010008"), "{second}");
        assert!(s.step_cycle(0) > hit);
        let back = s.run_back();
        assert!(back.contains("\"kind\":\"breakpoint\"") && back.contains("80010008"), "{back}");
        assert_eq!(s.step_cycle(0), hit);
        assert!(Psx::DESCRIPTION.unwrap().contains("\"machine\":\"psx\""));
        let audio = format!(r#""audio":{{"cycles":{},"rate":44100}}"#, Psx::SAMPLE_CYCLES);
        assert!(Psx::DESCRIPTION.unwrap().contains(&audio), "the SPU's 44,100 Hz, a sample every 768 cycles");
    }

    #[test]
    fn lines_cover_every_word_and_every_segment() {
        let s = session();
        assert_eq!(s.line_of(0x8001_0004), Some(("main.s".into(), 3)));
        assert_eq!(s.line_of(0xA001_0008), Some(("main.s".into(), 4)));
        assert_eq!(s.line_of(0x8001_0010), None);
    }

    #[test]
    fn runs_steps_and_steps_back() {
        let mut s = session();
        assert_eq!(s.run(1000), "{\"cycle\":1000,\"stop\":null}");
        assert_eq!(s.step_cycle(-10), 990);
        assert_eq!(s.step_cycle(3), 993);
        let after = s.step_instr(1);
        assert!(after > 993);
        let before = s.step_instr(-2);
        assert!(before < after);
        s.set_breakpoints(&["unmapped".into(), "pc:80010008".into()]).unwrap();
        let r = s.run(10_000);
        assert!(r.contains("\"kind\":\"breakpoint\"") && r.contains("80010008"), "{r}");
        assert!(s.set_breakpoints(&["nonsense".into()]).is_err());
    }

    #[test]
    fn state_has_lines_and_the_frontier() {
        let mut s = session();
        s.run(500);
        let st = s.state();
        assert!(st.contains("\"file\":\"main.s\",\"line\":4"), "{st}");
        assert!(st.ends_with(",\"frontier\":500,\"audiofull\":false}"), "{st}");
    }

    #[test]
    fn audio_ranges_and_peaks() {
        let exe = crate::psx::exe::tests::exe_bytes(0x8001_0000, 0x8001_0000, &[0xFF, 0xFF, 0x00, 0x10, 0, 0, 0, 0]);
        let mut s = Session::new(Psx::new(&exe, None).unwrap(), &[]);
        s.t.run(768 * 10);
        assert_eq!(s.audio(0, 768 * 10).len(), 20);
        assert_eq!(s.audio(768 * 2, 768 * 5).len(), 6);
        assert_eq!(s.audio(768 * 8, 768 * 20).len(), 4, "only what the log has");
        assert_eq!(s.audio_peaks(0, 768 * 10, 5).len(), 20);
        assert!(crate::psx::lanes().contains(&Lane::Audio));
    }

    #[test]
    fn memory_spaces() {
        let s = session();
        assert_eq!(s.memory(0x8001_0000, 4, "cpu"), vec![0x01, 0x00, 0x08, 0x3C]);
        assert_eq!(s.memory(0xA001_0000, 4, "cpu"), vec![0x01, 0x00, 0x08, 0x3C], "KSEG1 is the same RAM");
        assert_eq!(s.memory(0, 8, "vram").len(), 8);
        assert_eq!(s.memory(0x1F00_0000, 2, "cpu"), vec![0, 0], "nothing to show there");
        assert_eq!(s.memory(0, u32::MAX, "vram").len(), 1024 * 1024, "a huge length is capped");
    }

    #[test]
    fn events_by_lane_and_too_wide_ranges() {
        let mut s = session();
        s.t.every = 1000; // a search that finds nothing looks 50 intervals ahead: keep it short
        s.run(2000);
        let e = s.events(1000, 1100, &["WB".into(), "stall".into()], 100);
        assert!(e.contains("\"lane\":\"WB\""), "{e}");
        assert!(!e.contains("\"lane\":\"IF\""));
        assert!(e.ends_with("\"too_wide\":false}"));
        let wide = s.events(0, EVENTS_MAX + 5, &["WB".into()], 100);
        assert!(wide.contains("\"too_wide\":true"));
        assert!(matches!(s.find("instr", "ADDIU", 0, true), Found::At(c) if c > 0), "case-insensitive");
        // 20 intervals a call, up to 50 past the cursor's 2,000
        assert_eq!(s.find("instr", "no such text", 0, true), Found::Stopped(20_000));
        assert_eq!(s.find("instr", "no such text", 20_000, true), Found::Stopped(40_000));
        assert_eq!(s.find("instr", "no such text", 40_000, true), Found::NotFound);
        assert_eq!(s.t.cycle(), 2000);
    }

    #[test]
    fn gte_commands_are_runs_on_the_gte_lane_and_found_by_kind() {
        // lui $t0, 4000h; mtc0 $t0, $12 (COP2 usable); nop; loop: rtpt; b loop; nop
        let code = [0x3C08_4000, 0x4088_6000, 0, 0x4A08_0030, 0x1000_FFFE, 0];
        let mut s = Session::new(Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &words(&code)), None).unwrap(), &[]);
        s.t.every = 1000;
        assert_eq!(s.run(2000), "{\"cycle\":2000,\"stop\":null}");
        let e = s.events(0, 2000, &["GTE".into()], 2000);
        assert!(e.contains("\"lane\":\"GTE\"") && e.contains("\"kind\":\"gte\",\"text\":\"RTPT sf=1 lm=0\""), "{e}");
        let Found::At(first) = s.find("gte", "rtpt", 0, true) else { panic!("not found") };
        assert!(matches!(s.find("gte", "", first, true), Found::At(c) if c > first + 23), "the next command's run");
        assert!(matches!(s.find("gte", "mvmva", 0, true), Found::Stopped(_) | Found::NotFound));
    }

    #[test]
    fn the_memory_view_lists_the_machines_spaces() {
        assert_eq!(<Psx as Debuggable>::spaces(), ["cpu", "vram", "spu"]);
        assert_eq!(<Psx as Debuggable>::TARGET, "psx");
    }
}
