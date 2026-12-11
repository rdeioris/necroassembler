//! The Z80's bus on the Master System and the Game Gear: what the Z80 core (`crate::z80`) sees
//! through `Z80Bus`.
//!
//! | Addresses   | What answers                                                              |
//! |-------------|---------------------------------------------------------------------------|
//! | $0000-$BFFF | the cartridge: its ROM through the Sega mapper, or its RAM (`mapper.rs`)  |
//! | $C000-$DFFF | the 8 KB of RAM, mirrored at $E000-$FFFF (or the cartridge RAM, `mapper.rs`) |
//!
//! Writes to the ROM do nothing. A write to $FFFC-$FFFF sets the mapper's register and lands in
//! the memory under it; a read gives that memory. Each register write is a point on the `mapper`
//! lane, decoded.
//!
//! Port $3E (memory control, SMS Power's Port3E page) is decoded on the Master System, every bit
//! active low: bit 6 the cartridge, bit 4 the RAM (bits 7, 5 and 3, the expansion slot, the card
//! slot and the BIOS, have nothing behind them here: no BIOS runs, and with it enabled the
//! cartridge still answers; bit 2, the I/O chip, is the ports'). A disabled device's address reads
//! $FF and is an `unmapped` access (`Happened::unmapped`); a write there does nothing. With the
//! cartridge RAM over $C000 and both enabled, the cartridge RAM answers (SMS Power: a program should
//! disable the console's RAM first, to avoid the clash). The Game Gear ignores port $3E.
//!
//! The source of each instruction's opcode fetch (`Source`: the ROM offset, so the bank, the RAM or
//! the cartridge RAM) is kept for the `Z80` lane and the line key (`System::instr_source`).
//!
//! The I/O ports are decoded by `decode_port`, as the spec's table says per model. Port $3E is
//! kept (above), the I/O chip's ports $3F, $DC and $DD and the Game Gear's $00-$06 are `io.rs`'s.
//! The VDP's data and control ports and its counters are the VDP's (`vdp/mod.rs`; the H counter
//! reads as TH last latched it). The PSG takes the writes to $40-$7F and, with the FM unit, the
//! YM2413 those to $F0 (address) and $F1 (data), and $F2 is the audio control register (`sound.rs`:
//! written and read back, also with the I/O chip disabled, as SMS Power's FM detection needs); the
//! Game Gear's $06 is the PSG's stereo. A port that is write-only or has nothing behind it reads
//! $FF and is an `unmapped` access:
//! Port $F2 on a Master System without the FM unit is read by every FM detection, so it is never
//! `unmapped`: an export console reads %10 in bits 1-0 (SMS Power's Audio Control Port page: "It
//! always returns %10 in the lowermost two bits on a non-japanese SMS"), the other bits the pads'
//! $DC, or $FF with the I/O chip disabled (ESTIMATE: the page doesn't say); a Japanese one (a Mark
//! III without the unit) reads port A (the same page), $FF with the I/O chip disabled. Either way the
//! detection finds no unit: bits 2-0 never read back the 0 or 1 written.
//! $00-$3F (SMS Power's IOPortMap: $FF on the Master System II, open bus on the first Master
//! System, $FF here too), the Game Gear's $07-$3F, and on the Game Gear $C0-$FF but for $C0/$DC
//! and $C1/$DD (SMS Power's PeripheralPorts: in Game Gear mode $DC and $DD mirror only at $C0 and
//! $C1). With the FM unit, a read of $F0 or $F1 is the pads' $DC or $DD (SMS Power's IOPortMap:
//! the YM2413's ports are write only).
//!
//! There are no wait states: every access answers `Ready`. BUSREQ is never asserted; INT is the
//! VDP's (`Vdp::int`: its frame and line interrupts); NMI is the Pause button (`io.rs`); an
//! interrupt acknowledge reads $FF (the bus is pulled up), so mode 0 runs `RST $38` as mode 1 does.
//!
//! Each access is a one-tick run on the `bus` lane, at the T-state the Z80 makes it: what it was
//! (fetch, read, write, in, out), the address or port, the value and the device.

use super::io::Io;
use super::mapper::{Mapper, Source, CART_RAM_SIZE};
use super::options::{Model, Options, Region};
use super::sound::Sound;
use super::vdp::Vdp;
use crate::z80::{Access, Program, Table, Z80Bus};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

/// Size of the RAM.
pub const RAM_SIZE: usize = 8 * 1024;

/// What an I/O port is, as the model decodes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    /// $3E (the even ports $00-$3F): memory control, written only. The Game Gear ignores it.
    MemCtl,
    /// $3F (the odd ports $00-$3F): I/O control, written only.
    IoCtl,
    /// $7E (the even ports $40-$7F): the V counter read, the PSG written.
    VCounter,
    /// $7F (the odd ports $40-$7F): the H counter read, the PSG written.
    HCounter,
    /// $BE (the even ports $80-$BF): the VDP's data port.
    VdpData,
    /// $BF (the odd ports $80-$BF): the VDP's control port and status.
    VdpCtrl,
    /// $DC (the even ports $C0-$FF): I/O port A, read only.
    IoA,
    /// $DD (the odd ports $C0-$FF): I/O port B, read only.
    IoB,
    /// $F0, $F1, $F2 with the FM unit: the YM2413's address and data (written only), the audio
    /// control register.
    FmAddr,
    FmData,
    FmCtrl,
    /// The Game Gear's ports $00-$06: Start and the region, the serial port's registers, the PSG's
    /// stereo.
    Gg(u8),
    /// Nothing: the Game Gear's $C0-$FF other than $C0, $C1, $DC and $DD.
    None,
}

