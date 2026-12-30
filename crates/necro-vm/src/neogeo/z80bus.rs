//! The Z80, its bus and its line to the 68000.
//!
//! | Addresses   | What answers                                                   |
//! |-------------|----------------------------------------------------------------|
//! | $0000-$7FFF | the first 32 KB of the M ROM                                   |
//! | $8000-$BFFF | a 16 KB bank of it                                             |
//! | $C000-$DFFF | an 8 KB bank                                                   |
//! | $E000-$EFFF | a 4 KB bank                                                    |
//! | $F000-$F7FF | a 2 KB bank                                                    |
//! | $F800-$FFFF | 2 KB of RAM                                                    |
//!
//! | Port (bits 3-2 of its low byte) | Read                               | Write                       |
//! |---------------------------------|------------------------------------|-----------------------------|
//! | $00-$03                         | the 68000's command; ends the NMI  | clears the command          |
//! | $04-$07                         | the YM2610                         | the YM2610                  |
//! | $08-$0B                         | selects the bank at $F000, $E000, $C000 or $8000: the port's high byte | the NMI on; with bit 4 set, off |
//! | $0C-$0F                         | -                                  | the reply to the 68000      |
//!
//! The 68000 writes a command at REG_SOUND, which asks for an NMI: it comes at once, or when the Z80 turns its
//! NMI on. The YM2610's timers drive the INT line. Memory has no waits.
//!
//! The banks are undefined at power-on; here they show the M ROM's first 62 KB in order. ESTIMATE: a read that
//! only selects a bank, and one of $0C, give $FF.
//!
//! On the MVS the M ROM is the board's until the system latch chooses the cartridge's.

use super::bus::System;
use super::latch;
use crate::z80::dasm::dasm;
use crate::z80::{fetches, Access, Program, Tick, Z80Bus, Z80};
use crate::{Component, Lane, PagedMem, Reader, Trace, Writer};

pub const RAM_SIZE: usize = 0x800;
/// The windows by port: where each starts, and its size.
pub const WINDOWS: [(u16, usize); 4] = [(0xF000, 0x800), (0xE000, 0x1000), (0xC000, 0x2000), (0x8000, 0x4000)];
/// The banks that show the ROM in order.
const BANKS: [u8; 4] = [30, 14, 6, 2];

pub struct SoundCpu {
    pub core: Z80,
    pub ram: PagedMem,
    /// By port, as `WINDOWS`.
    pub banks: [u8; 4],
    /// REG_SOUND's two latches.
    pub command: u8,
    pub reply: u8,
    /// A command nothing has read yet, and whether it may interrupt.
    pub pending: bool,
    pub nmi_on: bool,
    /// Ticks into the T-state.
    phase: u8,
    /// The cycle the instruction on the `Z80` lane began on: the key of its run.
    run_start: u64,
}

impl Default for SoundCpu {
    fn default() -> SoundCpu {
        SoundCpu {
            core: Z80::new(),
            ram: PagedMem::new(RAM_SIZE),
            banks: BANKS,
            command: 0,
            reply: 0,
            pending: false,
            nmi_on: false,
            phase: 0,
            run_start: 0,
        }
    }
}

impl SoundCpu {
    /// The reset line. The RAM and the cartridge's banks stay.
    pub fn reset(&mut self) {
        self.core.reset();
        self.command = 0;
        self.reply = 0;
        self.pending = false;
        self.nmi_on = false;
    }

    /// The offset in the M ROM of a Z80 address below the RAM.
    pub fn offset(&self, addr: u16) -> usize {
        match WINDOWS.iter().zip(self.banks).find(|((start, size), _)| addr & !(*size as u16 - 1) == *start) {
            Some(((_, size), bank)) => bank as usize * size + (addr as usize & (size - 1)),
            None => addr as usize,
        }
    }
}

impl System {
    /// The M ROM the Z80 sees: the MVS starts on its board's.
    pub fn m_rom(&self) -> &[u8] {
        if self.mvs() && !self.latch.on(latch::CART_ROMS) {
            &self.board.sm1
        } else {
            &self.cart.m
        }
    }

    pub fn z80_peek(&self, addr: u16) -> u8 {
        if addr >= 0xF800 {
            return self.z80.ram.read8(addr as usize & (RAM_SIZE - 1));
        }
        let rom = self.m_rom();
        // the lines a ROM doesn't have are ignored
        let at = self.z80.offset(addr) & (rom.len().next_power_of_two() - 1);
        rom.get(at).copied().unwrap_or(0xFF)
    }

