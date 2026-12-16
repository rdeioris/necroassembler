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
//! A CIA access, and the interrupt acknowledge (the Amiga autovectors every level through VPA),
//! is synchronised to the E clock (one tick in ten): it waits until the tick on which
//! `cycle % E_DIV == E_SYNC`, and at least `E_MIN_WAIT` ticks after it began.
//!
//! Chip RAM and the custom registers are on the chip bus, which Agnus shares out a colour clock at
//! a time. The 68000 gets the CCKs no DMA channel took, odd or even: the HRM gives it the even
//! ones, but its bus cycle of four ticks starts on any CCK, and only a channel holding that CCK
//! delays it. So four planes (all on odd CCKs) slow it a little, as vAmiga v6.0b2 and FS-UAE
//! 3.1.66 both measure (`tests/vm/amiga/cpu_contention.s`). Its access is answered `Ready` only on
//! the first tick of such a CCK, which Agnus then records as the 68000's; on the second tick it
//! waits for the next CCK, with the cause `"colour clock"`, and on a CCK a DMA channel holds it
//! waits with the owner's name. ESTIMATE, matches vAmiga v6.0b2: the even-CCK rule gave
//! cpu_contention.s $028B $028B $02E1 $0380 where vAmiga gives $024C $027D $02D4 $0365; this rule
//! gives $024D $027D $02D4 $0367. The ROM and addresses nothing answers never wait.

use super::agnus::copper::{copper_text, CopState};
use super::agnus::{dmacon, Agnus, Events, Owner};
use super::cia::{Cia, PRA, PRB};
use super::custom::{self, Dir};
use super::denise::Denise;
use super::input::Input;
use super::paula::{int, Paula};
use super::state::{DMACON_NAMES, ICR_NAMES};
use super::timing::{CHIP_MASK, CHIP_RAM, E_DIV, E_MIN_WAIT, E_SYNC, TICKS_PER_CCK};
use crate::m68k::bus::{Access, CpuBus, Kind, Reply};
use crate::m68k::causes::{
    AUDIO_DMA, BITPLANE_DMA, BLITTER, CCK_START, CHIP_REFRESH, COPPER, DISK_DMA, E_CLOCK, SPRITE_DMA,
};
use crate::mem::{be16, set_be16};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

/// A custom register written, for breakpoints and the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomWrite {
    /// The register's offset from $DFF000 (even, $000-$1FE).
    pub offset: u16,
    /// The value written.
    pub value: u16,
    /// Written by a copper MOVE, not the 68000.
    pub by_copper: bool,
}

/// BPLCON0's flags by bit number (the plane count, bits 14-12, aside).
const BPLCON0_BITS: [(u16, &str); 8] =
    [(15, "HIRES"), (11, "HAM"), (10, "DBLPF"), (9, "COLOR"), (8, "GAUD"), (3, "LPEN"), (2, "LACE"), (1, "ERSY")];

/// The names of the bits of `v` set, from the highest: `names[i]` is bit i's (an empty name is
/// skipped).
fn bit_names(v: u16, names: &[&str]) -> String {
    let set = (0..names.len()).rev().filter(|&i| v >> i & 1 != 0 && !names[i].is_empty());
    set.map(|i| names[i]).collect::<Vec<_>>().join(" ")
}

impl CustomWrite {
    /// The write as the custom lane names it: DMACON, INTENA and INTREQ by bit
    /// ("DMACON set DMAEN BPLEN COPEN"), BPLCON0 decoded ("BPLCON0 = 1200 (1 plane, COLOR)"),
    /// any other register "COLOR00 = 0F00"; " (copper)" follows a copper MOVE's.
    pub fn text(&self) -> String {
        let name = custom::reg(self.offset).map_or("?", |r| r.name);
        let v = self.value;
        let set = if v & 0x8000 != 0 { "set" } else { "clear" };
        let mut intena = int::NAMES.to_vec();
        intena.push("INTEN");
        let s = match self.offset {
            0x096 => format!("{name} {set} {}", bit_names(v & dmacon::WRITABLE, &DMACON_NAMES)),
            0x09A => format!("{name} {set} {}", bit_names(v, &intena)),
            0x09C => format!("{name} {set} {}", bit_names(v, &int::NAMES)),
            0x100 => {
                let planes = match v >> 12 & 7 {
                    1 => "1 plane".to_string(),
                    n => format!("{n} planes"),
                };
                let flags = BPLCON0_BITS.iter().filter(|(b, _)| v >> b & 1 != 0).map(|(_, n)| format!(", {n}"));
                format!("{name} = {v:04X} ({planes}{})", flags.collect::<String>())
            }
            _ => format!("{name} = {v:04X}"),
        };
        let s = s.trim_end().to_string();
        if self.by_copper {
            s + " (copper)"
        } else {
            s
        }
    }
}

/// The CIA registers' names (A11-A8).
const CIA_REGS: [&str; 16] = [
    "PRA", "PRB", "DDRA", "DDRB", "TALO", "TAHI", "TBLO", "TBHI", "TODLO", "TODMID", "TODHI", "unused", "SDR", "ICR",
    "CRA", "CRB",
];