impl Port {
    /// The device, for the lanes.
    pub fn name(self) -> String {
        match self {
            Port::MemCtl => "memory control".into(),
            Port::IoCtl => "I/O control".into(),
            Port::VCounter => "V counter/PSG".into(),
            Port::HCounter => "H counter/PSG".into(),
            Port::VdpData => "VDP data".into(),
            Port::VdpCtrl => "VDP control".into(),
            Port::IoA => "I/O port A".into(),
            Port::IoB => "I/O port B".into(),
            Port::FmAddr => "FM address".into(),
            Port::FmData => "FM data".into(),
            Port::FmCtrl => "audio control".into(),
            Port::Gg(0) => "GG Start/region".into(),
            Port::Gg(6) => "GG stereo".into(),
            Port::Gg(n) => format!("GG serial ${n:02X}"),
            Port::None => "nothing".into(),
        }
    }
}

/// The device behind I/O port `port` (the low byte of the Z80's port address) on `opts`'s machine.
/// The Master System decodes A7, A6 and A0 only; with the FM unit $F0-$F2 come first; the Game
/// Gear decodes $00-$06 fully.
pub fn decode_port(opts: &Options, port: u8) -> Port {
    if opts.model == Model::Gg {
        match port {
            0..=6 => return Port::Gg(port),
            0xC0 | 0xDC => return Port::IoA,
            0xC1 | 0xDD => return Port::IoB,
            0xC2..=0xFF => return Port::None,
            _ => {}
        }
    }
    if opts.fm {
        match port {
            0xF0 => return Port::FmAddr,
            0xF1 => return Port::FmData,
            0xF2 => return Port::FmCtrl,
            _ => {}
        }
    }
    let odd = port & 1 != 0;
    match (port >> 6, odd) {
        (0, false) => Port::MemCtl,
        (0, true) => Port::IoCtl,
        (1, false) => Port::VCounter,
        (1, true) => Port::HCounter,
        (2, false) => Port::VdpData,
        (2, true) => Port::VdpCtrl,
        (_, false) => Port::IoA,
        (_, true) => Port::IoB,
    }
}

/// What a tick did, for the breakpoints (cleared at each tick).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Happened {
    /// An instruction retired: its address.
    pub pc: Option<u16>,
    /// An interrupt's (or NMI's) processing ended: the handler's address.
    pub int: Option<u16>,
    /// That was INT's (not NMI's).
    pub int_taken: bool,
    /// That was NMI's.
    pub nmi_taken: bool,
    /// A memory read that is not an opcode fetch (an operand, data, the stack): its address.
    pub read: Option<u16>,
    /// A memory write: its address.
    pub write: Option<u16>,
    /// An I/O read or write: the port (A7-A0).
    pub port_in: Option<u8>,
    pub port_out: Option<u8>,
    /// A mapper register was written: 0 the control ($FFFC), 1-3 slots 0-2 ($FFFD-$FFFF).
    pub mapper: Option<u8>,
    /// The VDP raised its frame interrupt, its line interrupt (enabled or not).
    pub frame_int: bool,
    pub line_int: bool,
    /// A VDP register was written: its number.
    pub vdp_reg: Option<u8>,
    /// A VDP data port access was lost: it came while another waited for its slot.
    pub vdp_lost: bool,
    /// A read of something not there: a device port $3E disabled. What it was.
    pub unmapped: Option<String>,
    /// The YM2413's keys that went on in the sample that ended (`Ym2413::key_edges`: bits 0-8
    /// channels 1-9, bits 9-13 BD SD TOM TCY HH).
    pub fm_keys: u16,
}

/// Everything on the Z80's bus.
pub struct System {
    /// A copy of the machine's options, for the port decoding.
    pub opts: Options,
    /// The cartridge's ROM, as loaded.
    pub rom: Vec<u8>,
    /// The 8 KB of RAM, in address order ($C000 first).
    pub ram: PagedMem,
    /// The cartridge's 32 KB of RAM (`mapper.rs`).
    pub cart_ram: PagedMem,
    /// The Sega mapper.
    pub mapper: Mapper,
    /// The VDP, its VRAM and CRAM.
    pub vdp: Vdp,
    /// Port $3E, memory control, as last written.
    pub memctl: u8,
    /// The pads, the console's buttons, port $3F, the Game Gear's $00-$06.
    pub io: Io,
    /// The PSG, the YM2413 with the FM unit, and the audio control register.
    pub sound: Sound,
    /// Where the opcode of the instruction in progress was fetched from.
    pub instr_source: Source,
    /// The cycle the instruction on the `Z80` lane began on: the key of its run.
    pub run_start: u64,
    pub happened: Happened,
}

impl System {
    pub fn new(rom: &[u8], opts: Options) -> System {
        System {
            opts,
            rom: rom.to_vec(),
            ram: PagedMem::new(RAM_SIZE),
            cart_ram: PagedMem::new(CART_RAM_SIZE),
            mapper: Mapper::new(rom.len()),
            vdp: Vdp::new(opts),
            memctl: 0,
            io: Io::new(),
            sound: Sound::new(&opts),
            instr_source: Source::None,
            run_start: 0,
            happened: Happened::default(),
        }
    }

    /// The cartridge is enabled (port $3E bit 6 clear; always on the Game Gear).
    pub fn cart_on(&self) -> bool {
        self.opts.model == Model::Gg || self.memctl & 0x40 == 0
    }