    /// The 68000 writes REG_SOUND.
    pub fn send_command(&mut self, v: u8, trace: &mut Trace, cycle: u64) {
        let lost = self.z80.pending;
        self.z80.command = v;
        self.z80.pending = true;
        self.happened.command = Some(v);
        trace.point(Lane::SoundCmd, cycle, "command", || {
            let note = match (lost, self.z80.nmi_on) {
                (true, _) => " (the one before was never read)",
                (_, false) => " (the Z80's NMI is off)",
                _ => "",
            };
            format!("command ${v:02X}{note}")
        });
    }

    /// One tick for the Z80.
    pub fn z80_tick(&mut self, trace: &mut Trace, cycle: u64) {
        self.z80.phase += 1;
        if self.z80.phase as u32 == super::timing::TICKS_PER_T {
            self.z80.phase = 0;
            self.z80_step(trace, cycle);
        }
        if trace.enabled {
            trace.span(Lane::Z80, cycle, "instr", self.z80.run_start, || self.z80_instr_text());
            if self.z80.pending {
                let v = self.z80.command;
                trace.span(Lane::SoundCmd, cycle, "pending", v as u64, || format!("command ${v:02X} waits"));
            }
        }
    }

    fn z80_step(&mut self, trace: &mut Trace, cycle: u64) {
        // the core is copied out while it runs, so its bus can have the rest of the system
        let mut core = self.z80.core.clone();
        let program = core.program();
        let tick = core.tick(&mut Z80Side { sys: self, trace, cycle, fetch: fetches(program) });
        self.z80.core = core;
        match tick {
            // a HALT's idle cycles ended: an interrupt's processing starts
            Tick::Busy if program == Program::Halted && self.z80.core.program() != Program::Halted => {
                self.z80.run_start = cycle + 1;
            }
            Tick::Busy | Tick::BusStopped => {}
            Tick::Retired { pc } => {
                self.happened.z80_pc = Some(pc);
                self.z80.run_start = cycle + 1;
            }
            Tick::Interrupt { vector } => {
                self.z80.run_start = cycle + 1;
                let nmi = !matches!(program, Program::Int(_));
                self.happened.nmi = nmi;
                self.happened.z80_int = !nmi;
                let name = if nmi { "NMI" } else { "timer interrupt" };
                let lane = if nmi { Lane::SoundCmd } else { Lane::Z80 };
                trace.point(lane, cycle, "int", || format!("{name} taken, handler at ${vector:04X}"));
            }
        }
    }

    /// The Z80's instruction running, or the interrupt being processed.
    pub fn z80_instr_text(&self) -> String {
        let core = &self.z80.core;
        let pc = core.instr_pc();
        match core.program() {
            Program::Int(_) | Program::Nmi => core.program_name(),
            Program::Halted => format!("${pc:04X} HALT (halted, waiting for an interrupt)"),
            _ => format!("${pc:04X} {}", dasm(|a| self.z80_peek(a), pc).0),
        }
    }
}

/// The Z80's side of the system for one T-state.
struct Z80Side<'a> {
    sys: &'a mut System,
    trace: &'a mut Trace,
    cycle: u64,
    /// A read now is an opcode fetch.
    fetch: bool,
}

impl Z80Side<'_> {
    fn point(&mut self, kind: &'static str, text: impl FnOnce() -> String) {
        self.trace.point(Lane::Z80Bus, self.cycle, kind, text);
    }
}

