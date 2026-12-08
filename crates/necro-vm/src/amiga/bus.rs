//! The A500's bus as the 68000 sees it, and the system around the 68000. The map (24-bit
//! addresses):
//!
//! - $000000-$1FFFFF chip RAM, 512 KB, mirrored. While the overlay is on (CIA-A's OVL line high,
//!   as at reset) reads here come from the ROM instead, so the 68000 finds its reset vectors;
//!   writes still reach chip RAM.
//! - $A00000-$BFFFFF the CIAs. A12 low selects CIA-A, on the low data byte (D7-D0: odd
//!   addresses, $BFE001); A13 low selects CIA-B, on the high byte (D15-D8: even addresses,
//!   $BFD000). The register is A11-A8.
//! - $DFF000-$DFF1FF the custom chips' registers (see `custom.rs`).
//! - $F80000-$FFFFFF the ROM, 512 KB, or 256 KB seen twice.
//! - Anything else: nothing answers, and a read gives the last word that was on the bus.
//!
//! A CIA access, and the interrupt acknowledge (the Amiga autovectors every level through VPA), is synchronised to the E clock (one tick in ten): it waits until the tick on which
//! `cycle % E_DIV == E_SYNC`, and at least `E_MIN_WAIT` ticks after it began. Everything else is
//! answered at once for now: the 68000's chip-bus slots come with Agnus.

use super::cia::Cia;
use super::custom::{self, Dir};
use super::paula::Paula;
use super::timing::{CHIP_RAM, E_DIV, E_MIN_WAIT, E_SYNC, TICKS_PER_FRAME, TICKS_PER_LINE};
use super::{be16, set_be16};
use crate::genesis::m68k::bus::{Access, CpuBus, Kind, Reply};
use crate::{Component, PagedMem, Reader, Trace, Writer};

/// The wait cause every Amiga wait gives the 68000: the core can only save the causes it knows.
/// The real cause is in `System::wait_cause`.
pub const HELD: &str = "bus granted to DMA";

/// The causes `System::wait_cause` can hold, so it can be saved as an index.
pub const WAIT_CAUSES: &[&str] =
    &["bitplane DMA", "copper", "blitter", "sprite DMA", "audio DMA", "refresh", "disk DMA", "E clock", "even cycle"];

/// What the last tick did that breakpoints look at.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    /// The 68000's data read: its address and the value.
    pub read: Option<(u32, u32)>,
    /// The 68000's write: its address and the value.
    pub write: Option<(u32, u32)>,
    /// An access nothing answered properly, described.
    pub unmapped: Option<String>,
    /// A custom register written: its offset.
    pub custom_write: Option<u16>,
    /// Paula's sources requested (INTREQ bits that went from clear to set).
    pub int_set: u16,
    /// Paula's sources cleared.
    pub int_cleared: u16,
}

/// Everything outside the 68000.
pub struct System {
    /// 256 or 512 KB; not saved (it never changes).
    pub rom: Vec<u8>,
    /// 512 KB.
    pub chip: PagedMem,
    pub cia_a: Cia,
    pub cia_b: Cia,
    pub paula: Paula,
    /// The last value written to each custom register ($DFF000 + 2*i).
    pub custom: [u16; 256],
    pub cycle: u64,
    /// The last word on the bus.
    pub open_bus: u16,
    /// Why the 68000 waits, while it does (it is told `HELD`).
    pub wait_cause: Option<&'static str>,
    /// The tick a CIA access first asked on, while it waits for the E clock.
    pub cia_since: Option<u64>,
    pub happened: Happened,
}

/// The CIA register an address selects (A11-A8).
fn cia_reg(addr: u32) -> u8 {
    (addr >> 8 & 15) as u8
}

/// CIA-A answers when A12 is low, CIA-B when A13 is.
fn cia_a_selected(addr: u32) -> bool {
    addr & 0x1000 == 0
}

fn cia_b_selected(addr: u32) -> bool {
    addr & 0x2000 == 0
}

