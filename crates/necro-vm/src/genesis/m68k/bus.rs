//! The 68000's side of the bus. A bus cycle is four clocks (S0-S7, two states a clock): the
//! address goes out on the first, DTACK is sampled on the third, and the cycle ends on the clock
//! after DTACK was seen. A device that is not ready leaves DTACK high and the 68000 inserts wait
//! clocks until it is.

use crate::Trace;

/// What a bus cycle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fetch,
    Read,
    Write,
    Iack,
}

/// One bus cycle as the 68000 drives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub kind: Kind,
    /// 24-bit address; for a byte access A0 says which half (0 = upper, D15-D8).
    pub addr: u32,
    pub byte: bool,
    /// Function code FC2-FC0: 1 user data, 2 user program, 5 supervisor data, 6 supervisor
    /// program, 7 interrupt acknowledge.
    pub fc: u8,
    /// The value written (a byte in the low 8 bits for a byte write).
    pub value: u16,
    /// The read and the write of TAS's read-modify-write cycle.
    pub rmw: bool,
}

/// The bus's answer on a clock where the 68000 samples DTACK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The cycle ends on the next clock; for a read, the value (a byte in the low 8 bits).
    Ready(u16),
    /// Not yet: one more wait clock, with its cause for the `wait` lane.
    Wait(&'static str),
}

/// What the 68000 sees of the system.
pub trait CpuBus {
    /// Asked on the third clock of a bus cycle, and on every wait clock after it.
    fn access(&mut self, a: &Access, trace: &mut Trace, cycle: u64) -> Reply;
    /// The level on IPL2-IPL0, 0 when none.
    fn ipl(&self) -> u8;
    /// Another master wants the bus (BR). The 68000 gives it up before its next bus cycle and
    /// waits until this is false again.
    fn bus_requested(&self) -> bool;
    /// Who holds the bus while `bus_requested`, as the wait cause on the `wait` lane: a DMA by
    /// default. It must be one of the 68000's known causes (`M68k`'s `CAUSES`).
    fn bus_request_cause(&self) -> &'static str {
        super::BUS_GRANTED
    }
    /// The word at `addr` (24 bits, even) as a read would see it, without the read's side
    /// effects, for the debugger: the `68k` lane disassembles the instruction with it. None when
    /// the bus can't tell; the lane then shows the opcode in hex.
    fn peek(&self, _addr: u32) -> Option<u16> {
        None
    }
}