impl Z80Bus for Z80Side<'_> {
    fn read(&mut self, addr: u16) -> Access {
        let v = self.sys.z80_peek(addr);
        // opcodes are the `Z80` lane's
        if self.fetch {
            return Access::Ready(v);
        }
        self.sys.happened.z80_read = Some(addr);
        self.point("read", || format!("read ${addr:04X} = ${v:02X}"));
        Access::Ready(v)
    }

    fn write(&mut self, addr: u16, v: u8) -> Access {
        self.sys.happened.z80_write = Some(addr);
        if addr >= 0xF800 {
            self.sys.z80.ram.write8(addr as usize & (RAM_SIZE - 1), v);
            self.point("write", || format!("write ${addr:04X} = ${v:02X}"));
        } else {
            self.point("rom", || format!("write ${addr:04X} = ${v:02X}: that's ROM"));
        }
        Access::Ready(0)
    }

    fn io_read(&mut self, port: u16) -> Access {
        let z = &mut self.sys.z80;
        let v = match port & 0x0C {
            0x00 => {
                let v = z.command;
                z.pending = false;
                self.trace.point(Lane::SoundCmd, self.cycle, "taken", || format!("command ${v:02X} read"));
                v
            }
            0x04 => self.sys.ym.read(port as u8),
            0x08 => {
                let n = (port & 3) as usize;
                let bank = (port >> 8) as u8;
                z.banks[n] = bank;
                self.sys.happened.z80_bank = Some(n as u8);
                let (start, size) = WINDOWS[n];
                self.point("bank", || format!("bank {bank} at ${start:04X}: M ROM ${:06X}", bank as usize * size));
                return Access::Ready(0xFF);
            }
            _ => 0xFF,
        };
        self.point("in", || format!("in ${:02X} = ${v:02X}", port as u8));
        Access::Ready(v)
    }

    fn io_write(&mut self, port: u16, v: u8) -> Access {
        self.point("out", || format!("out ${:02X} = ${v:02X}", port as u8));
        let z = &mut self.sys.z80;
        match port & 0x0C {
            0x00 => z.command = 0,
            0x04 => self.sys.ym.write(port as u8, v, self.trace, self.cycle),
            0x08 => {
                z.nmi_on = port & 0x10 == 0;
                let on = if z.nmi_on { "on" } else { "off" };
                self.trace.point(Lane::SoundCmd, self.cycle, "nmi", || format!("the Z80's NMI {on}"));
            }
            _ => {
                z.reply = v;
                self.sys.happened.reply = Some(v);
                self.trace.point(Lane::SoundCmd, self.cycle, "reply", || format!("reply ${v:02X}"));
            }
        }
        Access::Ready(0)
    }

    fn int(&self) -> bool {
        self.sys.ym.irq()
    }

    fn nmi(&self) -> bool {
        self.sys.z80.pending && self.sys.z80.nmi_on
    }

    fn busreq(&self) -> bool {
        false
    }

    fn peek(&self, addr: u16) -> u8 {
        self.sys.z80_peek(addr)
    }
}

impl Component for SoundCpu {
    /// The RAM is kept as pages: it is not here.
    fn save(&self, w: &mut Writer) {
        self.core.save(w);
        w.bytes(&self.banks);
        w.u8(self.command);
        w.u8(self.reply);
        w.bool(self.pending);
        w.bool(self.nmi_on);
        w.u8(self.phase);
        w.u64(self.run_start);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.core.restore(r);
        self.banks.copy_from_slice(r.bytes());
        self.command = r.u8();
        self.reply = r.u8();
        self.pending = r.bool();
        self.nmi_on = r.bool();
        self.phase = r.u8();
        self.run_start = r.u64();
    }
}

#[cfg(test)]
mod tests {
    use super::super::cart::Cart;
    use super::super::options::Board;
    use super::super::{Model, Options, Roms};
    use super::*;
    use crate::z80::Table;

    /// A console whose M ROM of `kb` KB has its 2 KB page's number in every byte, but for `code` at the start.
    fn system(kb: usize, code: &[u8]) -> System {
        let mut m: Vec<u8> = (0..kb << 10).map(|k| (k >> 11) as u8).collect();
        m[..code.len()].copy_from_slice(code);
        let rom = |v: Vec<u8>| -> std::sync::Arc<[u8]> { v.into() };
        let cart = Cart {
            p: rom(vec![0; 256]),
            s: rom(vec![]),
            m: rom(m),
            v1: rom(vec![]),
            v2: rom(vec![]),
            c: rom(vec![]),
            name: String::new(),
            maker: String::new(),
            bank: 0,
        };
        let opts = Options { model: Model::Aes, ..Options::default() };
        System::new(cart, Board::new(&opts, Roms::default()).unwrap(), opts)
    }

    fn side<'a>(s: &'a mut System, t: &'a mut Trace) -> Z80Side<'a> {
        Z80Side { sys: s, trace: t, cycle: 0, fetch: fetches(Program::Instr(Table::Main, 0x7E)) }
    }

    fn input(s: &mut System, port: u16) -> u8 {
        match side(s, &mut Trace::default()).io_read(port) {
            Access::Ready(v) => v,
            _ => panic!("no waits here"),
        }
    }

    fn output(s: &mut System, port: u16, v: u8) {
        side(s, &mut Trace::default()).io_write(port, v);
    }

    #[test]
    fn four_windows_with_a_bank_each() {
        let mut s = system(128, &[]);
        let at = [0x7FFF, 0x8000, 0xBFFF, 0xC000, 0xDFFF, 0xE000, 0xEFFF, 0xF000, 0xF7FF];
        assert_eq!(at.map(|a| s.z80_peek(a)), [15, 16, 23, 24, 27, 28, 29, 30, 30], "in order at power-on");
        // the bank is the port's high byte
        for (port, bank) in [(0x08, 41), (0x09, 9), (0x0A, 10), (0x0B, 7)] {
            input(&mut s, (bank as u16) << 8 | port);
        }
        assert_eq!(at.map(|a| s.z80_peek(a)), [15, 56, 63, 40, 43, 18, 19, 41, 41]);
        // a bank past the ROM is one inside it
        input(&mut s, 0x0B | 9 << 8);
        assert_eq!(s.z80_peek(0x8000), 8);
        // the RAM is the RAM, the ROM takes no writes
        let mut t = Trace::default();
        side(&mut s, &mut t).write(0xF800, 0x12);
        side(&mut s, &mut t).write(0xFFFF, 0x34);
        side(&mut s, &mut t).write(0xF7FF, 0x56);
        assert_eq!([0xF7FF, 0xF800, 0xFFFF].map(|a| s.z80_peek(a)), [41, 0x12, 0x34]);
    }