impl System {
    pub fn new(rom: &[u8]) -> System {
        System {
            rom: rom.to_vec(),
            chip: PagedMem::new(CHIP_RAM),
            cia_a: Cia::new(),
            cia_b: Cia::new(),
            paula: Paula::new(),
            custom: [0; 256],
            cycle: 0,
            open_bus: 0,
            wait_cause: None,
            cia_since: None,
            happened: Happened::default(),
        }
    }

    /// The ROM is mapped at $000000 (CIA-A PA0 is an input, or an output driven high).
    pub fn overlay(&self) -> bool {
        !(self.cia_a.ddra & 1 != 0 && self.cia_a.pra & 1 == 0)
    }

    /// Agnus, Denise, Paula and the CIAs, once a tick before the 68000's clock. For now the CIAs:
    /// the E clock, and the TOD pulses computed from the tick (CIA-A's once a frame, CIA-B's once
    /// a line; Agnus's beam replaces those); and Paula, which takes the CIAs' /IRQ lines.
    pub fn chipset(&mut self, _trace: &mut Trace) {
        if self.cycle % E_DIV == 0 {
            self.cia_a.e_tick();
            self.cia_b.e_tick();
        }
        if self.cycle % TICKS_PER_FRAME == 0 {
            self.cia_a.tod_tick();
        }
        if self.cycle % TICKS_PER_LINE == 0 {
            self.cia_b.tod_tick();
        }
        let before = self.paula.intreq;
        self.paula.tick(self.cia_a.irq(), self.cia_b.irq());
        self.int_changed(before);
    }

    /// Notes what changed in INTREQ since `before`, for the trace and the breakpoints.
    fn int_changed(&mut self, before: u16) {
        let now = self.paula.intreq;
        self.happened.int_set |= now & !before;
        self.happened.int_cleared |= before & !now;
    }

    fn rom_word(&self, addr: u32) -> u16 {
        let a = (addr & !1) as usize % self.rom.len();
        (self.rom[a] as u16) << 8 | self.rom[a + 1] as u16
    }

    /// A custom register's value as a read sees it: a write-only register, or a register the
    /// chips don't have, gives the last word on the bus.
    fn custom_value(&self, offset: u16) -> u16 {
        match custom::reg(offset) {
            // the original Denise has no ID register: nothing drives the bus
            Some(r) if r.dir == Dir::R && r.name == "DENISEID" => self.open_bus,
            Some(r) if r.dir == Dir::R && r.name == "INTENAR" => self.paula.intena,
            Some(r) if r.dir == Dir::R && r.name == "INTREQR" => self.paula.intreq,
            // the chips that drive the read registers come in later tasks
            Some(r) if r.dir == Dir::R => 0,
            _ => self.open_bus,
        }
    }

    /// The CIAs' word without side effects: CIA-B on the high byte, CIA-A on the low; 0xFF for a
    /// side not selected.
    fn cia_peek(&self, addr: u32) -> u16 {
        let reg = cia_reg(addr);
        let hi = if cia_b_selected(addr) { self.cia_b.peek(reg) } else { 0xFF };
        let lo = if cia_a_selected(addr) { self.cia_a.peek(reg) } else { 0xFF };
        (hi as u16) << 8 | lo as u16
    }

    /// The CIAs' word for a real read: only the sides the access uses are read (a read of the ICR
    /// clears it, a read of TOD's high byte latches), each once; the others give 0xFF.
    fn cia_read(&mut self, addr: u32, byte: bool) -> u16 {
        let reg = cia_reg(addr);
        let (hi, lo) = Self::cia_sides(addr, byte);
        let h = if hi { self.cia_b.read(reg) } else { 0xFF };
        let l = if lo { self.cia_a.read(reg) } else { 0xFF };
        (h as u16) << 8 | l as u16
    }

    /// The word on the bus for a read at `addr`, without side effects (for a byte, the half A0
    /// selects is the one that matters).
    fn word(&self, addr: u32) -> u16 {
        match addr {
            0..=0x1F_FFFF if self.overlay() => self.rom_word(addr),
            0..=0x1F_FFFF => be16(&self.chip, (addr & !1) as usize % CHIP_RAM),
            0xA0_0000..=0xBF_FFFF => self.cia_peek(addr),
            0xDF_F000..=0xDF_F1FF => self.custom_value((addr & 0x1FE) as u16),
            0xF8_0000..=0xFF_FFFF => self.rom_word(addr),
            _ => self.open_bus,
        }
    }