    /// The RAM is enabled (port $3E bit 4 clear; always on the Game Gear).
    pub fn ram_on(&self) -> bool {
        self.opts.model == Model::Gg || self.memctl & 0x10 == 0
    }

    /// Where the byte at `addr` comes from, as the mapper and port $3E have it now.
    pub fn source(&self, addr: u16) -> Source {
        let cart = if self.cart_on() { self.mapper.cart(addr) } else { Source::None };
        match cart {
            Source::None if addr >= 0xC000 && self.ram_on() => Source::Ram(addr & (RAM_SIZE as u16 - 1)),
            s => s,
        }
    }

    /// The byte at `addr` as a read sees it, without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        match self.source(addr) {
            Source::Rom(o) => self.rom.get(o as usize).copied().unwrap_or(0xFF),
            Source::Ram(o) => self.ram.read8(o as usize),
            Source::CartRam(o) => self.cart_ram.read8(o as usize),
            Source::None => 0xFF,
        }
    }

    /// What answers at `addr`, for the lanes: `ROM` (with a mapper, `ROM bank N`), `RAM`,
    /// `cartridge RAM`, or why nothing does.
    pub fn device(&self, addr: u16) -> String {
        match self.source(addr) {
            Source::Rom(o) if o as usize >= self.rom.len() => "past the ROM's end".into(),
            Source::Rom(o) if self.mapper.present => format!("ROM bank {}", o / 0x4000),
            Source::Rom(_) => "ROM".into(),
            Source::Ram(_) => "RAM".into(),
            Source::CartRam(_) => "cartridge RAM".into(),
            Source::None => self.nothing(addr).into(),
        }
    }

    /// Why nothing answers at `addr`.
    fn nothing(&self, addr: u16) -> &'static str {
        if addr < 0xC000 {
            "nothing: the cartridge is disabled"
        } else {
            "nothing: the RAM is disabled"
        }
    }

    fn read(&mut self, addr: u16) -> u8 {
        if self.source(addr) == Source::None {
            let why = self.nothing(addr);
            self.happened.unmapped = Some(format!("read ${addr:04X}: {why}"));
        }
        self.peek(addr)
    }

    /// A write: the memory under `addr` takes it; at $FFFC-$FFFF the mapper's register too, and
    /// the `mapper` lane's text comes back.
    fn write(&mut self, addr: u16, v: u8) -> Option<String> {
        match self.source(addr) {
            Source::Ram(o) => self.ram.write8(o as usize, v),
            Source::CartRam(o) => self.cart_ram.write8(o as usize, v),
            Source::Rom(_) | Source::None => {}
        }
        (addr >= 0xFFFC).then(|| self.mapper.write(addr as usize - 0xFFFC, v))
    }

    /// The I/O chip is enabled (port $3E bit 2 clear; always on the Game Gear).
    pub fn io_on(&self) -> bool {
        self.opts.model == Model::Gg || self.memctl & 0x04 == 0
    }

    /// A read of I/O port `port`, decoded as `p`. The VDP's data and control ports and the audio
    /// control register are `Side::io_read`'s.
    pub fn port_read(&mut self, port: u8, p: Port) -> u8 {
        let nothing = |why: &str| Some(format!("in ${port:02X}: nothing: {why}"));
        if port == 0xF2 && self.opts.model != Model::Gg {
            // without the FM unit (else $F2 is the audio control register): what the detection reads
            let pads = if self.io_on() { self.io.read_a(&self.opts) } else { 0xFF };
            return match self.opts.region {
                Region::Export => pads & !0x03 | 0x02,
                Region::Japan => pads,
            };
        }
        let (v, unmapped) = match p {
            Port::MemCtl | Port::IoCtl => (0xFF, nothing("ports $00-$3F are written only")),
            Port::None => (0xFF, nothing("the Game Gear decodes $C0, $C1, $DC and $DD only")),
            Port::IoA | Port::IoB | Port::FmAddr | Port::FmData if !self.io_on() => {
                (0xFF, nothing("the I/O chip is disabled (port $3E)"))
            }
            Port::IoA | Port::FmAddr => (self.io.read_a(&self.opts), None),
            Port::IoB | Port::FmData => (self.io.read_b(&self.opts), None),
            Port::Gg(0) => (self.io.read_gg_start(&self.opts), None),
            Port::Gg(6) => (self.io.stereo, None),
            Port::Gg(n) => (self.io.serial[n as usize - 1], None),
            Port::VCounter => (self.vdp.v_counter(), None),
            Port::HCounter => (self.vdp.h_latched(), None),
            Port::VdpData | Port::VdpCtrl | Port::FmCtrl => (0xFF, None),
        };
        if unmapped.is_some() {
            self.happened.unmapped = unmapped;
        }
        v
    }

    /// A write of `v` to I/O port `p`: $3E (not on the Game Gear), $3F and the Game Gear's $01-$06
    /// are kept (the VDP's ports and the sound chips' are `Side::io_write`'s). Returns whether TH
    /// rose.
    pub fn port_write(&mut self, p: Port, v: u8) -> bool {
        match p {
            Port::MemCtl if self.opts.model != Model::Gg => self.memctl = v,
            Port::IoCtl => {
                if self.io.write_ctl(v, &self.opts) {
                    self.latch_h();
                    return true;
                }
            }
            Port::Gg(6) => {
                self.io.stereo = v;
                self.sound.set_stereo(v);
            }
            Port::Gg(n @ 1..=5) => self.io.serial[n as usize - 1] = v,
            _ => {}
        }
        false
    }

    /// TH rose: the VDP latches its H counter.
    pub fn latch_h(&mut self) {
        self.vdp.latch_h();
    }
}

