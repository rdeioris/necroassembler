//! SNK's Neo Geo: the home console (AES) and the arcade board with one slot (MVS). A 68000 at 12 MHz, the
//! LSPC video chip, a Z80 at 4 MHz and a YM2610. One timeline cycle (a tick) is one 68000 clock (`timing.rs`).
//!
//! The machine owns the 68000 and the system (`bus.rs`: the memories, the latch, the pads and the chips) and
//! ticks them once a cycle: the video, the YM2610, the Z80, then the 68000, so a register the 68000 reads is
//! what the chips made of this clock. After the tick the breakpoints look at what it did.
//!
//! It starts at reset, with the vectors in the system ROM: ours (`system/`) or a real one (`options.rs`).

pub mod breakpoint;
pub mod bus;
pub mod card;
pub mod cart;
pub mod debuggable;
pub mod io;
pub mod lanes;
pub mod latch;
pub mod lspc;
pub mod options;
pub mod state;
pub mod system;
pub mod timing;
pub mod ym2610;
pub mod z80bus;

pub use self::breakpoint::Breakpoint;
pub use self::bus::System;
pub use self::lanes::lanes;
pub use self::options::{Model, Options, Region, Roms};

use self::cart::Cart;
use self::options::Board;
use self::timing::TICKS_PER_SAMPLE;
use crate::m68k::M68k;
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

pub struct NeoGeo {
    pub cpu: M68k,
    pub sys: System,
    /// Settings, not machine state: neither saved nor restored. The ones a program's mistakes hit are on from
    /// the start.
    pub breakpoints: Vec<Breakpoint>,
    cycle: u64,
    stop: Option<Stop>,
    halted: Option<String>,
}

impl NeoGeo {
    /// A machine with the cartridge of a `.neo` file, at reset.
    pub fn new(neo: &[u8], opts: Options, roms: Roms) -> Result<NeoGeo, String> {
        opts.check()?;
        let cart = Cart::new(neo)?;
        let board = Board::new(&opts, roms)?;
        let mut m = NeoGeo {
            cpu: M68k::new(),
            sys: System::new(cart, board, opts),
            breakpoints: vec![Breakpoint::Unmapped, Breakpoint::VramFast, Breakpoint::Watchdog],
            cycle: 0,
            stop: None,
            halted: None,
        };
        m.reset();
        Ok(m)
    }

    /// The reset line.
    fn reset(&mut self) {
        self.cpu.reset();
        self.sys.reset();
    }

    /// The 68000's view of memory without side effects.
    pub fn peek(&self, addr: u32) -> u8 {
        self.sys.peek8(addr)
    }
}

impl Machine for NeoGeo {
    fn cycle(&self) -> u64 {
        self.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        if self.sys.happened.watchdog {
            self.reset();
        }
        self.sys.tick(trace, self.cycle);
        self.cpu.tick(&mut self.sys, trace, self.cycle);
        self.cycle += 1;
        if let Some(why) = &self.cpu.halted {
            self.halted = Some(why.clone());
            self.stop = Some(Stop::Error(why.clone()));
            return;
        }
        if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
            self.stop = Some(Stop::Breakpoint(why));
            // `step` and `z80step` are one-shot
            if self.cpu.retired.is_some() {
                self.breakpoints.retain(|b| *b != Breakpoint::Step);
            }
            if self.sys.happened.z80_pc.is_some() {
                self.breakpoints.retain(|b| *b != Breakpoint::Z80Step);
            }
        }
    }

    fn retired(&self) -> Option<u32> {
        self.cpu.retired
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.sys.sample.take()
    }

    /// A sample ends every 216 ticks from power-on: a reset doesn't stop the YM2610's clock.
    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / TICKS_PER_SAMPLE as u64) as usize
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    /// Ports 0 and 1 are the pads (bits 0 Up, 1 Down, 2 Left, 3 Right, 4 A, 5 B, 6 C, 7 D, 8 Start, 9
    /// Select), port 2 the MVS's cabinet (bits 0-3 coins 1-4, 4 the service button, 5 the test button), port 3
    /// and those from $1000 on the memory card (`card.rs`).
    fn input(&mut self, port: u32, value: u32) {
        let opts = self.sys.opts;
        self.sys.io.input(port, value, &opts);
        self.sys.card.input(port, value);
    }

    fn save(&self, w: &mut Writer) {
        let o = &self.sys.opts;
        w.u8(o.model as u8);
        w.u8(o.region as u8);
        w.bool(o.dips.is_some());
        w.u8(o.dips.unwrap_or(0));
        self.cpu.save(w);
        self.sys.save(w);
        // a watchdog that ran out resets the machine on the next tick
        w.bool(self.sys.happened.watchdog);
        w.u64(self.cycle);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        let (model, region) = (Model::ALL[r.u8() as usize], Region::ALL[r.u8() as usize]);
        let (on, dips) = (r.bool(), r.u8());
        self.sys.opts = Options { model, region, dips: on.then_some(dips) };
        self.cpu.restore(r);
        self.sys.restore(r);
        self.sys.happened.watchdog = r.bool();
        self.cycle = r.u64();
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
    }

    /// Work RAM, backup RAM, the card, the Z80's RAM, VRAM, the palettes and the frame buffer.
    fn memories(&self) -> Vec<&PagedMem> {
        let v = &self.sys.lspc;
        vec![&self.sys.ram, &self.sys.backup, &self.sys.card.mem, &self.sys.z80.ram, &v.vram, &v.palette, &v.frame_buffer]
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        let s = &mut self.sys;
        let v = &mut s.lspc;
        vec![
            &mut s.ram,
            &mut s.backup,
            &mut s.card.mem,
            &mut s.z80.ram,
            &mut v.vram,
            &mut v.palette,
            &mut v.frame_buffer,
        ]
    }
}
