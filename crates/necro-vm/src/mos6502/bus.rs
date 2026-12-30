//! The 6502's side of the bus: all the core knows of the machine it is in. A machine (the NES, the
//! Atari 2600, the Apple II, the C64) implements `Mos6502Bus` with its memory map and its lines.
//!
//! The 6502 makes one bus access every cycle, a read or a write, with no idle cycle: what an
//! instruction doesn't need is still a read (a "dummy" read) whose value the core drops. The
//! machine sees all of them, which matters to registers that react to reads.

/// What the 6502 sees of the system.
pub trait Mos6502Bus {
    /// A read cycle (an opcode fetch or a dummy read included).
    fn read(&mut self, addr: u16) -> u8;
    /// A write cycle (the dummy write of a read-modify-write instruction included).
    fn write(&mut self, addr: u16, v: u8);
    /// RDY is low: a read cycle doesn't happen and repeats on the next cycle. Write cycles
    /// ignore it (the NMOS 6502 finishes its writes).
    fn rdy(&self) -> bool {
        true
    }
    /// The IRQ line is asserted (it is level-triggered and masked by I).
    fn irq(&self) -> bool;
    /// The NMI line is asserted; the core takes an NMI on its falling (asserting) edge.
    fn nmi(&self) -> bool;
    /// The byte at `addr` without side effects (the disassembler, the debugger).
    fn peek(&self, addr: u16) -> u8;
}
