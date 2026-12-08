//! Cycle-level machines for debugging the programs necroassembler builds. Every component ticks
//! once per CPU cycle and reports what it does as trace events; a timeline keeps snapshots so any
//! cycle can be revisited, backwards included. The PlayStation is the first machine.

pub mod component;
pub mod genesis;
pub mod amiga;
pub mod json;
pub mod mem;
pub mod psx;
pub mod timeline;
pub mod trace;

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

pub const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a, 64 bits.
pub fn fnv64(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