    #[test]
    fn ports_are_bits_3_and_2() {
        let mut s = system(64, &[]);
        s.send_command(0x42, &mut Trace::default(), 0);
        assert!(s.z80.pending);
        assert_eq!(input(&mut s, 0xFF00), 0x42);
        assert!(!s.z80.pending, "read: the NMI's request ends");
        output(&mut s, 0x00, 9);
        assert_eq!(input(&mut s, 0), 0, "a write clears it, whatever is written");
        output(&mut s, 0x0C, 0x99);
        assert_eq!((s.z80.reply, s.happened.reply), (0x99, Some(0x99)));
        // the YM2610's four: the SSG's register 0 reads back at $05
        output(&mut s, 0x04, 0);
        output(&mut s, 0x05, 0x5A);
        assert_eq!((input(&mut s, 0x05), input(&mut s, 0x07)), (0x5A, 0));
        for (port, on) in [(0x08, true), (0x18, false), (0x0B, true), (0x1B, false)] {
            output(&mut s, port, 0);
            assert_eq!(s.z80.nmi_on, on, "port {port:02X}");
        }
    }

    /// Runs until `done`, and gives the ticks it took.
    fn until(s: &mut System, done: impl Fn(&System) -> bool) -> u64 {
        for cycle in 0..100_000 {
            if done(s) {
                return cycle;
            }
            s.happened = Default::default();
            s.z80_tick(&mut Trace::default(), cycle);
        }
        panic!("never");
    }

    #[test]
    fn a_command_waits_for_the_nmi_and_is_answered() {
        // LD SP,0; XOR A; LD (nn),A...: the NMI off at first; $66 reads the command and replies with it + 1
        let mut code = vec![0x31, 0, 0, 0xD3, 0x18, 0x3A, 0, 0xF8, 0xB7, 0x28, 0xFA, 0xD3, 0x08, 0x18, 0xFE];
        code.resize(0x66, 0);
        code.extend([0xDB, 0x00, 0x3C, 0xD3, 0x0C, 0xED, 0x45]);
        let mut s = system(64, &code);
        s.z80.reset();
        s.send_command(0x20, &mut Trace::default(), 0);
        for c in 0..3000 {
            s.z80_tick(&mut Trace::default(), c);
        }
        assert_eq!((s.z80.reply, s.z80.pending), (0, true), "the NMI is off");
        // the program sees $F800 change and turns the NMI on
        s.z80.ram.write8(0, 1);
        until(&mut s, |s| s.z80.reply == 0x21);
        assert!(!s.z80.pending);
        // now a command comes at once: at most the JR's 12 T-states, the NMI's 11, then IN A,(n), INC A and
        // the OUT's: 11, 4 and 11
        until(&mut s, |s| s.z80.core.instr_pc() == 13);
        s.send_command(0x30, &mut Trace::default(), 0);
        let took = until(&mut s, |s| s.z80.reply == 0x31);
        assert!((3 * 36..=3 * 50).contains(&took), "{took} ticks");
    }

    #[test]
    fn a_timers_flag_is_the_int_line() {
        let mut s = system(64, &[]);
        assert!(!side(&mut s, &mut Trace::default()).int());
        for (reg, v) in [(0x24, 0xFF), (0x25, 3), (0x27, 5)] {
            output(&mut s, 4, reg);
            output(&mut s, 5, v);
        }
        for c in 0..500 {
            s.ym.tick(&[], &[], &mut Trace::default(), c);
        }
        assert!(side(&mut s, &mut Trace::default()).int());
        assert_eq!(input(&mut s, 4) & 3, 1);
    }

    #[test]
    fn the_mvs_starts_on_its_boards_rom() {
        let mut s = system(64, &[0x11]);
        s.opts.model = Model::Mvs;
        s.board.sm1 = vec![0x22; 0x10000].into();
        assert_eq!(s.z80_peek(0), 0x22);
        s.latch.write(0x3A_001B);
        assert_eq!(s.z80_peek(0), 0x11);
    }
}