impl Component for System {
    /// The RAM, VRAM and CRAM are kept as pages and the ROM doesn't change: none is here. The
    /// options are the machine's (`Sms` saves them, and sets them before restoring this).
    fn save(&self, w: &mut Writer) {
        self.vdp.save(w);
        w.u8(self.memctl);
        self.io.save(w);
        self.mapper.save(w);
        self.sound.save(w);
        self.instr_source.save(w);
        w.u64(self.run_start);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.vdp.opts = self.opts;
        self.vdp.restore(r);
        self.memctl = r.u8();
        self.io.restore(r);
        self.mapper.restore(r);
        self.sound.clock = super::sound::clock(self.opts.video);
        self.sound.restore(r);
        self.instr_source = Source::restore(r);
        self.run_start = r.u64();
        self.happened = Happened::default();
    }
}

/// A read in this program is an M1 opcode fetch: the next instruction's, HALT's or an NMI's idle
/// M1, or the second M1 after a CB, DD, ED or FD prefix (DD CB and FD CB read their displacement
/// and opcode as plain reads).
pub fn fetches(p: Program) -> bool {
    match p {
        Program::Next | Program::Halted | Program::Nmi => true,
        Program::Instr(Table::Main, op) => matches!(op, 0xCB | 0xDD | 0xED | 0xFD),
        Program::Instr(Table::Dd | Table::Fd, op) => matches!(op, 0xDD | 0xED | 0xFD),
        _ => false,
    }
}

/// The system for one T-state of the Z80.
pub struct Side<'a> {
    pub sys: &'a mut System,
    pub trace: &'a mut Trace,
    pub cycle: u64,
    /// The Z80's program before this T-state: whether a read is an opcode fetch.
    pub program: Program,
}

impl Side<'_> {
    fn note(&mut self, kind: &'static str, text: impl FnOnce() -> String) {
        self.trace.span(Lane::Bus, self.cycle, kind, self.cycle, text);
    }
}

/// A write's text on the `bus` lane.
fn write_text(sys: &System, addr: u16, v: u8) -> String {
    let device = sys.device(addr);
    let ignored = match sys.source(addr) {
        Source::Rom(_) if sys.mapper.present && sys.mapper.regs[0] & 0x80 != 0 => {
            ", ROM writes enabled: nothing to write"
        }
        Source::Rom(_) => ", ignored",
        _ => "",
    };
    format!("write ${addr:04X} = {v:02X} ({device}{ignored})")
}

