//! A bus for the 68000's tests: 16 MB of zeroes (sparse), optional wait clocks per access, and
//! a log of every bus cycle.
use super::bus::{Access, CpuBus, Kind, Reply};
use crate::Trace;
use std::collections::HashMap;

#[derive(Default)]
pub struct TestBus {
    pub mem: HashMap<u32, u8>,
    /// Wait clocks to add to every access.
    pub waits: u8,
    /// Wait clocks given so far to the access in progress (crate-visible so tests can build a
    /// `TestBus { waits, ..Default::default() }`).
    pub(crate) waited: u8,
    pub ipl: u8,
    /// The vector number an IACK answers; None answers 0xFFFF, the autovector.
    pub iack_vector: Option<u8>,
    pub br: bool,
    /// Answer `peek` (the debugger's side-effect-free reads) with memory.
    pub peekable: bool,
    pub rmw_seen: bool,
    /// (kind, addr, byte, fc, value) per bus cycle, in order.
    pub log: Vec<(Kind, u32, bool, u8, u16)>,
}

impl TestBus {
    pub fn word(&self, a: u32) -> u16 {
        let b = |a: u32| *self.mem.get(&(a & 0xFF_FFFF)).unwrap_or(&0) as u16;
        b(a) << 8 | b(a + 1)
    }
    pub fn set_word(&mut self, a: u32, v: u16) {
        self.mem.insert(a & 0xFF_FFFF, (v >> 8) as u8);
        self.mem.insert((a + 1) & 0xFF_FFFF, v as u8);
    }
    pub fn set_long(&mut self, a: u32, v: u32) {
        self.set_word(a, (v >> 16) as u16);
        self.set_word(a + 2, v as u16);
    }
}

impl CpuBus for TestBus {
    fn access(&mut self, a: &Access, _t: &mut Trace, _c: u64) -> Reply {
        if self.waited < self.waits {
            self.waited += 1;
            return Reply::Wait("test");
        }
        self.waited = 0;
        self.rmw_seen |= a.rmw;
        let addr = a.addr & 0xFF_FFFF;
        let v = match (a.kind, a.byte) {
            (Kind::Write, true) => {
                self.mem.insert(addr, a.value as u8);
                a.value & 0xFF
            }
            (Kind::Write, false) => {
                self.set_word(addr, a.value);
                a.value
            }
            (Kind::Iack, _) => self.iack_vector.map_or(0xFFFF, |v| v as u16),
            (_, true) => *self.mem.get(&addr).unwrap_or(&0) as u16,
            (_, false) => self.word(addr),
        };
        self.log.push((a.kind, addr, a.byte, a.fc, v));
        Reply::Ready(v)
    }
    fn ipl(&self) -> u8 {
        self.ipl
    }
    fn bus_requested(&self) -> bool {
        self.br
    }
    fn peek(&self, addr: u32) -> Option<u16> {
        self.peekable.then(|| self.word(addr))
    }
}
