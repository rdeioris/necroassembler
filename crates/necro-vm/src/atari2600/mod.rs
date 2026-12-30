//! The Atari 2600 (VCS, NTSC): a 6507 (a 6502 on a 13-bit bus, no interrupt pins) at 1.193182 MHz,
//! the TIA (the picture, the sound, the fire buttons) at three colour clocks per CPU cycle, the
//! 6532 RIOT (128 bytes of RAM, the timer, the joysticks' and switches' ports) and a 2 or 4 KB
//! cartridge. One timeline cycle is one CPU cycle.
//!
//! **A tick.** The CPU makes its cycle's bus access first (`Mos6502::tick` through `Bus`), then the
//! chips do their share (`Bus::after_cpu`): the TIA's three colour clocks (a register write taking
//! effect after them, `timing::WRITE_DELAY`), the RIOT's cycle. WSYNC holds RDY low until the line
//! ends; a cycle the CPU is held is `Tick::Stalled`, and the TIA and the RIOT go on.
//!
//! **Power-on.** The CPU runs its RESET sequence (seven cycles, then the vector at $FFFC); the TIA
//! starts at the start of a line, every register 0; the RAM is 0. Every run is the same.
//!
//! **A JAM** halts the machine with an error naming the opcode and its address.
//!
//! **In the debugger**: the lanes (`lanes.rs`), the breakpoints (`breakpoint.rs`), the state
//! (`state.rs`) and the rest of `Debuggable` (`debuggable.rs`).

pub mod breakpoint;
pub mod bus;
pub mod debuggable;
pub mod input;
pub mod lanes;
pub mod palette;
pub mod riot;
pub mod state;
pub mod tia;
pub mod timing;

pub use self::breakpoint::Breakpoint;
pub use self::bus::Bus;
pub use self::lanes::lanes;
use self::lanes::{Before, Happened};
use crate::mos6502::debug::{trace_cycle, CommonBreak};
use crate::mos6502::{Mos6502, Mos6502Bus, Tick, Variant};
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// The console with a cartridge in it.
pub struct Atari2600 {
    pub cpu: Mos6502,
    pub bus: Bus,
    /// The breakpoints, settings rather than machine state (neither saved nor restored), split as
    /// the NES's: the 6502's (`jam` always among them) and the chips' (`set_breakpoints` fills
    /// both), so that a tick with no chip breakpoint and no trace needn't work out what the chips
    /// did.
    pub common: Vec<CommonBreak>,
    pub chips: Vec<Breakpoint>,
    /// What the last tick's CPU cycle did.
    pub last_tick: Tick,
    stop: Option<Stop>,
    halted: Option<String>,
}

impl Atari2600 {
    /// A console at power-on with the cartridge image `rom` (2 or 4 KB) in its slot.
    pub fn new(rom: &[u8]) -> Result<Atari2600, String> {
        if rom.len() != 0x800 && rom.len() != 0x1000 {
            return Err(format!("a 2600 cartridge is 2048 or 4096 bytes, not {}", rom.len()));
        }
        Ok(Atari2600 {
            cpu: Mos6502::new(Variant::Nmos),
            bus: Bus::new(rom.to_vec()),
            common: vec![CommonBreak::Jam],
            chips: vec![],
            last_tick: Tick::Busy,
            stop: None,
            halted: None,
        })
    }

    /// The CPU's view of memory without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }
}

impl Machine for Atari2600 {
    fn cycle(&self) -> u64 {
        self.bus.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.halted.is_some() {
            return;
        }
        let cycle = self.bus.cycle;
        // what the chips did is only worked out for the trace or a chip breakpoint
        let watch = trace.enabled || !self.chips.is_empty();
        let before = watch.then(|| Before::of(&self.bus));
        let tick = self.cpu.tick(&mut self.bus);
        self.last_tick = tick;
        self.bus.after_cpu();
        let bus = &self.bus;
        trace_cycle(trace, cycle, &self.cpu, tick, "WSYNC", &|a| bus.peek_at(a));
        let mut why = self.common.iter().find_map(|b| b.hit(&self.cpu, tick));
        if let Some(before) = before {
            let happened = Happened::of(&before, &self.cpu, &self.bus);
            lanes::trace(trace, cycle, self, &before, &happened);
            why = why.or_else(|| self.chips.iter().find_map(|b| b.hit(self, tick, &happened)));
        }
        if let Some(why) = why {
            self.stop = Some(Stop::Breakpoint(why));
        }
        if let (Some(op), Tick::Jammed) = (self.cpu.jammed, tick) {
            let why = format!("JAM opcode {op:02X} at {:04X}", self.cpu.running.pc);
            self.halted = Some(why.clone());
            self.stop = Some(Stop::Error(why));
        }
    }

    fn retired(&self) -> Option<u32> {
        match self.last_tick {
            Tick::Retired { pc } => Some(pc as u32),
            _ => None,
        }
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        self.cpu.save(w);
        self.bus.save(w);
        save_tick(w, self.last_tick);
        w.bool(self.halted.is_some());
        w.bytes(self.halted.as_deref().unwrap_or("").as_bytes());
    }

    fn restore(&mut self, r: &mut Reader) {
        self.cpu.restore(r);
        self.bus.restore(r);
        self.last_tick = restore_tick(r);
        let halted = r.bool();
        let why = String::from_utf8_lossy(r.bytes()).into_owned();
        self.halted = halted.then_some(why);
        self.stop = None;
    }

    /// The RIOT's RAM and the TIA's frame.
    fn memories(&self) -> Vec<&PagedMem> {
        self.bus.memories()
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        self.bus.memories_mut()
    }

    /// The TIA's sample, every `timing::SAMPLE_CYCLES` cycles.
    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.bus.tia.sample.take()
    }

    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / timing::SAMPLE_CYCLES) as usize
    }

    /// Port 0 is the joysticks, port 1 the console's switches (`input`'s constants).
    fn input(&mut self, port: u32, value: u32) {
        match port {
            0 => self.bus.input.joysticks = value as u16,
            1 => self.bus.input.switches = value as u8,
            _ => {}
        }
    }
}

fn save_tick(w: &mut Writer, t: Tick) {
    let (kind, v) = match t {
        Tick::Busy => (0, 0),
        Tick::Retired { pc } => (1, pc),
        Tick::Interrupt { vector } => (2, vector),
        Tick::Stalled { addr } => (3, addr),
        Tick::Jammed => (4, 0),
    };
    w.u8(kind);
    w.u16(v);
}

fn restore_tick(r: &mut Reader) -> Tick {
    let (kind, v) = (r.u8(), r.u16());
    match kind {
        0 => Tick::Busy,
        1 => Tick::Retired { pc: v },
        2 => Tick::Interrupt { vector: v },
        3 => Tick::Stalled { addr: v },
        _ => Tick::Jammed,
    }
}

#[cfg(test)]
mod tests;
