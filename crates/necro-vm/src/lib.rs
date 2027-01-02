//! Cycle-level machines for debugging the programs necroassembler builds. Every component ticks
//! once per CPU cycle and reports what it does as trace events; a timeline keeps snapshots so any
//! cycle can be revisited, backwards included. The PlayStation is the first machine.

pub mod amiga;
pub mod apple2;
pub mod atari2600;
pub mod c64;
pub mod chips;
pub mod component;
pub mod genesis;
pub mod json;
pub mod m68k;
pub mod mem;
pub mod mos6502;
pub mod neogeo;
pub mod nes;
pub mod psx;
pub mod session;
pub mod sm83;
pub mod sms;
pub mod timeline;
pub mod trace;
pub mod w65816;
pub mod z80;

pub use component::{Component, Reader, Writer};
pub use mem::PagedMem;
pub use timeline::Timeline;
pub use trace::{merge, Lane, Point, Run, Trace};

/// Why a run stopped before its cycle limit.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    Breakpoint(String),
    /// The machine can't go on (e.g. an instruction not emulated yet); it stays halted.
    Error(String),
}

/// A machine the timeline can run, snapshot and restore. It must be deterministic: its state
/// after N cycles depends only on its start and the inputs it was given.
pub trait Machine {
    /// Cycles run so far.
    fn cycle(&self) -> u64;
    /// Runs one cycle. Does nothing once halted.
    fn tick(&mut self, trace: &mut Trace);
    /// The address of the instruction that finished in the last cycle, if one did.
    fn retired(&self) -> Option<u32>;
    /// A breakpoint or error raised by the last cycle; taking it clears it.
    fn take_stop(&mut self) -> Option<Stop>;
    /// Why the machine stopped for good, if it did.
    fn halted(&self) -> Option<String>;
    /// Everything but the memories.
    fn save(&self, w: &mut Writer);
    fn restore(&mut self, r: &mut Reader);
    /// The memories, always in the same order.
    fn memories(&self) -> Vec<&PagedMem>;
    fn memories_mut(&mut self) -> Vec<&mut PagedMem>;
    /// An input change (a controller's buttons); nothing by default.
    fn input(&mut self, _port: u32, _value: u32) {}
    /// The audio sample the last cycle made, if it made one (taking it clears it).
    fn take_sample(&mut self) -> Option<(i16, i16)> {
        None
    }
    /// How many audio samples the machine has made by `cycle` (none by default).
    fn samples_before(&self, _cycle: u64) -> usize {
        0
    }
    fn state_hash(&self) -> u64 {
        let mut w = Writer::new();
        self.save(&mut w);
        let mut h = fnv64(FNV_START, &w.buf);
        for m in self.memories() {
            h = fnv64(h, m.bytes());
        }
        h
    }
}

/// What a session needs from a machine, beyond running it.
pub trait Debuggable: Machine + Sized {
    /// The playground target name: "psx", "genesis".
    const TARGET: &'static str;
    /// Bytes per step when the listing's lines are spread over addresses (an instruction word).
    const CODE_STEP: u32;
    /// Cycles between snapshots.
    const SNAPSHOT_EVERY: u64 = 100_000;
    /// The widest range `events` replays.
    const EVENTS_MAX: u64 = 500_000;
    /// The most snapshot intervals one search (`find`) replays before it says where it got to.
    const FIND_BUDGET: u64 = timeline::FIND_BUDGET;
    /// Cycles between two audio samples.
    const SAMPLE_CYCLES: u64;
    /// The largest `memory` read.
    const MEMORY_MAX: u32;
    /// How the VS Code debugger shows the machine, as JSON (`Debugger.describe`; see
    /// docs/superpowers/specs/2026-12-08-vscode-debugger-design.md), or None if it has no description yet.
    /// Its `eventsMax` is EVENTS_MAX, for the timelines (the session's test checks every machine's).
    const DESCRIPTION: Option<&'static str> = None;
    /// The lanes the machine draws, in the order the timeline shows them (`Lane::parse` takes
    /// their names).
    fn lanes() -> Vec<Lane>;
    /// The address the line table is keyed by (physical on the PSX, 24-bit on the 68000).
    /// `Session::line_of(pc)` looks a PC up through it.
    fn line_key(addr: u32) -> u32;
    /// The key of byte `k` of listing line `l`'s bytes in the line table: by default the line
    /// key of its address. A machine running banked code (one address, different code per bank)
    /// keys by where the bytes come from instead (the listing's `offset` in the output); its
    /// `state_json` then computes those keys itself and passes them to `line_of`, so its
    /// `line_key` must leave them unchanged (the identity on every key it makes).
    fn listing_key(l: &session::Line, k: u32) -> u32 {
        Self::line_key(l.address.wrapping_add(k))
    }
    /// Whether listing line `l` is code the CPU can run, or data it can see: the line table has only
    /// those (a Neo Geo cartridge's tiles and samples are tens of megabytes at addresses of their own).
    fn lists(&self, _l: &session::Line) -> bool {
        true
    }
    /// The memory spaces `memory` knows, the first being the CPU's.
    fn spaces() -> &'static [&'static str];
    /// Bytes of `space` without side effects; addresses with nothing read 0.
    fn peek(&self, space: &str, addr: u32) -> u8;
    /// The machine's state as a JSON object (the session appends `frontier`).
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String;
    /// Replaces the breakpoints with `list`, in the machine's string forms (`pc:ADDR`,
    /// `write:A-B`, ...); an error names the first one it can't read, and changes nothing.
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String>;
}

pub const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a, 64 bits.
pub fn fnv64(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
