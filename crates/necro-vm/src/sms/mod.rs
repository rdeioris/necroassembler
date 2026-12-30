//! The Sega Master System (315-5124 and 315-5246) and Game Gear (315-5378): a Z80 at the master
//! clock / 15, 8 KB of RAM, the cartridge, the VDP, the PSG and, on the Japanese Master System, the
//! YM2413 FM unit. One timeline cycle (a tick) is one Z80 T-state (`timing.rs`).
//!
//! The machine owns the Z80 (`crate::z80`, unchanged) and the system (`bus.rs`: the ROM, the RAM,
//! the I/O port decoding, the VDP, the sound chips) and ticks them once a cycle: the VDP, then the
//! sound chips (`sound.rs`), then the Z80 (the spec's order). After the tick the breakpoints look
//! at what it did. A stereo audio sample comes every 72 ticks from power on (`take_sample`).
//!
//! ## Start
//!
//! No BIOS runs. The cartridge starts at $0000 in the state the stand-in BIOS
//! (`tests/emulator/support/sms_bios.s`, which MAME runs in the comparison) leaves when it jumps
//! there, on every model:
//!
//! - **Z80**: PC $0000, SP $DFF0, AF $AB44 (A the last value written to $3E, F from `XOR A`),
//!   BC DE HL IX IY 0, AF' BC' DE' HL' 0, I 0, R 4 (set to 0 by `LD R,A`, then four M1s), interrupt
//!   mode 0 (the reset's: the BIOS doesn't change it), IFF1 and IFF2 clear, MEMPTR 0 (its last
//!   instruction, `RET`, popped $0000), Q 0, not halted.
//! - **RAM**: all 0 but the BIOS's trampoline, `OUT ($3E),A` `RET` (D3 3E C9) at $DFF0-$DFF2, and
//!   the mapper's registers as written through the RAM, 00 00 01 02 at $DFFC-$DFFF. ($DFEE-$DFEF,
//!   the trampoline's return address, are 0 too.)
//! - **Mapper**: $FFFC-$FFFF = 0, 0, 1, 2 (its power-on values, SMS Power's Mapper page).
//! - **Port $3E** = $AB: the cartridge, RAM and I/O chip enabled; the BIOS, card and expansion
//!   slots disabled (SMS Power's Port3E: every bit active low, 7 expansion, 6 cartridge, 5 card,
//!   4 RAM, 3 BIOS, 2 I/O, 1-0 unknown, left 1).
//! - **Port $3F** = $FF: TH and TR of both pads are inputs.
//! - **VDP registers** 0-10 = $04 $80 $FF $FF $FF $FF $FB $00 $00 $00 $FF: mode 4, display off,
//!   192 lines, no interrupts, the name table at $3800, the sprites' at $3F00 with their tiles at
//!   $0000. SMS Power doesn't document what Sega's BIOSes leave there; these are the mode 4 values
//!   docs/reference/sms.md recommends (`VDP_START`).
//!
//! Task 26 checks this against MAME running the stand-in; `the_stand_in_bios_ends_in_the_start_state`
//! runs it on this machine.

pub mod breakpoint;
pub mod bus;
pub mod debuggable;
pub mod io;
pub mod lanes;
pub mod mapper;
pub mod options;
pub mod sound;
pub mod state;
pub mod timing;
pub mod vdp;

pub use self::breakpoint::Breakpoint;
pub use self::bus::System;
pub use self::lanes::lanes;
pub use self::mapper::Source;
pub use self::options::{Model, Options, Region, Video};