/// What the last tick did that breakpoints look at.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    /// The 68000's data read: its address and the value.
    pub read: Option<(u32, u32)>,
    /// The 68000's write: its address and the value.
    pub write: Option<(u32, u32)>,
    /// An access nothing answered properly, described.
    pub unmapped: Option<String>,
    /// A custom register written: its offset, the value and the writer. One field is enough
    /// because at most one custom write happens per tick: the copper writes only on its own
    /// (even) CCK, which the 68000 cannot take, and the 68000 is answered only on the first tick
    /// of a CCK; the blitter writes chip RAM, never a custom register. Keep it that way, or make
    /// this a list.
    pub custom_write: Option<CustomWrite>,
    /// Paula's sources requested (INTREQ bits that went from clear to set).
    pub int_set: u16,
    /// Paula's sources cleared.
    pub int_cleared: u16,
    /// Paula's sources requested on this tick, already pending or not (for `int:` breakpoints):
    /// Agnus's and the audio channels' requests and INTREQ writes with SET; the CIAs' lines, which
    /// are levels, only when they set a clear bit.
    pub int_requested: u16,
    /// The beam started a line.
    pub new_line: bool,
    /// The copper read an instruction's first word here.
    pub copper_fetch: Option<u32>,
    /// The blitter's D write: its address and value (at most one a tick: one a CCK).
    pub dma_write: Option<(u32, u16)>,
    /// BLTSIZE was written, by the 68000 or the copper: a blit starts with this size.
    pub blit: Option<u16>,
    /// The level on the 68000's IPL lines changed to this.
    pub ipl: Option<u8>,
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
    pub agnus: Agnus,
    pub denise: Denise,
    pub input: Input,
    /// The last value written to each custom register ($DFF000 + 2*i).
    pub custom: [u16; 256],
    pub cycle: u64,
    /// The last word on the bus.
    pub open_bus: u16,
    /// The tick a CIA access first asked on, while it waits for the E clock.
    pub cia_since: Option<u64>,
    /// The 68000 was told to wait for the chip bus on this tick (for the blitter's BLTPRI rule).
    /// `chipset` hands it to Agnus and clears it; the 68000's waiting access sets it again.
    pub cpu_wants: bool,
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
            agnus: Agnus::new(),
            denise: Denise::new(),
            input: Input::new(),
            custom: [0; 256],
            cycle: 0,
            open_bus: 0,
            cia_since: None,
            cpu_wants: false,
            happened: Happened::default(),
        }
    }

    /// The ROM is mapped at $000000 (CIA-A PA0 is an input, or an output driven high).
    pub fn overlay(&self) -> bool {
        !(self.cia_a.ddra & 1 != 0 && self.cia_a.pra & 1 == 0)
    }

    /// Agnus, Denise, Paula and the CIAs, once a tick before the 68000's clock: the CIAs' E clock;
    /// Agnus on the first tick of each colour clock, whose beam gives the CIAs' TOD pulses (CIA-A's
    /// at each new frame, CIA-B's at each new line) and requests VERTB, and whose bitplane fetch
    /// goes to Denise's BPLxDAT, and whose audio slot's word to Paula's channel, whose state
    /// machines then run; Denise, one pixel a tick after Agnus (and after the copper's
    /// MOVE, which it sees on the tick it lands); and Paula, which takes the
    /// CIAs' /IRQ lines. The line is traced on every tick, and so is a copper WAIT that holds;
    /// the copper's instructions and the CIAs' timer underflows and alarms are points. The slot's
    /// owner is traced by `trace_slot`, after the 68000's clock, which may take a free CCK.
    pub fn chipset(&mut self, trace: &mut Trace) {
        let before = self.paula.intreq;
        // the 68000 was waiting for the chip bus on the last tick; cleared here so that a wait an
        // exception or a reset abandoned does not linger: a waiting access sets it again
        let cpu_wants = std::mem::take(&mut self.cpu_wants);
        if self.cycle % E_DIV == 0 {
            self.cia_a.e_tick();
            self.cia_b.e_tick();
        }
        if self.cycle % TICKS_PER_CCK == 0 {
            let mut ev = Events::default();
            self.agnus.cck(cpu_wants, self.paula.audio_wants(), &mut self.chip, &mut ev);
            if let Some((_, ir1, ir2)) = ev.copper_done {
                let kind = match (ir1 & 1, ir2 & 1) {
                    (0, _) => "MOVE",
                    (_, 0) => "WAIT",
                    _ => "SKIP",
                };
                trace.point(Lane::Copper, self.cycle, kind, || copper_text(ir1, ir2));
            }
            self.paula.request(ev.request);
            self.happened.int_requested |= ev.request;
            // an audio slot's word goes straight to Paula's latch, not through `custom[]`
            if let Owner::Audio(n) = self.agnus.owner {
                let word = be16(&self.chip, self.paula.ch[n as usize].pt as usize);
                self.paula.audio_word(n as usize, word);
            }
            self.audio(trace);
            if ev.new_frame {
                self.cia_a.tod_tick();
            }
            if ev.new_line {
                self.cia_b.tod_tick();
            }
            self.happened.new_line = ev.new_line;
            self.happened.copper_fetch = ev.copper_fetch;
            self.happened.dma_write = ev.dma_write;
            // a DMA write to BPLxDAT goes straight to Denise: it does not update `custom[]` (nor
            // `happened.custom_write`); debugger views read `denise.bpldat`
            if let Some(f) = ev.bpl {
                self.denise.write_bpldat(f.plane, f.word);
            }
            // sprite DMA's writes to SPRxPOS/CTL/DATA/DATB go straight to Denise too
            if let Some((n, reg, word)) = ev.spr {
                self.denise.write_sprite(n, reg as u8, word);
            }
            if let Some((reg, value)) = ev.copper_move {
                self.write_custom(reg, value, true);
            }
        }
        let a = &self.agnus;
        self.denise.tick(a.v, a.h, self.cycle % TICKS_PER_CCK != 0, a.lof);
        let (c, a) = (self.cycle, &self.agnus);
        trace.span(Lane::Line, c, a.line_kind(), a.v as u64, || format!("line {}", a.v));
        if trace.enabled && matches!(a.copper.state, CopState::WaitRead | CopState::Waiting) {
            let (at, ir1, ir2) = (a.copper.pc.wrapping_sub(4) & CHIP_MASK, a.copper.ir1, a.copper.ir2);
            trace.span(Lane::Copper, c, "waiting", at as u64, || copper_text(ir1, ir2));
        }
        if self.cia_a.events | self.cia_b.events != 0 {
            self.cia_events(trace);
        }
        self.cia_a.pins_a = self.input.fire_bits();
        let ipl = self.paula.ipl();
        self.paula.tick(self.cia_a.irq(), self.cia_b.irq());
        if self.paula.ipl() != ipl {
            self.happened.ipl = Some(self.paula.ipl());
        }
        self.int_changed(before);
    }

    /// The CIAs' timer underflows and TOD alarms since the last tick, as points on their lanes.
    /// It must drain `events` even with tracing off (`trace.point` then records nothing): left
    /// set, they would show on the lane at a later tick, and a replay that traces would differ.
    #[cold]
    fn cia_events(&mut self, trace: &mut Trace) {
        for (lane, cia) in [(Lane::CiaA, &mut self.cia_a), (Lane::CiaB, &mut self.cia_b)] {
            let ev = std::mem::take(&mut cia.events);
            for (bit, kind, text) in [
                (1, "underflow", "timer A underflow"),
                (2, "underflow", "timer B underflow"),
                (4, "alarm", "TOD alarm"),
            ] {
                if ev & bit != 0 {
                    trace.point(lane, self.cycle, kind, || text.into());
                }
            }
        }
    }

    /// Paula's channels for this CCK, after Agnus's audio slot: their state machines, the AUDx
    /// requests, and points on the Paula lane for each block that starts, each channel whose DMA
    /// went on or off and each direct-mode word written since the last CCK.
    fn audio(&mut self, trace: &mut Trace) {
        let mut req = 0;
        self.paula.audio_cck(self.agnus.dmacon, &mut req);
        self.paula.request(req);
        self.happened.int_requested |= req;
        let p = &mut self.paula;
        let blocks = std::mem::take(&mut p.blocks);
        let (on, off) = (std::mem::take(&mut p.dma_on), std::mem::take(&mut p.dma_off));
        let direct = std::mem::take(&mut p.direct);
        if !trace.enabled {
            return;
        }
        let c = self.cycle;
        for n in 0..4 {
            if off >> n & 1 != 0 {
                trace.point(Lane::Paula, c, "off", || format!("ch{n} off"));
            }
            if on >> n & 1 != 0 {
                trace.point(Lane::Paula, c, "on", || format!("ch{n} on"));
            }
            if let Some(w) = direct[n] {
                trace.point(Lane::Paula, c, "dat", || format!("ch{n} AUD{n}DAT {w:04X}"));
            }
            if blocks >> n & 1 != 0 {
                let ch = &p.ch[n];
                let words = if ch.len == 0 { 0x1_0000 } else { ch.len as u32 };
                trace.point(Lane::Paula, c, "block", || {
                    format!("ch{n} block {:06X}, {words} words, period {}", ch.pt, ch.per)
                });
            }
        }
    }

    /// The CCK's owner on the slots lane, once the 68000 has had its clock: one run for each CCK
    /// a DMA channel has, one for each stretch of CCKs the 68000 took or left free between them.
    pub fn trace_slot(&self, trace: &mut Trace) {
        match self.agnus.owner {
            Owner::Free | Owner::Cpu => trace.span(Lane::Slots, self.cycle, "cpu", u64::MAX, || "CPU and free".into()),
            o => trace.span(Lane::Slots, self.cycle, "dma", self.cycle / TICKS_PER_CCK, || o.name()),
        }
    }

    /// A CIA access the 68000 makes, on the CIA lanes: an ICR read, with the requests it reads
    /// (and clears); a port write, decoded for CIA-A's PRA; any other register written.
    fn trace_cia(&self, trace: &mut Trace, addr: u32, byte: bool, kind: Kind, value: u16) {
        let reg = cia_reg(addr);
        let (hi, lo) = Self::cia_sides(addr, byte);
        let w = if byte { (value & 0xFF) * 0x101 } else { value };
        for (side, lane, cia, v) in
            [(hi, Lane::CiaB, &self.cia_b, (w >> 8) as u8), (lo, Lane::CiaA, &self.cia_a, w as u8)]
        {
            if !side {
                continue;
            }
            let name = CIA_REGS[reg as usize];
            match kind {
                Kind::Write if reg == PRA && lane == Lane::CiaA => {
                    let ovl = if v & 1 != 0 { "on" } else { "off" };
                    let led = if v & 2 != 0 { "off" } else { "on" };
                    trace.point(lane, self.cycle, "port", || format!("PRA = {v:02X} (OVL {ovl}, LED {led})"));
                }
                Kind::Write if reg == PRA || reg == PRB => {
                    trace.point(lane, self.cycle, "port", || format!("{name} = {v:02X}"))
                }
                Kind::Write => trace.point(lane, self.cycle, "reg", || format!("{name} = {v:02X}")),
                _ if reg == 0xD => {
                    let r = cia.peek(reg) as u16 & 0x1F;
                    let names = if r == 0 { "none".to_string() } else { bit_names(r, &ICR_NAMES) };
                    trace.point(lane, self.cycle, "icr", || format!("ICR read: {names}"));
                }
                _ => {}
            }
        }
    }

    /// The access goes over the chip bus: chip RAM (not the ROM the overlay shows there to reads)
    /// and the custom registers.
    fn on_chip_bus(&self, addr: u32, kind: Kind) -> bool {
        match addr {
            0..=0x1F_FFFF => kind == Kind::Write || !self.overlay(),
            0xDF_F000..=0xDF_F1FF => true,
            _ => false,
        }
    }

    /// Why the 68000 can't have the chip bus on this tick, or None if it can.
    fn chip_bus_busy(&self) -> Option<&'static str> {
        let owner = self.agnus.owner;
        let first_tick = self.cycle % TICKS_PER_CCK == 0;
        if first_tick && matches!(owner, Owner::Free | Owner::Cpu) {
            return None;
        }
        // on a CCK's second tick the 68000 waits for the next one, whoever has the slot
        if !first_tick {
            return Some(CCK_START);
        }
        Some(match owner {
            Owner::Bitplane(_) => BITPLANE_DMA,
            Owner::Copper => COPPER,
            Owner::Blitter => BLITTER,
            Owner::Sprite(_) => SPRITE_DMA,
            Owner::Audio(_) => AUDIO_DMA,
            Owner::Refresh => CHIP_REFRESH,
            Owner::Disk => DISK_DMA,
            Owner::Free | Owner::Cpu => CCK_START,
        })
    }

    /// Notes what changed in INTREQ since `before`, for the trace and the breakpoints.
    fn int_changed(&mut self, before: u16) {
        let now = self.paula.intreq;
        self.happened.int_set |= now & !before;
        self.happened.int_requested |= now & !before;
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
            Some(r) if r.dir == Dir::R && r.name == "DMACONR" => self.agnus.dmaconr(),
            Some(r) if r.dir == Dir::R && r.name == "VPOSR" => self.agnus.vposr(),
            Some(r) if r.dir == Dir::R && r.name == "VHPOSR" => self.agnus.vhposr(),
            Some(r) if r.dir == Dir::R && r.name == "CLXDAT" => self.denise.clxdat_peek(),
            Some(r) if r.dir == Dir::R && r.name == "ADKCONR" => self.paula.adkcon,
            Some(r) if r.dir == Dir::R && r.name == "JOY0DAT" => self.input.joy0dat(),
            Some(r) if r.dir == Dir::R && r.name == "JOY1DAT" => self.input.joy1dat(),
            Some(r) if r.dir == Dir::R && r.name == "POTGOR" => self.input.potgor(),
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
            // reading CLXDAT clears it
            0xDF_F00E | 0xDF_F00F => self.denise.clxdat(),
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
            0xDF_F000..=0xDF_F1FF => self.write_custom((addr & 0x1FE) as u16, w, false),
            0xF8_0000..=0xFF_FFFF => self.flag(format!("write to the ROM at {addr:06X}")),
            _ => self.flag(format!("nothing at {addr:06X}")),
        }
    }

    /// A write to a custom register (`offset` even, $000-$1FE), from the 68000 or, `by_copper`,
    /// a copper MOVE: the one path both take. A register that is read-only or missing is flagged.
    pub fn write_custom(&mut self, offset: u16, v: u16, by_copper: bool) {
        let by = if by_copper { " by the copper" } else { "" };
        let addr = 0xDF_F000 | offset as u32;
        match custom::reg(offset) {
            Some(r) if r.dir == Dir::R => return self.flag(format!("write{by} to read-only {} at {addr:06X}", r.name)),
            Some(_) => {}
            None => return self.flag(format!("write{by} to no register at {addr:06X}")),
        }
        self.custom[(offset / 2) as usize] = v;
        self.happened.custom_write = Some(CustomWrite { offset, value: v, by_copper });
        let before = self.paula.intreq;
        match offset {
            0x09A => self.paula.write_intena(v),
            0x09C => {
                self.paula.write_intreq(v);
                if v & 0x8000 != 0 {
                    self.happened.int_requested |= v & 0x3FFF;
                }
            }
            0x096 => {
                let before = self.agnus.dmacon;
                self.agnus.write_dmacon(v);
                self.paula.dma_changed(before, self.agnus.dmacon);
            }
            0x02A => self.agnus.write_vposw(v),
            0x02E => self.agnus.copper.danger = v & 2 != 0, // COPCON: CDANG
            0x080..=0x087 => self.agnus.copper.write_lc((offset - 0x080) as u8 / 4 + 1, offset & 2 != 0, v),
            0x088 => self.agnus.copper.jump(1),
            0x08A => self.agnus.copper.jump(2),
            0x02C => self.agnus.write_vhposw(v),
            0x08E => (self.agnus.bpl.diwstrt, self.denise.diwstrt) = (v, v),
            0x090 => (self.agnus.bpl.diwstop, self.denise.diwstop) = (v, v),
            0x092 => self.agnus.bpl.ddfstrt = v,
            0x094 => self.agnus.bpl.ddfstop = v,
            0x0E0..=0x0F7 => self.agnus.bpl.write_pt((offset - 0x0E0) as u8 / 4 + 1, offset & 2 != 0, v),
            0x100 => {
                self.agnus.bpl.write_bplcon0(v);
                self.agnus.lace = v & 4 != 0;
                self.denise.bplcon0 = v;
            }
            0x102 => self.denise.bplcon1 = v,
            0x104 => self.denise.bplcon2 = v,
            0x110..=0x11B => self.denise.write_bpldat((offset - 0x110) as u8 / 2 + 1, v),
            0x098 => self.denise.clxcon = v,
            0x120..=0x13F => self.agnus.spr.write_pt((offset - 0x120) as u8 / 4, offset & 2 != 0, v),
            // SPRxPOS, SPRxCTL, SPRxDATA, SPRxDATB: Agnus sees POS and CTL too, for VSTART and VSTOP
            0x140..=0x17F => {
                let (n, reg) = ((offset - 0x140) as u8 / 8, (offset / 2 & 3) as u8);
                match reg {
                    0 => self.agnus.spr.write_pos(n, v),
                    1 => self.agnus.spr.write_ctl(n, v),
                    _ => {}
                }
                self.denise.write_sprite(n, reg, v);
            }
            0x180..=0x1BF => self.denise.write_color((offset - 0x180) as usize / 2, v),
            0x108 => self.agnus.bpl.mod1 = v as i16,
            0x10A => self.agnus.bpl.mod2 = v as i16,
            0x040 => self.agnus.blitter.con0 = v,
            0x042 => self.agnus.blitter.con1 = v,
            0x044 => self.agnus.blitter.afwm = v,
            0x046 => self.agnus.blitter.alwm = v,
            // BLTCPT, BLTBPT, BLTAPT, BLTDPT
            0x048..=0x057 => {
                let channel = [2, 1, 0, 3][(offset - 0x048) as usize / 4];
                self.agnus.blitter.write_pt(channel, offset & 2 != 0, v);
            }
            0x058 => {
                self.agnus.blitter.start(v);
                self.happened.blit = Some(v);
            }
            // BLTCMOD, BLTBMOD, BLTAMOD, BLTDMOD
            0x060..=0x067 => self.agnus.blitter.modulo[[2, 1, 0, 3][(offset - 0x060) as usize / 2]] = v as i16,
            // BLTCDAT, BLTBDAT, BLTADAT
            0x070..=0x075 => self.agnus.blitter.dat[2 - (offset - 0x070) as usize / 2] = v,
            0x09E => self.paula.write_adkcon(v),
            0x034 => self.input.potgo = v,
            0x036 => self.input.joytest(v),
            // AUDxLCH, AUDxLCL, AUDxLEN, AUDxPER, AUDxVOL, AUDxDAT: 16 bytes a channel
            0x0A0..=0x0DF => {
                let (n, reg) = ((offset - 0x0A0) as usize / 16, (offset & 15) / 2);
                self.paula.write_audio(n, reg, v);
                let on = self.agnus.dmacon & dmacon::DMAEN != 0 && self.agnus.dmacon >> n & 1 != 0;
                if reg == 5 && !on {
                    self.paula.direct[n] = Some(v);
                }
            }
            _ => {}
        }
        self.int_changed(before);
    }
}