    /// A byte as the 68000 would read it, without side effects.
    pub fn peek8(&self, addr: u32) -> u8 {
        let addr = addr & 0xFF_FFFF;
        let w = self.word(addr);
        if addr & 1 == 0 {
            (w >> 8) as u8
        } else {
            w as u8
        }
    }

    /// Flags an access that hit nothing, or a register used the wrong way.
    fn flag(&mut self, what: String) {
        self.happened.unmapped = Some(what);
    }

    /// The CIA sides a byte or word access at `addr` uses: (CIA-B's high byte, CIA-A's low byte).
    fn cia_sides(addr: u32, byte: bool) -> (bool, bool) {
        let hi = (!byte || addr & 1 == 0) && cia_b_selected(addr);
        let lo = (!byte || addr & 1 == 1) && cia_a_selected(addr);
        (hi, lo)
    }

    /// A read: the value (a byte in the low 8 bits for a byte access).
    fn read(&mut self, addr: u32, byte: bool) -> u16 {
        match addr {
            0xA0_0000..=0xBF_FFFF if Self::cia_sides(addr, byte) == (false, false) => {
                self.flag(format!("nothing at {addr:06X}"))
            }
            0xDF_F000..=0xDF_F1FF => {
                let offset = (addr & 0x1FE) as u16;
                match custom::reg(offset) {
                    Some(r) if r.dir != Dir::R => self.flag(format!("read of write-only {} at {addr:06X}", r.name)),
                    Some(_) => {}
                    None => self.flag(format!("read of no register at {addr:06X}")),
                }
            }
            0..=0x1F_FFFF | 0xA0_0000..=0xBF_FFFF | 0xF8_0000..=0xFF_FFFF => {}
            _ => self.flag(format!("nothing at {addr:06X}")),
        }
        let w = match addr {
            0xA0_0000..=0xBF_FFFF => self.cia_read(addr, byte),
            _ => self.word(addr),
        };
        self.open_bus = w;
        match (byte, addr & 1) {
            (false, _) => w,
            (true, 0) => w >> 8,
            (true, _) => w & 0xFF,
        }
    }

    /// A write: `value` is the word, or for a byte access the byte in its low 8 bits, which the
    /// 68000 puts on both halves of the bus.
    fn write(&mut self, addr: u32, byte: bool, value: u16) {
        let w = if byte { (value & 0xFF) * 0x101 } else { value };
        self.open_bus = w;
        match addr {
            0..=0x1F_FFFF if byte => self.chip.write8(addr as usize % CHIP_RAM, w as u8),
            0..=0x1F_FFFF => set_be16(&mut self.chip, (addr & !1) as usize % CHIP_RAM, w),
            0xA0_0000..=0xBF_FFFF => {
                let reg = cia_reg(addr);
                match Self::cia_sides(addr, byte) {
                    (false, false) => self.flag(format!("nothing at {addr:06X}")),
                    (hi, lo) => {
                        if hi {
                            self.cia_b.write(reg, (w >> 8) as u8);
                        }
                        if lo {
                            self.cia_a.write(reg, w as u8);
                        }
                    }
                }
            }
            0xDF_F000..=0xDF_F1FF => {
                let offset = (addr & 0x1FE) as u16;
                match custom::reg(offset) {
                    Some(r) if r.dir == Dir::R => self.flag(format!("write to read-only {} at {addr:06X}", r.name)),
                    Some(_) => self.custom_write(offset, w),
                    None => self.flag(format!("write to no register at {addr:06X}")),
                }
            }
            0xF8_0000..=0xFF_FFFF => self.flag(format!("write to the ROM at {addr:06X}")),
            _ => self.flag(format!("nothing at {addr:06X}")),
        }
    }

    /// A write to a custom register (`offset` even, $000-$1FE), from the 68000 or the copper.
    pub fn custom_write(&mut self, offset: u16, v: u16) {
        self.custom[(offset / 2) as usize] = v;
        self.happened.custom_write = Some(offset);
        let before = self.paula.intreq;
        match offset {
            0x09A => self.paula.write_intena(v),
            0x09C => self.paula.write_intreq(v),
            _ => {}
        }
        self.int_changed(before);
    }
}

