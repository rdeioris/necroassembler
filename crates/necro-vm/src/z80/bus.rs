//! The Z80's side of the bus: all the core knows of the machine it is in. A machine (the Mega
//! Drive, later a Master System) implements `Z80Bus` with its memory map, its I/O ports and its
//! lines.

/// The bus's answer on the T-state where the Z80 samples WAIT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The cycle goes on; for a read, the value on the data bus.
    Ready(u8),
    /// WAIT is low: the Z80 repeats this T-state (a wait state) and asks again on the next one.
    Wait,
}

/// What the Z80 sees of the system.
pub trait Z80Bus {
    /// A memory read (an opcode fetch included), asked once per T-state until it answers `Ready`.
    fn read(&mut self, addr: u16) -> Access;
    /// A memory write, asked once per T-state until it answers `Ready` (whose value is ignored).
    fn write(&mut self, addr: u16, v: u8) -> Access;
    /// An I/O read; `port` is the full 16-bit address the Z80 drives (B or A on the high byte).
    fn io_read(&mut self, port: u16) -> Access;
    /// An I/O write; `Ready`'s value is ignored.
    fn io_write(&mut self, port: u16, v: u8) -> Access;
    /// The INT line is asserted.
    fn int(&self) -> bool;
    /// The byte a device puts on the data bus in an interrupt acknowledge cycle (an M1 with IORQ,
    /// which reads no memory): mode 0 runs it as an instruction (a restart), mode 2 takes it as
    /// the low byte of the vector's address. The default is $FF, what a bus nobody drives reads
    /// (the Mega Drive's): `RST 38h` in mode 0, the vector at I << 8 | $FF in mode 2.
    fn int_ack(&mut self) -> u8 {
        0xFF
    }
    /// The NMI line is asserted; the core takes an NMI on its rising edge.
    fn nmi(&self) -> bool;
    /// BUSREQ is asserted: the Z80 stops before its next memory or I/O machine cycle, and stays
    /// stopped until this is false again.
    fn busreq(&self) -> bool;
    /// The byte at `addr` as a read would see it, without the read's side effects (for the
    /// disassembler and the debugger).
    fn peek(&self, addr: u16) -> u8;
}