impl CpuBus for System {
    fn access(&mut self, a: &Access, trace: &mut Trace, _cycle: u64) -> Reply {
        let addr = a.addr & 0xFF_FFFF;
        if a.kind == Kind::Iack || matches!(addr, 0xA0_0000..=0xBF_FFFF) {
            // the 68000's bus cycle is asynchronous: the CIA answers on the E clock, and so does
            // the interrupt acknowledge, which the Amiga autovectors through VPA
            let since = *self.cia_since.get_or_insert(self.cycle);
            if self.cycle % E_DIV != E_SYNC || self.cycle - since < E_MIN_WAIT {
                return Reply::Wait(E_CLOCK);
            }
            self.cia_since = None;
            if trace.enabled && a.kind != Kind::Iack {
                self.trace_cia(trace, addr, a.byte, a.kind, a.value);
            }
        } else if self.on_chip_bus(addr, a.kind) {
            if let Some(cause) = self.chip_bus_busy() {
                if cause == BLITTER && self.cycle % TICKS_PER_CCK == 0 {
                    // the blitter refused the 68000 a CCK: BLTPRI's count
                    self.agnus.cpu_refused();
                }
                self.cpu_wants = true;
                return Reply::Wait(cause);
            }
            self.cpu_wants = false;
            if self.agnus.owner == Owner::Free {
                self.agnus.grant_cpu();
            }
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
        self.agnus.save(w);
        self.denise.save(w);
        self.input.save(w);
        for v in self.custom {
            w.u16(v);
        }
        w.u64(self.cycle);
        w.u16(self.open_bus);
        w.bool(self.cia_since.is_some());
        w.u64(self.cia_since.unwrap_or(0));
        w.bool(self.cpu_wants);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cia_a.restore(r);
        self.cia_b.restore(r);
        self.paula.restore(r);
        self.agnus.restore(r);
        self.denise.restore(r);
        self.input.restore(r);
        for v in self.custom.iter_mut() {
            *v = r.u16();
        }
        self.cycle = r.u64();
        self.open_bus = r.u16();
        let some = r.bool();
        let since = r.u64();
        self.cia_since = some.then_some(since);
        self.cpu_wants = r.bool();
        self.happened = Happened::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amiga::agnus::Owner;
    use crate::amiga::paula::int;
    use crate::amiga::timing::TICKS_PER_FRAME;
    use crate::m68k::bus::{Access, Kind};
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
                    assert_eq!(h, E_CLOCK);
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
        assert_eq!((sys.cia_a.tod, sys.cia_b.tod), (0, 0));
        // the beam starts at line 0, position 0: line 1 begins 226 CCKs on, line 0 again a frame on
        let mut lines = 0;
        let mut frame_at = None;
        for c in 100..TICKS_PER_FRAME + 100 {
            sys.cycle = c;
            sys.happened = Happened::default();
            sys.chipset(&mut Trace::default());
            lines += sys.happened.new_line as u32;
            if sys.cia_a.tod == 1 && frame_at.is_none() {
                frame_at = Some(c);
            }
            if c == 452 {
                assert_eq!(sys.cia_b.tod, 1, "CIA-B's TOD counts the first new line");
            }
        }
        assert_eq!(sys.cia_b.tod, 313);
        assert_eq!(lines, 313);
        assert_eq!(frame_at, Some(TICKS_PER_FRAME - 2), "CIA-A's TOD counts the new frame");
        assert_eq!(sys.paula.intreq & int::VERTB, int::VERTB);
    }

    #[test]
    fn the_beam_and_dmacon_are_read_and_written_through_the_custom_registers() {
        let mut sys = System::new(&rom());
        (sys.agnus.v, sys.agnus.h) = (0x12C, 0x40);
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F006, false, 0), 0x2C40, "VHPOSR");
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F004, false, 0), 0x8001, "VPOSR");
        access(&mut sys, Kind::Write, 0x00DF_F02A, false, 0x0000); // VPOSW: short frame, V8 clear
        assert_eq!((sys.agnus.v, sys.agnus.lof), (0x2C, false));
        access(&mut sys, Kind::Write, 0x00DF_F096, false, 0x8300); // DMACON: DMAEN, BPLEN
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F002, false, 0), 0x0300, "DMACONR");
        access(&mut sys, Kind::Write, 0x00DF_F096, false, 0x0100);
        assert_eq!(access(&mut sys, Kind::Read, 0x00DF_F002, false, 0), 0x0200);
    }

    #[test]
    fn the_custom_lane_decodes_dmacon_intena_intreq_and_bplcon0() {
        let text = |offset, value, by_copper| CustomWrite { offset, value, by_copper }.text();
        assert_eq!(text(0x096, 0x8380, false), "DMACON set DMAEN BPLEN COPEN");
        assert_eq!(text(0x096, 0x7FFF, false).split(' ').count(), 2 + 11, "the writable bits only");
        assert_eq!(text(0x09A, 0xC020, false), "INTENA set INTEN VERTB");
        assert_eq!(text(0x09C, 0x0020, true), "INTREQ clear VERTB (copper)");
        assert_eq!(text(0x100, 0x1200, true), "BPLCON0 = 1200 (1 plane, COLOR) (copper)");
        assert_eq!(text(0x100, 0xD204, false), "BPLCON0 = D204 (5 planes, HIRES, COLOR, LACE)");
        assert_eq!(text(0x180, 0x0F00, true), "COLOR00 = 0F00 (copper)");
    }

    #[test]
    fn agnus_is_saved_and_restored_and_traced() {
        let mut sys = System::new(&rom());
        sys.agnus.write_dmacon(0x8210);
        let mut t = Trace::on();
        for c in 0..1000 {
            sys.cycle = c;
            sys.chipset(&mut t);
            sys.trace_slot(&mut t);
        }
        let mut w = Writer::new();
        sys.save(&mut w);
        let mut s2 = System::new(&rom());
        let mut r = Reader::new(&w.buf);
        s2.restore(&mut r);
        assert!(r.done());
        let a = (sys.agnus.v, sys.agnus.h, sys.agnus.lof, sys.agnus.dmacon, sys.agnus.owner);
        assert_eq!((s2.agnus.v, s2.agnus.h, s2.agnus.lof, s2.agnus.dmacon, s2.agnus.owner), a);
        let texts = |lane| t.runs.iter().filter(|r| r.lane == lane).map(|r| r.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(Lane::Line), vec!["line 0", "line 1", "line 2"]);
        assert_eq!(t.runs.iter().find(|r| r.lane == Lane::Line).unwrap().kind, "vblank");
        // inside DIWSTRT..DIWSTOP vertically the line lane's runs are "window" lines
        (sys.agnus.bpl.diwstrt, sys.agnus.bpl.diwstop) = (0x2C81, 0x2CC1);
        let kind = |sys: &mut System, v| {
            sys.agnus.v = v;
            sys.agnus.line_kind()
        };
        let kinds = [10, 43, 44, 299, 300].map(|v| kind(&mut sys, v));
        assert_eq!(kinds, ["vblank", "line", "window", "window", "line"], "a standard PAL window: lines 44-299");
        let slots = texts(Lane::Slots);
        assert_eq!(
            &slots[..4],
            &["refresh", "CPU and free", "refresh", "CPU and free"],
            "the beam starts at h = 0: the first CCK is h = 1"
        );
        let refresh = t.runs.iter().find(|r| r.lane == Lane::Slots && r.text == "refresh").unwrap();
        assert_eq!((refresh.from, refresh.to), (0, 1), "a CCK is two ticks");
    }

    /// A system with the overlay off and the chipset run up to (not including) tick `at`.
    fn chip_system(at: u64) -> System {
        let mut sys = System::new(&rom());
        (sys.cia_a.ddra, sys.cia_a.pra) = (1, 0);
        for c in 0..at {
            sys.cycle = c;
            sys.chipset(&mut Trace::default());
        }
        sys
    }

    /// Starts `kind` at `addr` on tick `sys.cycle + 1`, running the chipset each tick as `Amiga`
    /// does; returns the tick it completed on and the wait causes seen on the way.
    fn timed(sys: &mut System, kind: Kind, addr: u32) -> (u64, Vec<&'static str>) {
        let a = Access { kind, addr, byte: false, fc: 5, value: 0x5555, rmw: false };
        let mut causes = vec![];
        for _ in 0..64 {
            sys.cycle = sys.cycle.wrapping_add(1);
            sys.chipset(&mut Trace::default());
            match sys.access(&a, &mut Trace::default(), sys.cycle) {
                Reply::Ready(_) => return (sys.cycle, causes),
                Reply::Wait(cause) => {
                    assert!(sys.cpu_wants || kind == Kind::Iack);
                    causes.push(cause);
                }
            }
        }
        panic!("no answer at {addr:06X}");
    }

    #[test]
    fn a_chip_read_waits_for_the_first_tick_of_a_free_cck() {
        // the first CCK (ticks 0-1) is h = 1, refresh's; h = 2 (ticks 2-3) is free
        let mut sys = chip_system(0);
        sys.cycle = u64::MAX; // the next tick is 0
        assert_eq!(timed(&mut sys, Kind::Read, 0x1000), (2, vec![CHIP_REFRESH, CCK_START]), "h = 1 is refresh's");
        assert!(!sys.cpu_wants);
        assert_eq!(sys.agnus.owner, Owner::Cpu);
        assert_eq!(sys.agnus.slots.read8(2), Owner::Cpu.code(), "the free CCK the 68000 took");
        let late = timed(&mut sys, Kind::Write, 0x1000);
        assert_eq!(
            late,
            (6, vec![CCK_START, CHIP_REFRESH, CCK_START]),
            "the second tick is too late, h = 3 is refresh's"
        );
        assert_eq!(be16(&sys.chip, 0x1000), 0x5555);
        let mut sys = chip_system(6);
        sys.cycle = 5;
        assert_eq!(timed(&mut sys, Kind::Read, 0xDFF006).0, 6, "custom registers too, at once on a free CCK");
    }

    /// A system with 6 low-res planes on the standard window, the beam about to start (v, h).
    fn six_planes(v: u16, h: u16) -> System {
        let mut sys = chip_system(0);
        sys.write_custom(0x096, 0x8300, false); // DMACON: DMAEN, BPLEN
        sys.write_custom(0x08E, 0x2C81, false);
        sys.write_custom(0x090, 0x2CC1, false);
        sys.write_custom(0x092, 0x0038, false);
        sys.write_custom(0x094, 0x00D0, false);
        sys.write_custom(0x100, 0x6200, false);
        (sys.agnus.v, sys.agnus.h) = (v, h - 1);
        sys.cycle = 99; // the next tick, 100, starts a CCK
        sys
    }

    #[test]
    fn with_six_planes_a_read_waits_for_the_next_cck_no_plane_takes() {
        let mut sys = six_planes(0x40, 0x3E); // plane 5's slot: $38 + 6
        let (done, causes) = timed(&mut sys, Kind::Read, 0x1000);
        assert_eq!(done, 104, "$3F is plane 1's, $40 is the next unit's first, free");
        assert_eq!(causes, vec![BITPLANE_DMA, CCK_START, BITPLANE_DMA, CCK_START]);
        assert_eq!(sys.agnus.h, 0x40);
        let mut sys = six_planes(0x40, 0x3C); // offset 4: no plane
        assert_eq!(timed(&mut sys, Kind::Read, 0x1000), (100, vec![]));
        let mut sys = six_planes(0x20, 0x3E); // above the window: no fetches
        assert_eq!(timed(&mut sys, Kind::Read, 0x1000), (100, vec![]));
    }

    #[test]
    fn rom_and_open_bus_reads_never_wait() {
        let mut sys = six_planes(0x40, 0x3F);
        assert_eq!(timed(&mut sys, Kind::Read, 0xFC0000), (100, vec![]));
        assert_eq!(timed(&mut sys, Kind::Fetch, 0xF80002), (101, vec![]));
        assert_eq!(timed(&mut sys, Kind::Read, 0x400000), (102, vec![]));
        let mut sys = System::new(&rom());
        sys.cycle = 0;
        assert_eq!(timed(&mut sys, Kind::Read, 0x000004), (1, vec![]), "the ROM under the overlay");
    }

    #[test]
    fn a_chip_wait_is_saved_and_restored() {
        let mut sys = six_planes(0x40, 0x3E);
        sys.cycle += 1;
        sys.chipset(&mut Trace::default());
        let a = Access { kind: Kind::Read, addr: 0x1000, byte: false, fc: 5, value: 0, rmw: false };
        assert!(matches!(sys.access(&a, &mut Trace::default(), sys.cycle), Reply::Wait(BITPLANE_DMA)));
        let mut w = Writer::new();
        sys.save(&mut w);
        let mut t = System::new(&rom());
        let mut r = Reader::new(&w.buf);
        t.restore(&mut r);
        assert!(r.done());
        assert!(t.cpu_wants);
        assert_eq!(t.agnus.bpl, sys.agnus.bpl);
    }

    #[test]
    fn the_sprite_registers_reach_agnus_and_denise_and_clxdat_clears_when_read() {
        let mut sys = System::new(&rom());
        sys.write_custom(0x13C, 0x0001, false); // SPR7PTH
        sys.write_custom(0x13E, 0x2345, false); // SPR7PTL
        sys.write_custom(0x150, 0x2C40, false); // SPR2POS
        sys.write_custom(0x152, 0x3007, false); // SPR2CTL
        sys.write_custom(0x154, 0xF00F, false); // SPR2DATA
        sys.write_custom(0x156, 0x0FF0, false); // SPR2DATB
        sys.write_custom(0x098, 0x1041, false); // CLXCON
        assert_eq!(sys.agnus.spr.pt[7], 0x1_2344);
        assert_eq!((sys.agnus.spr.vstart[2], sys.agnus.spr.vstop[2]), (0x12C, 0x130));
        let s = sys.denise.sprites[2];
        assert_eq!((s.pos, s.ctl, s.data, s.datb, s.armed), (0x2C40, 0x3007, 0xF00F, 0x0FF0, true));
        assert_eq!((s.hstart(), sys.denise.clxcon), (0x81, 0x1041));
        sys.write_custom(0x152, 0x3007, false);
        assert!(!sys.denise.sprites[2].armed, "a CTL write disarms");
        sys.denise.clx = 0x0202;
        assert_eq!(sys.peek(0xDF_F00E), Some(0x8202), "a peek does not clear; bit 15 reads 1");
        assert_eq!(access(&mut sys, Kind::Read, 0xDF_F00E, false, 0), 0x8202);
        assert_eq!(access(&mut sys, Kind::Read, 0xDF_F00E, false, 0), 0x8000);
    }

    #[test]
    fn the_bitplane_registers_reach_agnus() {
        let mut sys = System::new(&rom());
        for (reg, v) in [(0xE0, 0x0007), (0xE2, 0x1234), (0xF6, 0x5678), (0x108, 0xFFD8), (0x10A, 40)] {
            sys.write_custom(reg, v, false);
        }
        for (reg, v) in [(0x8E, 0x2C81), (0x90, 0x2CC1), (0x92, 0x3C), (0x94, 0xD4), (0x100, 0xC204)] {
            sys.write_custom(reg, v, false);
        }
        let b = &sys.agnus.bpl;
        assert_eq!((b.pt[0], b.pt[5], b.mod1, b.mod2), (0x7_1234, 0x5678, -40, 40));
        assert_eq!((b.diwstrt, b.diwstop, b.ddfstrt, b.ddfstop), (0x2C81, 0x2CC1, 0x3C, 0xD4));
        assert_eq!((b.bpu, b.hires, sys.agnus.lace), (4, true, true));
        sys.write_custom(0x02C, 0x2C40, false); // VHPOSW
        assert_eq!((sys.agnus.v, sys.agnus.h), (0x2C, 0x40));
    }

    #[test]
    fn the_copper_registers_reach_it_and_its_moves_take_the_68000s_path() {
        let mut sys = chip_system(0);
        // a list at $3000: MOVE INTREQ,$8010 (COPER); MOVE BLTCON0,$09F0; WAIT forever
        for (i, w) in [0x009C, 0x8010, 0x0040, 0x09F0, 0xFFFF, 0xFFFE].into_iter().enumerate() {
            set_be16(&mut sys.chip, 0x3000 + 2 * i, w);
        }
        access(&mut sys, Kind::Write, 0x00DF_F080, false, 0x0000); // COP1LCH
        access(&mut sys, Kind::Write, 0x00DF_F082, false, 0x3000); // COP1LCL
        access(&mut sys, Kind::Write, 0x00DF_F084, false, 0x0001); // COP2LCH
        access(&mut sys, Kind::Write, 0x00DF_F086, false, 0x2346); // COP2LCL
        assert_eq!((sys.agnus.copper.lc1, sys.agnus.copper.lc2), (0x3000, 0x1_2346));
        access(&mut sys, Kind::Write, 0x00DF_F02E, false, 0x0002); // COPCON: CDANG
        assert!(sys.agnus.copper.danger);
        access(&mut sys, Kind::Write, 0x00DF_F08A, false, 0); // COPJMP2
        assert_eq!(sys.agnus.copper.pc, 0x1_2346);
        access(&mut sys, Kind::Write, 0x00DF_F088, false, 0); // COPJMP1
        assert_eq!(sys.agnus.copper.pc, 0x3000);
        access(&mut sys, Kind::Write, 0x00DF_F096, false, 0x8280); // DMACON: DMAEN, COPEN
        let (mut set, mut written) = (0, vec![]);
        for _ in 0..40 {
            sys.cycle += 1;
            sys.happened = Happened::default();
            sys.chipset(&mut Trace::default());
            set |= sys.happened.int_set;
            written.extend(sys.happened.custom_write.map(|w| (w.offset, w.value, w.by_copper)));
        }
        assert_eq!(set, int::COPER, "COPER requested by a MOVE to INTREQ");
        assert_eq!(written, vec![(0x09C, 0x8010, true), (0x040, 0x09F0, true)], "custom writes, as for the 68000");
        assert_eq!(sys.custom[0x40 / 2], 0x09F0, "BLTCON0 with the danger bit");
        let mut sys = chip_system(0);
        sys.write_custom(0x006, 0, true);
        assert!(sys.happened.unmapped.as_deref().unwrap().contains("by the copper to read-only VHPOSR"));
    }

    #[test]
    fn the_blitter_registers_reach_it_and_bltsize_starts_a_blit() {
        let mut sys = chip_system(0);
        #[rustfmt::skip]
        let writes = [
            (0x040, 0x49F0), (0x042, 0x3002), (0x044, 0xFFF0), (0x046, 0x0FFF),
            (0x048, 0x0001), (0x04A, 0x2000), (0x04C, 0x0000), (0x04E, 0x3000), // C, B
            (0x050, 0x0000), (0x052, 0x4000), (0x054, 0x0008), (0x056, 0x5001), // A, D
            (0x060, 2), (0x062, 4), (0x064, 6), (0x066, 0xFFF8),                // C, B, A, D
            (0x070, 1), (0x072, 2), (0x074, 3),                                 // C, B, A
        ];
        for (reg, v) in writes {
            sys.write_custom(reg, v, false);
        }
        let b = &sys.agnus.blitter;
        assert_eq!((b.con0, b.con1, b.afwm, b.alwm), (0x49F0, 0x3002, 0xFFF0, 0x0FFF));
        assert_eq!(b.pt, [0x4000, 0x3000, 0x1_2000, 0x5000], "19 bits, even");
        assert_eq!(b.modulo, [6, 4, 2, -8]);
        assert_eq!(b.dat, [3, 2, 1]);
        assert!(!b.busy);
        assert_eq!(sys.happened.blit, None);
        sys.write_custom(0x058, 3 << 6 | 2, false);
        assert_eq!(sys.happened.blit, Some(3 << 6 | 2));
        assert!(sys.agnus.blitter.busy);
        assert_eq!((sys.agnus.blitter.width, sys.agnus.blitter.height), (2, 3));
    }

    /// A system with the blitter's DMA on (BLTPRI as given), a 10-word copy running from the
    /// next CCK and the 68000 reading DMACONR again and again until a read finds the blit over:
    /// each read's completing tick and wait causes, and the tick the blit ended on.
    fn reads_during_a_blit(nasty: bool) -> (Vec<(u64, Vec<&'static str>)>, u64) {
        let mut sys = chip_system(0);
        sys.write_custom(0x096, if nasty { 0x8640 } else { 0x8240 }, false);
        (sys.agnus.v, sys.agnus.h) = (100, 0x3F);
        sys.cycle = 99;
        sys.write_custom(0x040, 0x09F0, false); // A to D: no idle cycle but the first D
        sys.write_custom(0x054, 0x0000, false);
        sys.write_custom(0x056, 0x1000, false);
        sys.write_custom(0x052, 0x2000, false);
        sys.write_custom(0x058, 1 << 6 | 10, false);
        let mut reads = vec![];
        let mut end = None;
        loop {
            let (done, causes) = timed(&mut sys, Kind::Read, 0xDFF002);
            if !sys.agnus.blitter.busy && end.is_none() {
                end = Some(done);
            }
            reads.push((done, causes));
            if sys.open_bus & 0x4000 == 0 {
                break;
            }
        }
        (reads, end.unwrap())
    }

    #[test]
    fn the_68000_waits_for_the_blitter_and_gets_a_cck_after_three_unless_bltpri() {
        let blitter = |causes: &[&str]| causes.iter().filter(|&&c| c == BLITTER).count();
        let (reads, end) = reads_during_a_blit(false);
        assert!(reads.len() > 3, "the 68000 reads during the blit: {reads:?}");
        // the first read: refused one CCK, it gets the next, the first word's idle D (free)
        assert_eq!(blitter(&reads[0].1), 1, "{reads:?}");
        // then refused three CCKs, the 68000 gets the fourth
        for (done, causes) in &reads[1..reads.len() - 1] {
            assert!(*done <= end);
            assert_eq!(blitter(causes), 3, "{reads:?}");
        }
        let (reads, end) = reads_during_a_blit(true);
        assert_eq!(blitter(&reads[0].1), 1, "the first word's idle D is free even with BLTPRI");
        assert_eq!(reads.len(), 2, "{reads:?}");
        assert!(blitter(&reads[1].1) >= 19, "blitter nasty: it waited through the blit's CCKs: {reads:?}");
        assert!(reads[1].0 >= end);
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
                    assert_eq!(h, E_CLOCK);
                    first.get_or_insert(sys.cycle);
                    sys.cycle += 1;
                }
            }
        };
        assert_eq!(done, 0xFFFF);
        assert_eq!(sys.cycle % E_DIV, E_SYNC);
        assert!(sys.cycle - 1000 >= E_MIN_WAIT);
        assert_eq!(sys.cia_since, None);
        assert_eq!(sys.open_bus, 0x1234, "an IACK leaves the data bus alone");
        assert_eq!(sys.happened, Happened::default());
    }

    #[test]
    fn every_wait_the_amiga_gives_is_in_causes() {
        use crate::m68k::causes::CAUSES;
        let mut sys = System::new(&rom());
        let owners = [
            Owner::Free,
            Owner::Cpu,
            Owner::Refresh,
            Owner::Disk,
            Owner::Audio(0),
            Owner::Sprite(0),
            Owner::Bitplane(1),
            Owner::Copper,
            Owner::Blitter,
        ];
        for owner in owners {
            for h in [0x40, 0x41] {
                for cycle in [100, 101] {
                    (sys.agnus.owner, sys.agnus.h, sys.cycle) = (owner, h, cycle);
                    if let Some(cause) = sys.chip_bus_busy() {
                        assert!(CAUSES.contains(&cause), "{owner:?} at h {h:X}: {cause}");
                    }
                }
            }
        }
        assert!(CAUSES.contains(&E_CLOCK));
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
        let n = crate::amiga::timing::IPL_DELAY as u64 + 2;
        for c in 0..n {
            sys.cycle = c;
            sys.chipset(&mut Trace::default());
        }
        assert_eq!(sys.paula.intreq & int::PORTS, int::PORTS);
        assert_eq!(sys.ipl(), 2);
        sys.cia_b.icr = 1;
        sys.cia_b.mask = 1;
        for c in n..2 * n {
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

    #[test]
    fn audio_registers_reach_paula_and_its_dma_fetches_from_chip_ram_in_its_slot() {
        let mut sys = System::new(&rom());
        for (k, w) in [0x0102u16, 0x0304, 0x0506, 0x0708].iter().enumerate() {
            set_be16(&mut sys.chip, 0x12000 + 2 * k, *w);
        }
        for (reg, v) in [(0x0B0, 0x0001), (0x0B2, 0x2000), (0x0B4, 4), (0x0B6, 428), (0x0B8, 0x50), (0x09E, 0x8022)] {
            sys.write_custom(reg, v, false);
        }
        let c = &sys.paula.ch[1];
        assert_eq!((c.lc, c.len, c.per, c.vol), (0x12000, 4, 428, 64), "AUD1VOL bit 6 is 64");
        assert_eq!(sys.custom_value(0x010), 0x0022, "ADKCONR");
        sys.write_custom(0x09E, 0x00FF, true);
        assert_eq!(sys.paula.adkcon, 0);
        sys.write_custom(0x096, 0x8202, false); // SET | DMAEN | AUD1EN
        let mut t = Trace::on();
        for c in 0..2 * 227 * 3 {
            sys.cycle = c;
            sys.chipset(&mut t);
        }
        let fetched = (0..3 * 227).filter(|&i| sys.agnus.slots.read8(i) == Owner::Audio(1).code()).collect::<Vec<_>>();
        assert_eq!(fetched, [0x0F, 227 + 0x0F, 2 * 227 + 0x0F], "one word a line, in channel 1's slot");
        assert_eq!((sys.paula.ch[1].pt, sys.paula.ch[1].dat), (0x12006, 0x0506));
        assert_eq!(sys.paula.intreq, int::AUD1, "the block started");
        let points: Vec<_> = t.points.iter().filter(|p| p.lane == Lane::Paula).map(|p| p.text.clone()).collect();
        assert_eq!(points, ["ch1 on", "ch1 block 012000, 4 words, period 428"]);
        assert!(!t.points.iter().any(|p| p.lane == Lane::Audio), "the Audio lane is the waveform");
        // its DMA off, then a word written by the 68000: direct mode
        sys.write_custom(0x096, 0x0002, false);
        sys.write_custom(0x0BA, 0x7F80, false);
        let mut t = Trace::on();
        for c in 2 * 227 * 3..2 * 227 * 3 + 2 {
            sys.cycle = c;
            sys.chipset(&mut t);
        }
        let points: Vec<_> = t.points.iter().map(|p| (p.lane, p.kind, p.text.as_str())).collect();
        assert_eq!(points, [(Lane::Paula, "off", "ch1 off"), (Lane::Paula, "dat", "ch1 AUD1DAT 7F80")]);
    }
}