impl CpuBus for System {
    fn access(&mut self, a: &Access, _trace: &mut Trace, _cycle: u64) -> Reply {
        let addr = a.addr & 0xFF_FFFF;
        if a.kind == Kind::Iack || matches!(addr, 0xA0_0000..=0xBF_FFFF) {
            // the 68000's bus cycle is asynchronous: the CIA answers on the E clock, and so does
            // the interrupt acknowledge, which the Amiga autovectors through VPA
            let since = *self.cia_since.get_or_insert(self.cycle);
            if self.cycle % E_DIV != E_SYNC || self.cycle - since < E_MIN_WAIT {
                self.wait_cause = Some("E clock");
                return Reply::Wait(HELD);
            }
            self.cia_since = None;
            self.wait_cause = None;
        }
        match a.kind {
            // the autovector, without touching the data bus or reading anything
            Kind::Iack => Reply::Ready(0xFFFF),
            Kind::Write => {
                self.write(addr, a.byte, a.value);
                self.happened.write = Some((addr, a.value as u32));
                Reply::Ready(0)
            }
            kind => {
                let v = self.read(addr, a.byte);
                if kind == Kind::Read {
                    self.happened.read = Some((addr, v as u32));
                }
                Reply::Ready(v)
            }
        }
    }

    fn ipl(&self) -> u8 {
        self.paula.ipl()
    }

    fn bus_requested(&self) -> bool {
        false
    }

    fn peek(&self, addr: u32) -> Option<u16> {
        Some((self.peek8(addr & !1) as u16) << 8 | self.peek8(addr | 1) as u16)
    }
}