use self::bus::{Happened, Side};
use crate::z80::dasm::dasm;
use crate::z80::{Program, Tick, Z80};
use crate::{Component, Lane, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// The stack pointer the cartridge starts with.
pub const START_SP: u16 = 0xDFF0;
/// AF at the start: A is port $3E's value, F what `XOR A` leaves (Z and P/V).
pub const START_AF: u16 = 0xAB44;
/// R at the start.
pub const START_R: u8 = 4;
/// Port $3E's start value.
pub const MEMCTL_START: u8 = 0xAB;
/// Port $3F's start value.
pub const IOCTL_START: u8 = 0xFF;
/// The mapper's registers $FFFC-$FFFF at the start.
pub const MAPPER_START: [u8; 4] = [0, 0, 1, 2];
/// The VDP's registers 0-10 at the start.
pub const VDP_START: [u8; vdp::REGS] = [0x04, 0x80, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0x00, 0x00, 0x00, 0xFF];
/// The BIOS's trampoline (`OUT ($3E),A` `RET`), left in RAM at `START_SP`.
pub const TRAMPOLINE: [u8; 3] = [0xD3, 0x3E, 0xC9];

pub struct Sms {
    pub cpu: Z80,
    pub sys: System,
    /// The machine: saved with the state, so a snapshot says what it is.
    pub opts: Options,
    /// Settings, not machine state: neither saved nor restored. `unmapped` and `vdplost` from the
    /// start (the description offers them on by default, and the views add them to every list).
    pub breakpoints: Vec<Breakpoint>,
    cycle: u64,
    stop: Option<Stop>,
    halted: Option<String>,
    /// The instruction that retired in the last tick (taken right after it, so not saved).
    retired: Option<u32>,
    /// Where that instruction's opcode was fetched from (the bank of a ROM address).
    retired_source: Option<Source>,
    /// The audio sample the last tick made.
    sample: Option<(i16, i16)>,
}

impl Sms {
    /// A machine with `rom` in the cartridge slot, in the start state (see the module doc).
    pub fn new(rom: &[u8], opts: Options) -> Result<Sms, String> {
        opts.check()?;
        if rom.is_empty() {
            return Err("the ROM is empty".into());
        }
        let mut cpu = Z80::new();
        cpu.sp = START_SP;
        cpu.af = START_AF;
        (cpu.bc, cpu.de, cpu.hl, cpu.ix, cpu.iy) = (0, 0, 0, 0, 0);
        (cpu.af2, cpu.bc2, cpu.de2, cpu.hl2) = (0, 0, 0, 0);
        (cpu.i, cpu.r, cpu.im, cpu.memptr, cpu.q) = (0, START_R, 0, 0, 0);
        let mut sys = System::new(rom, opts);
        sys.vdp.regs = VDP_START;
        sys.vdp.line_counter = VDP_START[10];
        sys.memctl = MEMCTL_START;
        sys.io.ctl = IOCTL_START;
        sys.mapper.regs = MAPPER_START;
        sys.ram.write_slice(START_SP as usize & 0x1FFF, &TRAMPOLINE);
        sys.ram.write_slice(0x1FFC, &MAPPER_START);
        Ok(Sms {
            cpu,
            sys,
            opts,
            breakpoints: vec![Breakpoint::Unmapped, Breakpoint::VdpLost],
            cycle: 0,
            stop: None,
            halted: None,
            retired: None,
            retired_source: None,
            sample: None,
        })
    }

    /// Ticks in a frame.
    pub fn frame_ticks(&self) -> u64 {
        timing::ticks_per_frame(self.opts.video)
    }

    /// The Z80's view of memory without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        self.sys.peek(addr)
    }

    /// Where the instruction that retired in the last tick was fetched from: `Source::Rom` gives
    /// its ROM offset (so its bank), for the state and the line key.
    pub fn retired_source(&self) -> Option<Source> {
        self.retired_source
    }

    /// The instruction running, as the `Z80` lane shows it: `$0038 DI`, or the interrupt being
    /// processed. With a mapper, where it came from follows: `$8003 LD A,(HL) [bank 5]`,
    /// `[cartridge RAM]`.
    pub fn instr_text(&self) -> String {
        let pc = self.cpu.instr_pc();
        match self.cpu.program() {
            Program::Int(_) | Program::Nmi => self.cpu.program_name(),
            Program::Halted => format!("${pc:04X} HALT (halted, waiting for an interrupt)"),
            _ => {
                let text = format!("${pc:04X} {}", dasm(|a| self.sys.peek(a), pc).0);
                match self.sys.source(pc) {
                    Source::Rom(o) if self.sys.mapper.present => format!("{text} [bank {}]", o / 0x4000),
                    Source::CartRam(_) => format!("{text} [cartridge RAM]"),
                    _ => text,
                }
            }
        }
    }

    /// One T-state of the Z80, and its lane.
    fn z80_tick(&mut self, trace: &mut Trace) {
        let cycle = self.cycle;
        let program = self.cpu.program();
        // the T-state belongs to the instruction it was spent on, the one that retires included
        let key = self.sys.run_start;
        let tick = self.cpu.tick(&mut Side { sys: &mut self.sys, trace, cycle, program });
        match tick {
            // a HALT's idle cycles ended: an interrupt's processing starts
            Tick::Busy if program == Program::Halted && self.cpu.program() != Program::Halted => {
                self.sys.run_start = cycle + 1;
            }
            Tick::Busy | Tick::BusStopped => {}
            Tick::Retired { pc } => {
                self.sys.happened.pc = Some(pc);
                self.retired = Some(pc as u32);
                self.retired_source = Some(self.sys.instr_source);
                self.sys.run_start = cycle + 1;
            }
            Tick::Interrupt { vector } => {
                self.sys.happened.int = Some(vector);
                self.sys.happened.int_taken = program != Program::Nmi;
                self.sys.happened.nmi_taken = program == Program::Nmi;
                self.sys.run_start = cycle + 1;
                let name = match program {
                    Program::Int(m) => format!("mode {m} interrupt"),
                    _ => "NMI".to_string(),
                };
                trace.point(Lane::Z80, cycle, "int", || format!("interrupt taken: {name}, handler at ${vector:04X}"));
                if program != Program::Nmi {
                    trace.point(Lane::Irq, cycle, "taken", || format!("INT taken: {name}, handler at ${vector:04X}"));
                }
            }
        }
        if trace.enabled {
            trace.span(Lane::Z80, cycle, "instr", key, || self.instr_text());
        }
    }
}

