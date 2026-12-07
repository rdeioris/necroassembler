//! Cycle-level machines for debugging the programs necroassembler builds. Every component ticks
//! once per CPU cycle and reports what it does as trace events; a timeline keeps snapshots so any
//! cycle can be revisited, backwards included. The PlayStation is the first machine.

pub mod component;
pub mod mem;
pub mod trace;

pub use component::{Component, Reader, Writer};
pub use mem::PagedMem;
pub use trace::{merge, Lane, Point, Run, Trace};