impl Component for System {
    fn save(&self, w: &mut Writer) {
        self.cia_a.save(w);
        self.cia_b.save(w);
        self.paula.save(w);
        for v in self.custom {
            w.u16(v);
        }
        w.u64(self.cycle);
        w.u16(self.open_bus);
        let cause = self.wait_cause.map(|c| WAIT_CAUSES.iter().position(|&k| k == c).expect("an unknown wait cause"));
        w.u8(cause.map_or(0xFF, |i| i as u8));
        w.bool(self.cia_since.is_some());
        w.u64(self.cia_since.unwrap_or(0));
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cia_a.restore(r);
        self.cia_b.restore(r);
        self.paula.restore(r);
        for v in self.custom.iter_mut() {
            *v = r.u16();
        }
        self.cycle = r.u64();
        self.open_bus = r.u16();
        self.wait_cause = WAIT_CAUSES.get(r.u8() as usize).copied();
        let some = r.bool();
        let since = r.u64();
        self.cia_since = some.then_some(since);
        self.happened = Happened::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amiga::paula::int;
    use crate::genesis::m68k::bus::{Access, Kind};
    use crate::{Reader, Trace, Writer};

    fn access(sys: &mut System, kind: Kind, addr: u32, byte: bool, value: u16) -> u16 {
        let a = Access { kind, addr, byte, fc: 5, value, rmw: false };
        for _ in 0..64 {
            if let Reply::Ready(v) = sys.access(&a, &mut Trace::default(), sys.cycle) {
                return v;
            }
            sys.cycle += 1;
        }
        panic!("no answer at {addr:06X}");
    }

    fn rom() -> Vec<u8> {
        let mut r = vec![0u8; 256 * 1024];
        r[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        r[0x10] = 0x4E;
        r[0x11] = 0x71; // nop
        r
    }

    #[test]
    fn the_overlay_shows_the_rom_at_zero_until_ova_is_cleared() {
        let mut sys = System::new(&rom());
        assert!(sys.overlay());
        assert_eq!(access(&mut sys, Kind::Read, 0x0000_0004, false, 0), 0x00FC);
        assert_eq!(access(&mut sys, Kind::Read, 0x00FC_0004, false, 0), 0x00FC);
        assert_eq!(access(&mut sys, Kind::Read, 0x00F8_0004, false, 0), 0x00FC, "256 KB mirrored");
        access(&mut sys, Kind::Write, 0x00BF_E201, true, 0x03); // DDRA: OVL, LED out
        access(&mut sys, Kind::Write, 0x00BF_E001, true, 0x02); // OVL = 0
        assert!(!sys.overlay());
        access(&mut sys, Kind::Write, 0x0000_0004, false, 0x1234);
        assert_eq!(access(&mut sys, Kind::Read, 0x0000_0004, false, 0), 0x1234, "chip RAM now");
        assert_eq!(access(&mut sys, Kind::Read, 0x0008_0004, false, 0), 0x1234, "512 KB mirrored");
    }

    /// Starts a CIA access on `start` and returns the tick it completed on.
    fn cia_access_from(start: u64) -> u64 {
        let mut sys = System::new(&rom());
        sys.cycle = start;
        let a = Access { kind: Kind::Read, addr: 0x00BF_E001, byte: true, fc: 5, value: 0, rmw: false };
        loop {
            match sys.access(&a, &mut Trace::default(), sys.cycle) {
                Reply::Ready(_) => return sys.cycle,
                Reply::Wait(h) => {
                    assert_eq!(h, HELD);
                    assert_eq!(sys.wait_cause, Some("E clock"));
                    sys.cycle += 1;
                }
            }
        }
    }

    #[test]
    fn a_cia_access_completes_on_the_e_clock_at_least_four_ticks_after_it_began() {
        for phase in 0..10u64 {
            let start = 1000 + phase;
            let done = cia_access_from(start);
            assert_eq!(done % 10, 9, "started at phase {phase}");
            assert!(done - start >= 4, "started at phase {phase}, done after {}", done - start);
            assert!(done - start < 14);
        }
    }

    #[test]
    fn a_cia_wait_is_saved_and_restored() {
        let mut sys = System::new(&rom());
        sys.cycle = 1000;
        let a = Access { kind: Kind::Read, addr: 0x00BF_E001, byte: true, fc: 5, value: 0, rmw: false };
        assert!(matches!(sys.access(&a, &mut Trace::default(), 1000), Reply::Wait(_)));
        let mut w = Writer::new();
        sys.save(&mut w);
        let mut t = System::new(&rom());
        t.restore(&mut Reader::new(&w.buf));
        assert_eq!(t.cia_since, Some(1000));
        assert_eq!(t.wait_cause, Some("E clock"));
    }

    #[test]
    fn a_byte_read_touches_only_the_cia_a0_selects() {
        let mut sys = System::new(&rom());
        sys.cia_a.icr = 1;
        sys.cia_b.icr = 1;
        access(&mut sys, Kind::Read, 0x00BF_ED01, true, 0); // CIA-A ICR
        assert_eq!(sys.cia_a.icr, 0);
        assert_eq!(sys.cia_b.icr, 1, "CIA-B untouched by an odd-byte read");
        access(&mut sys, Kind::Read, 0x00BF_DD00, true, 0); // CIA-B ICR
        assert_eq!(sys.cia_b.icr, 0);
    }

    #[test]
    fn the_cias_are_clocked_by_the_e_clock_and_tod_by_frame_and_line() {
        let mut sys = System::new(&rom());
        sys.cia_a.write(4, 100);
        sys.cia_a.write(5, 0);
        sys.cia_a.write(0xE, 1);
        for c in 0..100 {
            sys.cycle = c;
            sys.chipset(&mut Trace::default());
        }
        assert_eq!(sys.cia_a.ta, 90, "ten E clocks in a hundred ticks");
        assert_eq!(sys.cia_a.tod, 1, "once, at the start of the frame");
        assert_eq!(sys.cia_b.tod, 1, "once, at the start of the line");
        sys.cycle = 454;
        sys.chipset(&mut Trace::default());
        assert_eq!(sys.cia_b.tod, 2);
    }

    #[test]
    fn writes_under_the_overlay_reach_chip_ram() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x0000_0100, false, 0xBEEF);
        assert_eq!(be16(&sys.chip, 0x100), 0xBEEF);
    }