impl Sms {
    /// After the tick: what the VDP did for the breakpoints, and INT's edges on the `IRQ` lane.
    fn vdp_done(&mut self, trace: &mut Trace) {
        let vdp = &mut self.sys.vdp;
        let h = &mut self.sys.happened;
        h.frame_int = vdp.raised & vdp::RAISED_FRAME != 0;
        h.line_int = vdp.raised & vdp::RAISED_LINE != 0;
        h.vdp_reg = vdp.last_reg.take();
        h.vdp_lost = vdp.lost;
        let now = vdp.int();
        if now != vdp.int_line {
            vdp.int_line = now;
            if now {
                let what = vdp.int_text();
                trace.point(Lane::Irq, self.cycle, "int", || format!("INT asserted: {what}"));
            } else {
                let why = match h.vdp_reg {
                    Some(n) => format!("reg {n} disabled it"),
                    None => "the status read".to_string(),
                };
                trace.point(Lane::Irq, self.cycle, "clear", || format!("INT cleared: {why}"));
            }
        }
    }
}

impl Machine for Sms {
    fn cycle(&self) -> u64 {
        self.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        self.sys.happened = Happened::default();
        self.retired = None;
        self.retired_source = None;
        let (changes, pause) = self.sys.io.changes(&self.opts);
        for text in changes {
            trace.point(Lane::Pad, self.cycle, "buttons", || text);
        }
        if pause {
            trace.point(Lane::Irq, self.cycle, "nmi", || "NMI pulled: Pause pressed".into());
        }
        // the VDP, then the sound chips, then the Z80
        self.sys.vdp.tick(trace, self.cycle);
        if let Some(sample) = self.sys.sound.tick(trace, self.cycle) {
            self.sample = Some(sample);
        }
        self.sys.happened.fm_keys = self.sys.sound.keys.0;
        self.z80_tick(trace);
        self.vdp_done(trace);
        self.cycle += 1;
        if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
            self.stop = Some(Stop::Breakpoint(why));
            // `step` is one-shot: gone once an instruction has retired
            if self.sys.happened.pc.is_some() {
                self.breakpoints.retain(|b| *b != Breakpoint::Step);
            }
        }
    }

    fn retired(&self) -> Option<u32> {
        self.retired
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    /// Port 0 pad 1, port 1 pad 2 (bits 0 Up, 1 Down, 2 Left, 3 Right, 4 button 1, 5 button 2),
    /// port 2 the console (bit 0 Pause, Start on the Game Gear; bit 1 Reset); 1 = pressed. Pause
    /// pulls NMI while held: the Z80 takes it once per press.
    fn input(&mut self, port: u32, value: u32) {
        self.sys.io.input(port, value);
    }

    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.sample.take()
    }

    /// A sample ends every 72 ticks from power on: the YM2413's slot counter is never reset.
    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / sound::SAMPLE_TICKS) as usize
    }

    fn save(&self, w: &mut Writer) {
        let o = &self.opts;
        w.u8(o.model as u8);
        w.u8(o.video as u8);
        w.u8(o.region as u8);
        w.bool(o.fm);
        self.cpu.save(w);
        self.sys.save(w);
        w.u64(self.cycle);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        let model = Model::ALL[r.u8() as usize];
        let video = if r.u8() == 0 { Video::Ntsc } else { Video::Pal };
        let region = if r.u8() == 0 { Region::Export } else { Region::Japan };
        self.opts = Options { model, video, region, fm: r.bool() };
        self.sys.opts = self.opts;
        self.cpu.restore(r);
        self.sys.restore(r);
        self.cycle = r.u64();
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
        self.retired = None;
        self.retired_source = None;
        self.sample = None;
    }

    /// The RAM, the cartridge RAM, VRAM, CRAM and the frame buffer (its size the same on every
    /// model and video).
    fn memories(&self) -> Vec<&PagedMem> {
        let v = &self.sys.vdp;
        vec![&self.sys.ram, &self.sys.cart_ram, &v.vram, &v.cram, &v.frame]
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let s = &mut self.sys;
        vec![&mut s.ram, &mut s.cart_ram, &mut s.vdp.vram, &mut s.vdp.cram, &mut s.vdp.frame]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM with `code` at $0000.
    fn rom(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[..code.len()].copy_from_slice(code);
        rom
    }

    /// A loop that counts in RAM through every kind of cycle: LD HL,$C100; loop: INC (HL);
    /// LD A,(HL); OUT ($BE),A; IN A,($7E); EX (SP),HL; EX (SP),HL; JR loop.
    fn counting() -> Vec<u8> {
        rom(&[0x21, 0x00, 0xC1, 0x34, 0x7E, 0xD3, 0xBE, 0xDB, 0x7E, 0xE3, 0xE3, 0x18, 0xF6])
    }

    #[test]
    fn it_starts_in_the_stand_in_bioss_state() {
        let m = Sms::new(&counting(), Options::default()).unwrap();
        let c = &m.cpu;
        assert_eq!((c.pc, c.sp, c.af, c.bc, c.de, c.hl, c.ix, c.iy), (0, 0xDFF0, 0xAB44, 0, 0, 0, 0, 0));
        assert_eq!((c.af2, c.bc2, c.de2, c.hl2, c.i, c.r, c.im), (0, 0, 0, 0, 0, 4, 0));
        assert!(!c.iff1 && !c.iff2 && !c.halted);
        assert_eq!(m.sys.ram.bytes()[0x1FF0..0x1FF3], TRAMPOLINE);
        assert_eq!(m.sys.ram.bytes()[0x1FFC..], MAPPER_START);
        assert_eq!(m.sys.ram.bytes().iter().filter(|&&b| b != 0).count(), 5, "the rest is 0");
        assert_eq!(
            (m.sys.memctl, m.sys.io.ctl, m.sys.mapper.regs, m.sys.vdp.regs),
            (0xAB, 0xFF, [0, 0, 1, 2], VDP_START)
        );
    }

    #[test]
    fn impossible_options_and_an_empty_rom_are_refused() {
        let gg = Options { model: Model::Gg, ..Options::default() };
        assert!(Sms::new(&counting(), Options { video: Video::Pal, ..gg }).is_err());
        assert!(Sms::new(&counting(), Options { fm: true, ..gg }).is_err());
        assert!(Sms::new(&[], Options::default()).is_err());
        assert!(Sms::new(&counting(), gg).is_ok());
    }

    #[test]
    fn it_runs_and_draws_the_z80_and_bus_lanes() {
        let mut m = Sms::new(&counting(), Options::default()).unwrap();
        let mut t = Trace::on();
        let mut retired = vec![];
        for _ in 0..500 {
            m.tick(&mut t);
            retired.extend(m.retired());
        }
        assert_eq!(m.cycle(), 500);
        assert!(m.sys.ram.read8(0x100) > 3, "the loop counts");
        assert_eq!(retired[..3], [0x0000, 0x0003, 0x0004]);
        let z80: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Z80).map(|r| r.text.as_str()).collect();
        assert_eq!(z80[0], "$0000 LD HL,$C100");
        assert!(z80.contains(&"$0009 EX (SP),HL"), "{z80:?}");
        let first = t.runs.iter().find(|r| r.lane == Lane::Z80).unwrap();
        assert_eq!((first.from, first.to), (0, 9), "LD HL,nn: 10 T-states");
        let bus: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Bus).map(|r| r.text.as_str()).collect();
        assert_eq!(
            bus[..4],
            ["fetch $0000 = 21 (ROM)", "read $0001 = 00 (ROM)", "read $0002 = C1 (ROM)", "fetch $0003 = 34 (ROM)"]
        );
        assert!(bus.contains(&"write $C100 = 01 (RAM)"), "{bus:?}");
        assert!(bus.iter().any(|s| s.starts_with("out $BE = ") && s.ends_with("(VDP data)")), "{bus:?}");
        assert!(bus.contains(&"in $7E = 00 (V counter/PSG)"), "{bus:?}");
        assert!(bus.contains(&"write $DFF1 = C1 (RAM)"), "EX (SP),HL at SP $DFF0: {bus:?}");
    }

    #[test]
    fn a_pc_breakpoint_stops_when_its_instruction_retires() {
        let mut m = Sms::new(&counting(), Options::default()).unwrap();
        m.breakpoints.push(Breakpoint::Pc(0x0007));
        let mut t = Trace::default();
        let stop = loop {
            m.tick(&mut t);
            if let Some(s) = m.take_stop() {
                break s;
            }
            assert!(m.cycle() < 1000);
        };
        assert_eq!(stop, Stop::Breakpoint("pc:0007".into()));
        assert_eq!(m.retired(), Some(7));
    }

    /// A 64 KB ROM (with a mapper) that pages bank 3 into slot 2 and runs there: LD A,3;
    /// LD ($FFFF),A; JP $8000; in bank 3: LD HL,$C100; loop: INC (HL); JR loop.
    fn paging() -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        rom[..8].copy_from_slice(&[0x3E, 0x03, 0x32, 0xFF, 0xFF, 0xC3, 0x00, 0x80]);
        rom[0xC000..0xC006].copy_from_slice(&[0x21, 0x00, 0xC1, 0x34, 0x18, 0xFD]);
        rom
    }

    #[test]
    fn the_z80_lane_and_the_retired_instruction_say_the_bank() {
        let mut m = Sms::new(&paging(), Options::default()).unwrap();
        let mut t = Trace::on();
        let mut sources = vec![];
        for _ in 0..200 {
            m.tick(&mut t);
            if let Some(pc) = m.retired() {
                sources.push((pc, m.retired_source().unwrap()));
            }
        }
        assert_eq!(
            sources[..4],
            [(0, Source::Rom(0)), (2, Source::Rom(2)), (5, Source::Rom(5)), (0x8000, Source::Rom(0xC000))]
        );
        let z80: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Z80).map(|r| r.text.as_str()).collect();
        assert_eq!(
            z80[..4],
            [
                "$0000 LD A,$03 [bank 0]",
                "$0002 LD ($FFFF),A [bank 0]",
                "$0005 JP $8000 [bank 0]",
                "$8000 LD HL,$C100 [bank 3]"
            ]
        );
        let mapper: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Mapper).map(|p| p.text.as_str()).collect();
        assert_eq!(mapper, ["slot 2 = bank 3"]);
        assert!(m.sys.ram.read8(0x100) > 3);
    }

    #[test]
    fn an_unmapped_breakpoint_stops_on_a_disabled_devices_read() {
        // LD A,$BB; OUT ($3E),A (the RAM off); LD A,($C000); JR $
        let mut m =
            Sms::new(&rom(&[0x3E, 0xBB, 0xD3, 0x3E, 0x3A, 0x00, 0xC0, 0x18, 0xFE]), Options::default()).unwrap();
        m.breakpoints = vec![Breakpoint::Unmapped];
        let mut t = Trace::default();
        let stop = loop {
            m.tick(&mut t);
            if let Some(s) = m.take_stop() {
                break s;
            }
            assert!(m.cycle() < 1000);
        };
        assert_eq!(stop, Stop::Breakpoint("unmapped: read $C000: nothing: the RAM is disabled".into()));
        assert_eq!(m.sys.happened.unmapped.as_deref(), Some("read $C000: nothing: the RAM is disabled"));
        assert_eq!(m.cpu.a(), 0xBB, "LD A,(nn) still in progress");
    }

    #[test]
    fn pause_is_taken_once_per_press() {
        // LD HL,$C000; JR $; at $0066: INC (HL); RETN
        let mut code = vec![0u8; 0x70];
        code[..5].copy_from_slice(&[0x21, 0x00, 0xC0, 0x18, 0xFE]);
        code[0x66..0x69].copy_from_slice(&[0x34, 0xED, 0x45]);
        let mut m = Sms::new(&rom(&code), Options::default()).unwrap();
        let mut t = Trace::on();
        let run = |m: &mut Sms, t: &mut Trace, n| {
            for _ in 0..n {
                m.tick(t);
            }
        };
        run(&mut m, &mut t, 100);
        m.input(2, 1);
        run(&mut m, &mut t, 1000);
        assert_eq!(m.sys.ram.read8(0), 1, "held: once");
        m.input(2, 0);
        run(&mut m, &mut t, 100);
        m.input(2, 1);
        run(&mut m, &mut t, 100);
        assert_eq!(m.sys.ram.read8(0), 2);
        let irq: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Irq).map(|p| p.text.as_str()).collect();
        assert_eq!(irq, ["NMI pulled: Pause pressed"; 2]);
        let pad: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Pad).map(|p| p.text.as_str()).collect();
        assert_eq!(pad, ["Pause pressed", "Pause released", "Pause pressed"]);
        let gg = Options { model: Model::Gg, ..Options::default() };
        let mut g = Sms::new(&rom(&code), gg).unwrap();
        g.input(2, 1);
        run(&mut g, &mut t, 1000);
        assert_eq!(g.sys.ram.read8(0), 0, "the Game Gear has no NMI");
    }

    /// `a` and a machine restored from its snapshot run on alike.
    fn replay(a: &mut Sms, rom: &[u8]) {
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = Sms::new(rom, Options::default()).unwrap();
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.opts, b.opts);
        assert_eq!(a.state_hash(), b.state_hash());
        let (mut ta, mut tb) = (Trace::on(), Trace::on());
        for _ in 0..3_000 {
            a.tick(&mut ta);
            b.tick(&mut tb);
            assert_eq!(a.retired(), b.retired());
        }
        assert_eq!(a.cycle(), b.cycle());
        assert_eq!(a.state_hash(), b.state_hash());
        let log = |t: &Trace| -> Vec<(Lane, u64, u64, String)> {
            t.runs.iter().map(|r| (r.lane, r.from, r.to, r.text.clone())).collect()
        };
        assert_eq!(log(&ta), log(&tb));
    }

    #[test]
    fn save_and_restore_mid_instruction_replay_bit_exactly() {
        let rom = counting();
        let mut a = Sms::new(&rom, Options::default()).unwrap();
        let mut t = Trace::default();
        // into EX (SP),HL's 19 T-states, past its reads
        while !(a.cpu.instr_pc() == 0x0009 && matches!(a.cpu.program(), Program::Instr(..))) {
            a.tick(&mut t);
        }
        for _ in 0..8 {
            a.tick(&mut t);
        }
        assert_eq!(a.retired(), None, "in the middle of an instruction");
        replay(&mut a, &rom);
    }

    #[test]
    fn a_paged_run_replays_with_its_mapper_and_cartridge_ram() {
        let rom = paging();
        let mut a = Sms::new(&rom, Options::default()).unwrap();
        a.sys.cart_ram.write8(0x7FFF, 0x5A);
        let mut t = Trace::default();
        for _ in 0..77 {
            a.tick(&mut t);
        }
        assert_eq!(a.sys.mapper.regs[3], 3);
        replay(&mut a, &rom);
    }

    #[test]
    fn the_vdp_replays_in_the_middle_of_a_command() {
        // LD A,0; OUT ($BF),A; LD A,$C0; OUT ($BF),A (CRAM at 0); loop: OUT ($BE),A; INC A;
        // OUT ($BF),A (a first byte, or a second); JR loop
        let rom = rom(&[0x3E, 0x00, 0xD3, 0xBF, 0x3E, 0xC0, 0xD3, 0xBF, 0xD3, 0xBE, 0x3C, 0xD3, 0xBF, 0x18, 0xF9]);
        for model in Model::ALL {
            let mut a = Sms::new(&rom, Options { model, ..Options::default() }).unwrap();
            let mut t = Trace::default();
            while !a.sys.vdp.latch || a.cycle() < 300 || a.sys.vdp.mclk != 5 {
                a.tick(&mut t);
            }
            // mid-pixel, mid-command, with the H counter latched
            a.sys.latch_h();
            assert!(a.sys.vdp.cram.bytes().iter().any(|&b| b != 0) || a.sys.vdp.vram.bytes().iter().any(|&b| b != 0));
            replay(&mut a, &rom);
        }
    }

    /// IM 1, the frame interrupt on (reg 1 = $A0), HALT in a loop; the handler at $0038 reads the
    /// status and counts at $C000.
    fn frames() -> Vec<u8> {
        let mut code = vec![0u8; 0x42];
        code[..0x12].copy_from_slice(&[
            0xF3, 0xED, 0x56, 0x31, 0xF0, 0xDF, 0x3E, 0xA0, 0xD3, 0xBF, 0x3E, 0x81, 0xD3, 0xBF, 0xFB, 0x76, 0x18, 0xFD,
        ]);
        code[0x38..0x41].copy_from_slice(&[0xDB, 0xBF, 0x21, 0x00, 0xC0, 0x34, 0xFB, 0xED, 0x4D]);
        rom(&code)
    }

    #[test]
    fn the_frame_interrupt_is_taken_and_the_irq_lane_tells_it() {
        let mut m = Sms::new(&frames(), Options::default()).unwrap();
        let mut t = Trace::on();
        for _ in 0..3 * m.frame_ticks() {
            m.tick(&mut t);
        }
        assert_eq!(m.sys.ram.read8(0), 3, "once a frame");
        let irq: Vec<(u64, &str)> =
            t.points.iter().filter(|p| p.lane == Lane::Irq).map(|p| (p.cycle, p.text.as_str())).collect();
        assert_eq!(irq[0], (193 * 228, "frame interrupt raised on line 193 (V C1h)"));
        assert_eq!(irq[1], (193 * 228, "INT asserted: frame interrupt"));
        assert_eq!(irq[2].1, "INT taken: mode 1 interrupt, handler at $0038");
        assert!(irq[2].0 - irq[1].0 <= 3 + 13, "from HALT: at most 3 T-states, and the 13 of the acknowledge");
        assert_eq!(irq[3].1, "INT cleared: the status read");
        assert_eq!(irq.len(), 12);
        let z80: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Z80).map(|p| p.text.as_str()).collect();
        assert_eq!(z80, ["interrupt taken: mode 1 interrupt, handler at $0038"; 3]);
    }

    #[test]
    fn interrupt_and_vdp_breakpoints() {
        for (b, name) in [
            (Breakpoint::VdpReg(1), "vdpreg:01"),
            (Breakpoint::FrameInt, "vdpint:frame"),
            (Breakpoint::Int, "int"),
            (Breakpoint::LineInt, "vdpint:line"),
        ] {
            let mut m = Sms::new(&frames(), Options::default()).unwrap();
            m.breakpoints.push(b);
            // the line counter from 2 (the start's $FF never runs down in 193 lines)
            (m.sys.vdp.regs[10], m.sys.vdp.line_counter) = (2, 2);
            let mut t = Trace::default();
            let stop = loop {
                m.tick(&mut t);
                if let Some(s) = m.take_stop() {
                    break s;
                }
                assert!(m.cycle() < 60_000, "{name}");
            };
            assert_eq!(stop, Stop::Breakpoint(name.into()));
            match b {
                Breakpoint::VdpReg(_) => assert_eq!(m.sys.vdp.regs[1], 0xA0),
                Breakpoint::FrameInt => assert_eq!(m.cycle() - 1, 193 * 228),
                Breakpoint::Int => assert_eq!(m.cpu.pc, 0x0038),
                _ => {
                    assert_eq!((m.cycle() - 1, m.sys.vdp.line), (2 * 228, 2), "as line 2 starts");
                    assert!(m.sys.vdp.regs[0] & 0x10 == 0, "raised, though disabled");
                }
            }
        }
    }

    /// The display on (reg 1 = $C0), then data port writes 11 T-states apart: OUT ($BE),A twice
    /// and JR back.
    fn crowding() -> Vec<u8> {
        rom(&[0x3E, 0xC0, 0xD3, 0xBF, 0x3E, 0x81, 0xD3, 0xBF, 0xD3, 0xBE, 0xD3, 0xBE, 0x18, 0xFA])
    }

    #[test]
    fn a_vdplost_breakpoint_stops_on_a_lost_write() {
        let mut m = Sms::new(&crowding(), Options::default()).unwrap();
        m.breakpoints.push(Breakpoint::VdpLost);
        let mut t = Trace::default();
        let stop = loop {
            m.tick(&mut t);
            if let Some(s) = m.take_stop() {
                break s;
            }
            assert!(m.cycle() < 60_000);
        };
        assert_eq!(stop, Stop::Breakpoint("vdplost".into()));
        assert!(m.sys.happened.vdp_lost && m.sys.vdp.pending.is_some());
        assert!(m.sys.vdp.renders(m.sys.vdp.fetch_line()), "lost where the picture takes the slots");
    }

    #[test]
    fn an_access_waiting_for_its_slot_replays() {
        let rom = crowding();
        let mut a = Sms::new(&rom, Options::default()).unwrap();
        let mut t = Trace::default();
        while !(a.cycle() > 5_000 && a.sys.vdp.pending.is_some_and(|p| p.wait > 0)) {
            a.tick(&mut t);
        }
        replay(&mut a, &rom);
    }

    #[test]
    fn a_pending_interrupt_replays() {
        let rom = frames();
        let mut a = Sms::new(&rom, Options::default()).unwrap();
        let mut t = Trace::default();
        while !a.sys.vdp.int_line {
            a.tick(&mut t);
        }
        a.tick(&mut t);
        assert!(a.sys.vdp.int_line && matches!(a.cpu.program(), Program::Halted | Program::Int(_)));
        replay(&mut a, &rom);
    }

    #[test]
    fn the_options_are_in_the_snapshot() {
        let rom = counting();
        let opts = Options { model: Model::Sms1, video: Video::Pal, region: Region::Japan, fm: true };
        let mut a = Sms::new(&rom, opts).unwrap();
        let mut t = Trace::default();
        for _ in 0..1_234 {
            a.tick(&mut t);
        }
        replay(&mut a, &rom);
        assert_eq!(a.frame_ticks(), 71_364);
    }

    #[test]
    fn the_stand_in_bios_ends_in_the_start_state() {
        use necroassembler::{assembler_for, source::StdFs};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/emulator/support/sms_bios.s");
        let src = std::fs::read_to_string(&path).unwrap();
        let fs = StdFs { include_paths: vec![] };
        let asm = assembler_for("sms", &fs).unwrap();
        let bios = asm.assemble_source(&path.to_string_lossy(), &src).unwrap_or_else(|_| panic!("sms_bios.s")).bytes;
        // the BIOS in the cartridge's place, from a power-on Z80 and RAM full of garbage; it runs
        // until its trampoline's RET retires (on a console that RET goes to the cartridge)
        let mut m = Sms::new(&bios, Options::default()).unwrap();
        m.cpu = Z80::new();
        m.sys.ram.write_slice(0, &(0..0x2000u32).map(|k| (k * 7 + 5) as u8).collect::<Vec<_>>());
        (m.sys.memctl, m.sys.io.ctl, m.sys.mapper.regs) = (0, 0, [9, 9, 9, 9]);
        let mut t = Trace::default();
        while m.retired() != Some(0xDFF2) {
            m.tick(&mut t);
            assert!(m.cycle() < 1_000_000, "the BIOS never handed over");
        }
        let want = Sms::new(&counting(), Options::default()).unwrap();
        let (c, w) = (&m.cpu, &want.cpu);
        let regs = |c: &Z80| {
            [c.pc, c.sp, c.af, c.bc, c.de, c.hl, c.ix, c.iy, c.af2, c.bc2, c.de2, c.hl2, c.memptr]
                .into_iter()
                .chain([c.i, c.r, c.im, c.q].map(u16::from))
                .collect::<Vec<u16>>()
        };
        assert_eq!(regs(c), regs(w));
        assert_eq!((c.iff1, c.iff2, c.halted, c.program()), (false, false, false, Program::Next));
        assert_eq!(m.sys.ram.bytes(), want.sys.ram.bytes());
        assert_eq!(
            (m.sys.memctl, m.sys.io.ctl, &m.sys.mapper.regs),
            (want.sys.memctl, want.sys.io.ctl, &want.sys.mapper.regs)
        );
        // the VDP's registers: its eleven writes, value then CMD_REG | n, are the start values
        let table = bios.windows(2).position(|p| p == [VDP_START[0], 0x80]).expect("the register table");
        for (n, v) in VDP_START.iter().enumerate() {
            assert_eq!(bios[table + 2 * n..table + 2 * n + 2], [*v, 0x80 | n as u8], "register {n}");
        }
    }
}