impl Z80Bus for Side<'_> {
    fn read(&mut self, addr: u16) -> Access {
        if self.program == Program::Next {
            // an instruction's first opcode fetch
            self.sys.instr_source = self.sys.source(addr);
        }
        let v = self.sys.read(addr);
        let fetch = fetches(self.program);
        if !fetch {
            self.sys.happened.read = Some(addr);
        }
        let kind = if fetch { "fetch" } else { "read" };
        let sys = &*self.sys;
        self.trace.span(Lane::Bus, self.cycle, kind, self.cycle, || {
            format!("{kind} ${addr:04X} = {v:02X} ({})", sys.device(addr))
        });
        Access::Ready(v)
    }

    fn write(&mut self, addr: u16, v: u8) -> Access {
        // the bus lane shows the memory as the write found it
        let sys = &*self.sys;
        self.trace.span(Lane::Bus, self.cycle, "write", self.cycle, || write_text(sys, addr, v));
        self.sys.happened.write = Some(addr);
        if let Some(text) = self.sys.write(addr, v) {
            self.sys.happened.mapper = Some((addr - 0xFFFC) as u8);
            self.trace.point(Lane::Mapper, self.cycle, "mapper", || text);
        }
        Access::Ready(0)
    }

    fn io_read(&mut self, port: u16) -> Access {
        let port = port as u8;
        self.sys.happened.port_in = Some(port);
        let p = decode_port(&self.sys.opts, port);
        let v = match p {
            Port::VdpData => self.sys.vdp.read_data(self.trace, self.cycle),
            Port::VdpCtrl => self.sys.vdp.read_status(self.trace, self.cycle),
            Port::FmCtrl => self.sys.sound.control_read(self.cycle),
            _ => self.sys.port_read(port, p),
        };
        self.note("in", || format!("in ${port:02X} = {v:02X} ({})", p.name()));
        let absent_f2 = port == 0xF2 && !self.sys.opts.fm;
        if self.sys.io_on() && !absent_f2 {
            match p {
                Port::IoA | Port::FmAddr => self.trace.point(Lane::Pad, self.cycle, "read", || {
                    format!("read $DC = {v:02X}: {}", Io::read_text(false, v))
                }),
                Port::IoB | Port::FmData => self
                    .trace
                    .point(Lane::Pad, self.cycle, "read", || format!("read $DD = {v:02X}: {}", Io::read_text(true, v))),
                Port::Gg(0) => self.trace.point(Lane::Pad, self.cycle, "read", || {
                    format!("read $00 = {v:02X}: Start {}", if v & 0x80 == 0 { "pressed" } else { "up" })
                }),
                _ => {}
            }
        }
        Access::Ready(v)
    }

    fn io_write(&mut self, port: u16, v: u8) -> Access {
        let port = port as u8;
        self.sys.happened.port_out = Some(port);
        let p = decode_port(&self.sys.opts, port);
        let rose = match p {
            Port::VdpData => {
                self.sys.vdp.write_data(v, self.trace, self.cycle);
                false
            }
            Port::VdpCtrl => {
                self.sys.vdp.write_ctrl(v, self.trace, self.cycle);
                false
            }
            Port::VCounter | Port::HCounter => {
                self.sys.sound.psg_write(v, self.trace, self.cycle);
                false
            }
            Port::FmAddr => {
                self.sys.sound.fm_addr(v, self.trace, self.cycle);
                false
            }
            Port::FmData => {
                self.sys.sound.fm_data(v, self.trace, self.cycle);
                false
            }
            Port::FmCtrl => {
                self.sys.sound.control_write(v, self.trace, self.cycle);
                false
            }
            _ => self.sys.port_write(p, v),
        };
        self.note("out", || format!("out ${port:02X} = {v:02X} ({})", p.name()));
        if p == Port::IoCtl {
            self.trace.point(Lane::Pad, self.cycle, "ioctl", || {
                let latch = if rose { "; TH rose: the H counter latched" } else { "" };
                format!("$3F = {v:02X}: {}{latch}", Io::ctl_text(v))
            });
        }
        Access::Ready(0)
    }

    fn int(&self) -> bool {
        self.sys.vdp.int()
    }

    fn nmi(&self) -> bool {
        self.sys.io.nmi(&self.sys.opts)
    }

    fn busreq(&self) -> bool {
        false
    }

    fn peek(&self, addr: u16) -> u8 {
        self.sys.peek(addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::options::{Region, Video};

    fn opts(model: Model, fm: bool) -> Options {
        Options { model, video: Video::Ntsc, region: Region::Export, fm }
    }

    #[test]
    fn the_rom_reads_as_it_is_and_ff_past_its_end() {
        let rom: Vec<u8> = (0..0x5000u32).map(|k| (k * 3 + 1) as u8).collect();
        let s = System::new(&rom, Options::default());
        assert_eq!(s.peek(0x0000), 1);
        assert_eq!(s.peek(0x4FFF), rom[0x4FFF]);
        assert_eq!(s.peek(0x5000), 0xFF, "past the end");
        assert_eq!(s.peek(0xBFFF), 0xFF);
        assert_eq!([s.device(0x4FFF), s.device(0x5000), s.device(0xC000)], ["ROM", "past the ROM's end", "RAM"]);
    }

    #[test]
    fn the_ram_is_mirrored_and_the_rom_not_written() {
        let mut s = System::new(&[0x11; 0x8000], Options::default());
        let mut t = Trace::default();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next };
        side.write(0xC123, 0x5A);
        side.write(0xF456, 0xA5);
        side.write(0x0010, 0x00);
        assert_eq!(side.read(0xE123), Access::Ready(0x5A));
        assert_eq!(side.read(0xD456), Access::Ready(0xA5));
        assert_eq!(side.read(0x0010), Access::Ready(0x11), "ROM unchanged");
        assert_eq!(s.ram.read8(0x0123), 0x5A);
    }

    #[test]
    fn mapper_writes_land_in_ram_and_are_kept() {
        let mut s = System::new(&[0; 0x8000], Options::default());
        let mut t = Trace::default();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next };
        for (k, v) in [0x08, 3, 4, 5].into_iter().enumerate() {
            side.write(0xFFFC + k as u16, v);
        }
        assert_eq!(s.mapper.regs, [0x08, 3, 4, 5]);
        assert_eq!(s.peek(0xDFFC), 0x08, "the RAM under them");
        assert_eq!(s.ram.read8(0x1FFF), 5);
    }

    /// A 512 KB ROM whose every byte says its bank.
    fn banked() -> Vec<u8> {
        (0..512 * 1024).map(|k| (k / 0x4000) as u8).collect()
    }

    #[test]
    fn the_mapper_pages_rom_and_cartridge_ram_through_the_bus() {
        let mut s = System::new(&banked(), Options::default());
        s.mapper.regs = [0, 0, 1, 2];
        let mut t = Trace::on();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 3, program: Program::Next };
        side.write(0xFFFF, 9);
        side.write(0xFFFD, 33);
        assert_eq!(
            (side.read(0x8000), side.read(0x0400), side.read(0x03FF)),
            (Access::Ready(9), Access::Ready(1), Access::Ready(0))
        );
        side.write(0x8000, 0x55);
        assert_eq!(side.read(0x8000), Access::Ready(9), "ROM not written");
        side.write(0xFFFC, 0x08);
        side.write(0x8001, 0x66);
        side.write(0xFFFC, 0x0C);
        side.write(0x8001, 0x77);
        assert_eq!(side.read(0x8001), Access::Ready(0x77));
        side.write(0xFFFC, 0x08);
        assert_eq!(side.read(0x8001), Access::Ready(0x66), "bank 0 kept its byte");
        side.write(0xFFFC, 0x10);
        side.write(0xC002, 0x88);
        assert_eq!(side.read(0xC002), Access::Ready(0x88));
        assert_eq!((s.cart_ram.read8(1), s.cart_ram.read8(0x4001), s.cart_ram.read8(2)), (0x66, 0x77, 0x88));
        assert_eq!(s.ram.read8(2), 0, "the console's RAM under it untouched");
        assert_eq!(s.ram.read8(0x1FFC), 0x10, "the registers write the console's RAM ...");
        assert_eq!(s.cart_ram.read8(0x3FFC), 0, "... while the cartridge RAM was not at $C000");
        let mapper: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Mapper).map(|p| p.text.as_str()).collect();
        assert_eq!(
            mapper[..3],
            [
                "slot 2 = bank 9",
                "slot 0 = bank 33 (bank 1: the ROM has 32 banks)",
                "control = 08h: cartridge RAM bank 0 at $8000"
            ]
        );
        let bus: Vec<&str> = t.runs.iter().map(|r| r.text.as_str()).collect();
        assert!(bus.contains(&"fetch $8000 = 09 (ROM bank 9)"), "{bus:?}");
        assert!(bus.contains(&"write $8000 = 55 (ROM bank 9, ignored)"), "{bus:?}");
        assert!(bus.contains(&"write $8001 = 66 (cartridge RAM)"), "{bus:?}");
        assert!(bus.contains(&"write $FFFF = 09 (RAM)"), "{bus:?}");
    }

    #[test]
    fn rom_writes_enabled_still_write_nothing() {
        let mut s = System::new(&banked(), Options::default());
        let mut t = Trace::on();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next };
        side.write(0xFFFC, 0x80);
        side.write(0x4000, 0x12);
        assert_eq!(side.read(0x4000), Access::Ready(0));
        assert!(t.runs.iter().any(|r| r.text == "write $4000 = 12 (ROM bank 0, ROM writes enabled: nothing to write)"));
    }

    #[test]
    fn the_opcode_fetchs_source_is_kept() {
        let mut s = System::new(&banked(), Options::default());
        s.mapper.regs = [0, 0, 1, 7];
        let mut t = Trace::default();
        Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next }.read(0x8010);
        assert_eq!(s.instr_source, Source::Rom(7 * 0x4000 + 0x10));
        Side { sys: &mut s, trace: &mut t, cycle: 1, program: Program::Instr(Table::Main, 0xDD) }.read(0x4000);
        assert_eq!(s.instr_source.bank(), Some(7), "a prefix's second fetch doesn't change it");
        Side { sys: &mut s, trace: &mut t, cycle: 2, program: Program::Next }.read(0xC010);
        assert_eq!(s.instr_source, Source::Ram(0x10));
        assert_eq!(s.source(0xE010), Source::Ram(0x10), "the mirror");
    }

    #[test]
    fn port_3e_disables_the_cartridge_and_the_ram() {
        let mut s = System::new(&banked(), Options::default());
        s.ram.write8(5, 0x42);
        s.memctl = 0xAB;
        assert_eq!((s.peek(0x0000), s.peek(0xC005)), (0, 0x42));
        s.memctl = 0xEB; // the cartridge off
        let mut t = Trace::on();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Instr(Table::Main, 0x7E) };
        assert_eq!(side.read(0x4000), Access::Ready(0xFF));
        assert_eq!(s.happened.unmapped.as_deref(), Some("read $4000: nothing: the cartridge is disabled"));
        assert_eq!(s.peek(0xC005), 0x42);
        s.memctl = 0xBB; // the RAM off
        s.happened = Happened::default();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 1, program: Program::Instr(Table::Main, 0x7E) };
        side.write(0xC005, 0x99);
        assert_eq!(s.happened.unmapped, None, "a write isn't a read");
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 2, program: Program::Instr(Table::Main, 0x7E) };
        assert_eq!(side.read(0xC005), Access::Ready(0xFF));
        assert_eq!(s.happened.unmapped.as_deref(), Some("read $C005: nothing: the RAM is disabled"));
        assert_eq!(s.ram.read8(5), 0x42, "the write went nowhere");
        assert_eq!(s.peek(0x0000), 0, "the cartridge back");
        // the cartridge RAM over $C000 answers with the console's RAM disabled
        s.mapper.regs[0] = 0x10;
        s.cart_ram.write8(5, 0x24);
        assert_eq!(s.peek(0xC005), 0x24);
        s.memctl = 0xFB; // both off
        assert_eq!(s.source(0xC005), Source::None);
        let texts: Vec<&str> = t.runs.iter().map(|r| r.text.as_str()).collect();
        assert!(texts.contains(&"read $4000 = FF (nothing: the cartridge is disabled)"), "{texts:?}");
    }

    #[test]
    fn the_game_gear_ignores_port_3e() {
        let mut s = System::new(&banked(), Options { model: Model::Gg, ..Options::default() });
        s.memctl = 0xFF;
        assert_eq!((s.source(0x0000), s.source(0xC000)), (Source::Rom(0), Source::Ram(0)));
    }

    #[test]
    fn ports_decode_a7_a6_a0_on_the_master_system() {
        let o = opts(Model::Sms2, false);
        let d = |p| decode_port(&o, p);
        assert_eq!((d(0x3E), d(0x00), d(0x3F), d(0x01)), (Port::MemCtl, Port::MemCtl, Port::IoCtl, Port::IoCtl));
        assert_eq!(
            (d(0x7E), d(0x40), d(0x7F), d(0x41)),
            (Port::VCounter, Port::VCounter, Port::HCounter, Port::HCounter)
        );
        assert_eq!((d(0xBE), d(0x80), d(0xBF), d(0x81)), (Port::VdpData, Port::VdpData, Port::VdpCtrl, Port::VdpCtrl));
        assert_eq!((d(0xDC), d(0xC0), d(0xDD), d(0xFF)), (Port::IoA, Port::IoA, Port::IoB, Port::IoB));
        assert_eq!((d(0xF0), d(0xF1), d(0xF2)), (Port::IoA, Port::IoB, Port::IoA), "no FM unit");
    }

    #[test]
    fn the_fm_unit_takes_f0_to_f2_first() {
        let o = opts(Model::Sms1, true);
        let d = |p| decode_port(&o, p);
        assert_eq!((d(0xF0), d(0xF1), d(0xF2), d(0xF3)), (Port::FmAddr, Port::FmData, Port::FmCtrl, Port::IoB));
        assert_eq!(d(0xDC), Port::IoA);
    }

    #[test]
    fn the_game_gear_decodes_its_low_ports_fully() {
        let o = opts(Model::Gg, false);
        let d = |p| decode_port(&o, p);
        for n in 0..=6 {
            assert_eq!(d(n), Port::Gg(n));
        }
        assert_eq!((d(0x07), d(0x3E), d(0x3F), d(0xBF)), (Port::IoCtl, Port::MemCtl, Port::IoCtl, Port::VdpCtrl));
        let mut s = System::new(&[], o);
        s.memctl = 0xAB;
        s.port_write(Port::MemCtl, 0x00);
        assert_eq!(s.memctl, 0xAB, "the Game Gear ignores $3E");
    }

    #[test]
    fn ports_read_ff_and_keep_3e_and_3f() {
        let mut s = System::new(&[], Options::default());
        let mut t = Trace::on();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 7, program: Program::Next };
        assert_eq!(side.io_read(0x12BE), Access::Ready(0x00));
        side.io_write(0x003E, 0xAB);
        side.io_write(0x003F, 0xF5);
        assert_eq!((s.memctl, s.io.ctl), (0xAB, 0xF5));
        let texts: Vec<&str> = t.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["in $BE = 00 (VDP data)", "out $3E = AB (memory control)", "out $3F = F5 (I/O control)"]);
    }

    /// `port` read on `opts`'s machine: the value and the `unmapped` happening.
    fn read_port(s: &mut System, port: u8) -> (u8, Option<String>) {
        s.happened = Happened::default();
        let mut t = Trace::default();
        let v = match (Side { sys: s, trace: &mut t, cycle: 0, program: Program::Next }).io_read(port as u16) {
            Access::Ready(v) => v,
            a => panic!("{a:?}"),
        };
        (v, s.happened.unmapped.take())
    }

    #[test]
    fn unused_ports_read_ff_and_are_unmapped() {
        let mut s = System::new(&[], opts(Model::Sms1, false));
        for port in [0x00, 0x3E, 0x3F, 0x21] {
            let (v, u) = read_port(&mut s, port);
            assert_eq!((v, u.unwrap()), (0xFF, format!("in ${port:02X}: nothing: ports $00-$3F are written only")));
        }
        assert_eq!(read_port(&mut s, 0xDC), (0xFF, None), "the pads");
        assert_eq!(read_port(&mut s, 0xBE), (0x00, None), "the VDP, not unmapped");
        let mut g = System::new(&[], opts(Model::Gg, false));
        assert_eq!(read_port(&mut g, 0x07).1.unwrap(), "in $07: nothing: ports $00-$3F are written only");
        assert_eq!(
            read_port(&mut g, 0xC2).1.unwrap(),
            "in $C2: nothing: the Game Gear decodes $C0, $C1, $DC and $DD only"
        );
        assert_eq!(read_port(&mut g, 0xDE).0, 0xFF);
        for port in [0xC0, 0xC1, 0xDC, 0xDD] {
            assert_eq!(read_port(&mut g, port), (0xFF, None), "${port:02X}");
        }
    }

    #[test]
    fn port_3e_bit_2_disables_the_pads() {
        let mut s = System::new(&[], opts(Model::Sms2, false));
        s.io.input(0, 0x3F);
        s.memctl = 0xAB;
        assert_eq!(read_port(&mut s, 0xDC), (0xC0, None));
        s.memctl = 0xAF;
        assert_eq!(
            read_port(&mut s, 0xDC),
            (0xFF, Some("in $DC: nothing: the I/O chip is disabled (port $3E)".into()))
        );
        assert_eq!(read_port(&mut s, 0xDD).0, 0xFF);
        let mut g = System::new(&[], opts(Model::Gg, false));
        g.io.input(0, 0x3F);
        g.memctl = 0xAF;
        assert_eq!(read_port(&mut g, 0xDC), (0xC0, None), "the Game Gear ignores $3E");
    }

    #[test]
    fn the_fm_units_ports_read_as_the_pads() {
        let mut s = System::new(&[], opts(Model::Sms1, true));
        s.io.input(0, 1);
        s.io.input(1, 4);
        assert_eq!((read_port(&mut s, 0xF0).0, read_port(&mut s, 0xF1).0), (0xFE, 0xFE));
        assert_eq!(read_port(&mut s, 0xF2), (0x00, None), "the audio control register at power on");
        let mut t = Trace::default();
        Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next }.io_write(0xF2, 0x07);
        assert_eq!(read_port(&mut s, 0xF2), (0x03, None), "bits 1-0 read back");
        s.memctl = 0xAF;
        assert_eq!(read_port(&mut s, 0xF2), (0x03, None), "with the I/O chip disabled too");
        assert_eq!(read_port(&mut s, 0xF1).0, 0xFF, "the pads' $DD not");
        let mut n = System::new(&[], Options { region: Region::Japan, ..opts(Model::Sms1, false) });
        n.memctl = 0xAF;
        assert_eq!(read_port(&mut n, 0xF2), (0xFF, None), "a Japanese console without the unit: no stop");
        n.memctl = 0xAB;
        n.io.input(0, 1);
        assert_eq!(read_port(&mut n, 0xF2), (0xFE, None), "port A, as a Mark III");
        let mut e = System::new(&[], opts(Model::Sms2, false));
        e.memctl = 0xAF;
        assert_eq!(read_port(&mut e, 0xF2), (0xFE, None), "an export console: %10 in bits 1-0, no stop");
        e.memctl = 0xAB;
        e.io.input(0, 0x3F);
        assert_eq!(read_port(&mut e, 0xF2), (0xC2, None), "bits 1-0 %10 over the pads");
        assert_eq!(read_port(&mut e, 0xF3).1, None, "$DD as ever");
    }

    #[test]
    fn the_psg_and_the_stereo_register_take_their_writes() {
        let mut g = System::new(&[], opts(Model::Gg, false));
        let mut t = Trace::on();
        let mut side = Side { sys: &mut g, trace: &mut t, cycle: 0, program: Program::Next };
        side.io_write(0x7F, 0x90);
        side.io_write(0x40, 0xBF);
        side.io_write(0x06, 0x0F);
        assert_eq!(
            (g.sound.psg.volume(0), g.sound.psg.volume(1), g.sound.psg.stereo(), g.io.stereo),
            (0, 15, 0x0F, 0x0F)
        );
        let psg: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Psg).map(|p| p.text.as_str()).collect();
        assert_eq!(psg, ["volume 0 0", "volume 1 15"]);
    }

    #[test]
    fn the_game_gears_registers() {
        let mut g = System::new(&[], Options { region: Region::Japan, ..opts(Model::Gg, false) });
        assert_eq!(read_port(&mut g, 0x00).0, 0x80, "Japan, NTSC, Start up");
        g.io.input(2, 1);
        assert_eq!(read_port(&mut g, 0x00).0, 0x00);
        assert_eq!((1..=6).map(|p| read_port(&mut g, p).0).collect::<Vec<_>>(), [0x7F, 0xFF, 0x00, 0xFF, 0x00, 0xFF]);
        let mut t = Trace::default();
        let mut side = Side { sys: &mut g, trace: &mut t, cycle: 0, program: Program::Next };
        for p in 0..=6 {
            side.io_write(p, 0x10 + p as u8);
        }
        assert_eq!((g.io.serial, g.io.stereo), ([0x11, 0x12, 0x13, 0x14, 0x15], 0x16));
        assert_eq!(read_port(&mut g, 0x00).0, 0x00, "$00 not written");
        assert_eq!(read_port(&mut g, 0x03).0, 0x13);
    }

    #[test]
    fn port_3f_th_latches_and_the_pad_lane() {
        let mut s = System::new(&[], opts(Model::Sms2, false));
        s.io.input(0, 0x01);
        let mut t = Trace::on();
        let mut side = Side { sys: &mut s, trace: &mut t, cycle: 5, program: Program::Next };
        side.io_write(0x3F, 0x55);
        side.io_write(0x3F, 0xF5);
        side.io_read(0xDD);
        side.io_read(0xDC);
        assert_eq!(s.vdp.h_latch, Some(s.vdp.h_counter()));
        let pad: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Pad).map(|p| p.text.as_str()).collect();
        assert_eq!(
            pad,
            [
                "$3F = 55: port A: TR in, TH out low; port B: TR in, TH out low",
                "$3F = F5: port A: TR in, TH out high; port B: TR in, TH out high; TH rose: the H counter latched",
                "read $DD = FF: pad 2: none; TH A high, TH B high",
                "read $DC = FE: pad 1: Up; pad 2: none",
            ]
        );
    }

    #[test]
    fn pause_is_nmi_on_the_master_system() {
        let mut s = System::new(&[], opts(Model::Sms2, false));
        let mut t = Trace::default();
        s.io.input(2, 1);
        assert!(Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next }.nmi());
        let mut g = System::new(&[], opts(Model::Gg, false));
        g.io.input(2, 1);
        assert!(!Side { sys: &mut g, trace: &mut t, cycle: 0, program: Program::Next }.nmi());
    }

    #[test]
    fn fetches_and_reads_are_told_apart() {
        assert!(fetches(Program::Next) && fetches(Program::Halted) && fetches(Program::Nmi));
        assert!(fetches(Program::Instr(Table::Main, 0xED)) && fetches(Program::Instr(Table::Dd, 0xFD)));
        assert!(!fetches(Program::Instr(Table::Main, 0x3A)), "LD A,(nn)'s reads");
        assert!(!fetches(Program::Instr(Table::Dd, 0xCB)), "DD CB d op: plain reads");
        assert!(!fetches(Program::Int(1)));
        let mut s = System::new(&[0x3E, 0x42], Options::default());
        let mut t = Trace::on();
        Side { sys: &mut s, trace: &mut t, cycle: 0, program: Program::Next }.read(0);
        Side { sys: &mut s, trace: &mut t, cycle: 2, program: Program::Instr(Table::Main, 0x3E) }.read(1);
        let texts: Vec<&str> = t.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["fetch $0000 = 3E (ROM)", "read $0001 = 42 (ROM)"]);
    }

    #[test]
    fn save_and_restore() {
        let mut a = System::new(&[], Options::default());
        a.vdp.regs = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
        (a.memctl, a.io.ctl, a.mapper.regs, a.run_start) = (0xAB, 0xFF, [0, 1, 2, 3], 99);
        a.instr_source = Source::Rom(0x1234);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = System::new(&[], Options::default());
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        assert_eq!(
            (b.vdp.regs, b.memctl, b.io.ctl, b.mapper.regs, b.run_start),
            (a.vdp.regs, 0xAB, 0xFF, [0, 1, 2, 3], 99)
        );
        assert_eq!(b.instr_source, Source::Rom(0x1234));
    }
}