    #[test]
    fn cia_a_is_on_odd_bytes_and_cia_b_on_even_bytes() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x00BF_E301, true, 0xFF); // CIA-A DDRB
        assert_eq!(sys.cia_a.ddrb, 0xFF);
        access(&mut sys, Kind::Write, 0x00BF_D300, true, 0x0F); // CIA-B DDRB
        assert_eq!(sys.cia_b.ddrb, 0x0F);
        assert_eq!(sys.cia_a.ddrb, 0xFF);
    }

    #[test]
    fn nothing_there_reads_the_last_word_on_the_bus_and_is_flagged() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Read, 0x00FC_0004, false, 0);
        assert_eq!(access(&mut sys, Kind::Read, 0x0040_0000, false, 0), 0x00FC);
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("400000"));
    }

    #[test]
    fn reading_a_write_only_custom_register_is_flagged() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Read, 0x00DF_F096, false, 0); // DMACON
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("DMACON"));
    }

    #[test]
    fn writing_a_read_only_custom_register_is_flagged() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x00DF_F006, false, 0); // VHPOSR
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("read-only VHPOSR"));
    }

    #[test]
    fn an_interrupt_acknowledge_waits_for_the_e_clock_and_answers_the_autovector() {
        let mut sys = System::new(&rom());
        sys.cycle = 1000;
        sys.open_bus = 0x1234;
        let a = Access { kind: Kind::Iack, addr: 0x00FF_FFF5, byte: true, fc: 7, value: 0, rmw: false };
        let mut first = None;
        let done = loop {
            match sys.access(&a, &mut Trace::default(), sys.cycle) {
                Reply::Ready(v) => break v,
                Reply::Wait(h) => {
                    assert_eq!(h, HELD);
                    assert_eq!(sys.wait_cause, Some("E clock"));
                    first.get_or_insert(sys.cycle);
                    sys.cycle += 1;
                }
            }
        };
        assert_eq!(done, 0xFFFF);
        assert_eq!(sys.cycle % E_DIV, E_SYNC);
        assert!(sys.cycle - 1000 >= E_MIN_WAIT);
        assert_eq!(sys.wait_cause, None);
        assert_eq!(sys.cia_since, None);
        assert_eq!(sys.open_bus, 0x1234, "an IACK leaves the data bus alone");
        assert_eq!(sys.happened, Happened::default());
    }

    #[test]
    fn intena_and_intreq_are_written_and_read_back_through_the_custom_registers() {
        let mut sys = System::new(&rom());
        access(&mut sys, Kind::Write, 0x00DF_F09A, false, 0xC028); // INTENA: INTEN, PORTS, VERTB
        access(&mut sys, Kind::Write, 0x00DF_F09C, false, 0x8008); // INTREQ: PORTS
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F01C, false, 0), 0x4028, "INTENAR has INTEN in bit 14");
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F01E, false, 0), 0x0008);
        assert_eq!(sys.happened.int_set, int::PORTS);
        access(&mut sys, Kind::Write, 0x00DF_F09C, false, 0x0008);
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F01E, false, 0), 0);
        assert_eq!(sys.happened.int_cleared, int::PORTS);
    }

    #[test]
    fn the_ipl_follows_paula_and_a_cia_irq_sets_ports_and_exter() {
        let mut sys = System::new(&rom());
        sys.paula.write_intena(0xC000 | 0x3FFF);
        sys.cia_a.icr = 1;
        sys.cia_a.mask = 1;
        for c in 0..4 {
            sys.cycle = c;
            sys.chipset(&mut Trace::default());
        }
        assert_eq!(sys.paula.intreq & int::PORTS, int::PORTS);
        assert_eq!(sys.ipl(), 2);
        sys.cia_b.icr = 1;
        sys.cia_b.mask = 1;
        for c in 4..8 {
            sys.cycle = c;
            sys.chipset(&mut Trace::default());
        }
        assert_eq!(sys.ipl(), 6);
    }

    #[test]
    fn paula_is_saved_and_restored() {
        let mut sys = System::new(&rom());
        sys.paula.write_intena(0xC020);
        sys.paula.write_intreq(0x8020);
        sys.paula.tick(false, false);
        let mut w = Writer::new();
        sys.save(&mut w);
        let mut t = System::new(&rom());
        t.restore(&mut Reader::new(&w.buf));
        assert_eq!(t.paula, sys.paula);
    }
}
