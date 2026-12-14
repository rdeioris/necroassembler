//! The Z80's bus on the Mega Drive: what the Z80 core (`crate::z80`) sees through `Z80Bus`.
//!
//! | Addresses     | What answers                                                              |
//! |---------------|---------------------------------------------------------------------------|
//! | $0000-$1FFF   | the Z80's 8 KB of RAM, mirrored at $2000-$3FFF                             |
//! | $4000-$5FFF   | the YM2612: four registers repeating ($4000 address 0, $4001 data 0, $4002 address 1, $4003 data 1); reads give the status |
//! | $6000-$60FF   | the bank register: a write shifts its bit 0 in; reads $FF                 |
//! | $7F00-$7F1F   | the VDP's ports as the 68000 sees them at $C00000-$C0001F, the PSG at $7F11 |
//! | $8000-$FFFF   | the bank window: the 68000's bus at bank × $8000 + (address − $8000)      |
//!
//! Anything else reads $FF and is an `unmapped` access, as is any I/O port (nothing is wired to
//! the Z80's IORQ on the Mega Drive). A byte at a VDP port is taken as a 68000 byte access there
//! (a write lands on both halves of the word); the data port holds the Z80 as it holds the 68000
//! (a write while the FIFO is full, a read until its word is there).
//!
//! An access through the bank window waits (`Access::Wait`) until the 68000 is between bus cycles
//! and no DMA holds its bus, then takes the bus, waits `timing::Z80_BANK_WAIT` more T-states and
//! makes the access: a byte read or write on the 68000's bus, as the 68000's own decoding answers
//! it (ROM, work RAM, I/O, the VDP). The Z80's own space through the window ($A00000-$A0FFFF) is an
//! `unmapped` stop: a console locks up there. The window access is not a 68000 bus cycle: it
//! doesn't touch the 68000's open bus or its read and write watchpoints; the `z80bank` breakpoint
//! sees it (`happened.z80_bank`).
//!
//! The VDP's ports at $7F00-$7F1F are on the 68000's bus too: an access there takes the bus the
//! same way, with the same wait and the same 68000 stall (`Z80::vdp_port` tells the two apart for
//! the lanes and the state), but the `z80bank` breakpoint doesn't see it. A write to the PSG
//! ($7F10-$7F17) is the exception: it lands at once, with no wait on either side. ESTIMATE: the
//! Z80's side follows BlastEm 1.0's timing (tests/vm/genesis/ym_timers.s; MAME 0.276 charges no
//! Z80 access to the 68000's bus anything, so it can't tell), the 68000's is assumed
//! (`timing::Z80_BANK_WAIT`).

use super::bus::System;
use super::m68k::bus::Kind;
use super::z80::BankAccess;
use crate::z80::{Access, Z80Bus};
use crate::{Lane, Trace};

/// The Z80's side of the system for one T-state.
pub struct Z80Side<'a> {
    pub sys: &'a mut System,
    /// The 68000 is between bus cycles and no DMA holds its bus: a bank window access may take it.
    pub m68k_free: bool,
    pub trace: &'a mut Trace,
    pub cycle: u64,
}

impl Z80Side<'_> {
    fn unmapped(&mut self, what: &str, addr: u16, why: &str) {
        self.sys.happened.unmapped = Some(format!("Z80 {what} at ${addr:04X}: {why}"));
    }

    /// A byte access on the 68000's bus at `a` (24 bits): a write of `v`, or a read.
    fn m68k_byte(&mut self, a: u32, v: Option<u8>) -> Access {
        if (0xC0_0000..=0xC0_0003).contains(&a) {
            let ready = match v {
                Some(_) => self.sys.vdp.data_port_ready(),
                None => self.sys.vdp.data_read_ready(),
            };
            if !ready {
                return Access::Wait;
            }
        }
        match v {
            Some(v) => {
                self.sys.write(a, true, v as u16, self.trace, self.cycle);
                Access::Ready(0)
            }
            None => {
                let word = self.sys.read_word(Kind::Read, a, self.trace, self.cycle);
                Access::Ready(if a & 1 == 0 { (word >> 8) as u8 } else { word as u8 })
            }
        }
    }

    /// Takes the 68000's bus for an access through the bank window or to the VDP's ports
    /// (`vdp_port`): `Some(Access::Wait)` while waiting for the 68000 to end its bus cycle or
    /// through the wait states once the bus is taken, `None` when the access may be made.
    fn take_68k_bus(&mut self, vdp_port: bool) -> Option<Access> {
        use BankAccess::*;
        let z = &mut self.sys.z80;
        if matches!(z.bank_access, Idle | Waiting) {
            z.vdp_port = vdp_port;
            if !self.m68k_free {
                z.bank_access = Waiting;
                return Some(Access::Wait);
            }
            z.take_68k_bus();
        }
        if let Holding(left @ 1..) = z.bank_access {
            z.bank_access = Holding(left - 1);
            return Some(Access::Wait);
        }
        None
    }

    /// The VDP's ports at $7F00-$7F1F. They are on the 68000's bus: an access takes it as the
    /// bank window does (BlastEm 1.0 times the two alike: tests/vm/genesis/z80_bank.s).
    fn vdp(&mut self, addr: u16, v: Option<u8>) -> Access {
        if let Some(wait) = self.take_68k_bus(true) {
            return wait;
        }
        let r = self.m68k_byte(0xC0_0000 | (addr as u32 & 0x1F), v);
        if let Access::Ready(_) = r {
            self.sys.z80.bank_access = BankAccess::Idle;
        }
        r
    }

    /// The bank window at $8000-$FFFF.
    fn window(&mut self, addr: u16, v: Option<u8>) -> Access {
        if let Some(wait) = self.take_68k_bus(false) {
            return wait;
        }
        let a = self.sys.z80.bank_address() | (addr as u32 & 0x7FFF);
        let what = if v.is_some() { "write" } else { "read" };
        let had = self.sys.happened.unmapped.is_some();
        let r = if (0xA0_0000..=0xA0_FFFF).contains(&a) {
            self.unmapped(
                what,
                addr,
                &format!("the Z80's own space through its bank window ({a:06X}): a real console locks up"),
            );
            Access::Ready(0xFF)
        } else {
            self.m68k_byte(a, v)
        };
        if let Access::Ready(_) = r {
            self.sys.z80.bank_access = BankAccess::Idle;
            self.sys.happened.z80_bank = Some((addr, a, v.is_some()));
            // the 68000's decoding said nothing answers: say it came through the window
            if !had {
                if let Some(why) = self.sys.happened.unmapped.take() {
                    self.sys.happened.unmapped = Some(if why.starts_with("Z80") {
                        why
                    } else {
                        format!("Z80 {what} at ${addr:04X} through the bank window: {why}")
                    });
                }
            }
        }
        r
    }
}

impl Z80Bus for Z80Side<'_> {
    fn read(&mut self, addr: u16) -> Access {
        match addr {
            0x0000..=0x3FFF => Access::Ready(self.sys.z80.ram.read8(addr as usize & 0x1FFF)),
            0x4000..=0x5FFF => Access::Ready(self.sys.sound.ym_status()),
            0x6000..=0x60FF => Access::Ready(0xFF),
            0x7F00..=0x7F1F => self.vdp(addr, None),
            0x8000..=0xFFFF => self.window(addr, None),
            _ => {
                self.unmapped("read", addr, "nothing answers there (reads $FF)");
                Access::Ready(0xFF)
            }
        }
    }

    fn write(&mut self, addr: u16, v: u8) -> Access {
        match addr {
            0x0000..=0x3FFF => {
                self.sys.z80.ram.write8(addr as usize & 0x1FFF, v);
                Access::Ready(0)
            }
            0x4000..=0x5FFF => {
                self.sys.sound.ym_write((addr & 3) as u8, v, self.trace, self.cycle);
                Access::Ready(0)
            }
            0x6000..=0x60FF => {
                self.sys.z80.write_bank(v);
                let bank = self.sys.z80.bank_address();
                self.trace.point(Lane::Z80, self.cycle, "z80", || format!("bank {bank:X}h"));
                Access::Ready(0)
            }
            // the PSG: written at once, without the 68000's bus (see the module doc)
            0x7F10..=0x7F17 => self.m68k_byte(0xC0_0000 | (addr as u32 & 0x1F), Some(v)),
            0x7F00..=0x7F1F => self.vdp(addr, Some(v)),
            0x8000..=0xFFFF => self.window(addr, Some(v)),
            _ => {
                self.unmapped("write", addr, "nothing answers there");
                Access::Ready(0)
            }
        }
    }

    fn io_read(&mut self, port: u16) -> Access {
        self.unmapped("I/O read", port, "no I/O port is wired on the Mega Drive (reads $FF)");
        Access::Ready(0xFF)
    }

    fn io_write(&mut self, port: u16, _v: u8) -> Access {
        self.unmapped("I/O write", port, "no I/O port is wired on the Mega Drive");
        Access::Ready(0)
    }

    fn int(&self) -> bool {
        self.sys.vdp.z80_int()
    }

    /// The Mega Drive doesn't wire the Z80's NMI.
    fn nmi(&self) -> bool {
        false
    }

    fn busreq(&self) -> bool {
        self.sys.z80.busreq
    }

    fn peek(&self, addr: u16) -> u8 {
        self.sys.z80_peek(addr)
    }
}

#[cfg(test)]
mod tests {
    use crate::genesis::m68k::{Z80_BANK, Z80_VDP_PORT};
    use crate::genesis::timing::{CPU_PER_FRAME, M68K_BANK_STALL, VINT_LINE, Z80_BANK_WAIT};
    use crate::genesis::z80::BankAccess;
    use crate::genesis::{Breakpoint, Genesis};
    use crate::z80::{Program, Wait};
    use crate::{Lane, Machine, Reader, Stop, Trace, Writer};

    /// Vectors SSP FFFE00h, PC 200h; at 200h `m68k` (`bra.s *` if empty); ROM 100h holds 5Ah. The
    /// Z80 has `z80` at 0 in its RAM and is out of reset; TMSS is unlocked.
    fn machine(m68k: &[u8], z80: &[u8]) -> Genesis {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x100] = 0x5A;
        let code: &[u8] = if m68k.is_empty() { &[0x60, 0xFE] } else { m68k };
        rom[0x200..0x200 + code.len()].copy_from_slice(code);
        let mut g = Genesis::new(&rom).unwrap();
        g.sys.z80.ram.write_slice(0, z80);
        g.sys.z80.write_reset(0x0100);
        g.sys.io.tmss_unlocked = true;
        g
    }

    /// Runs until a stop, at most `max` clocks.
    fn run_to_stop(g: &mut Genesis, t: &mut Trace, max: u64) -> Option<Stop> {
        for _ in 0..max {
            g.tick(t);
            if let Some(s) = g.take_stop() {
                return Some(s);
            }
        }
        None
    }

    /// The 68000's counting loop: addq.l #1,d0 ; move.l d0,$FF0000 ; mulu d0,d1 ; bra.s back.
    const COUNTING: [u8; 12] = [0x52, 0x80, 0x23, 0xC0, 0x00, 0xFF, 0x00, 0x00, 0xC2, 0xC0, 0x60, 0xF4];

    /// The Z80 reads ROM 100h through the bank window (bank 0) and keeps it at 1000h, forever:
    /// LD A,($8100) ; LD ($1000),A ; JR 0
    const BANK_READ: [u8; 8] = [0x3A, 0x00, 0x81, 0x32, 0x00, 0x10, 0x18, 0xF8];

    #[test]
    fn the_z80_runs_7_t_states_every_15_clocks() {
        // NOPs everywhere: 4 T-states each
        let mut g = machine(&[], &[]);
        let mut t = Trace::default();
        for _ in 0..15_000 {
            g.tick(&mut t);
        }
        assert_eq!(g.sys.z80.core.pc, 7_000 / 4);
        assert_eq!(g.sys.z80.core.r, (7_000 / 4 % 128) as u8, "one refresh a NOP");
        assert_eq!(g.sys.z80.mclk, 0);
    }

    #[test]
    fn a_bank_window_read_gets_the_68000s_byte_and_stalls_the_68000() {
        let mut g = machine(&COUNTING, &BANK_READ);
        let mut t = Trace::on();
        for _ in 0..20_000 {
            g.tick(&mut t);
            assert!(g.take_stop().is_none());
        }
        assert_eq!(g.sys.z80.ram.read8(0x1000), 0x5A, "ROM 000100h through the window");
        let stalls: Vec<u64> =
            t.runs.iter().filter(|r| r.lane == Lane::Wait && r.text == Z80_BANK).map(|r| r.to - r.from + 1).collect();
        assert!(!stalls.is_empty(), "the 68000 lost clocks to the Z80");
        assert!(stalls.iter().all(|&n| n <= M68K_BANK_STALL as u64), "{stalls:?}");
        let z80: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Z80).map(|r| r.text.as_str()).collect();
        assert!(z80.contains(&"$0000 LD A,($8100)"), "{z80:?}");
        assert!(z80.contains(&"$0003 LD ($1000),A"), "{z80:?}");
        assert!(z80.contains(&"bank window: holding the 68000's bus"), "{z80:?}");
        // the 68000 counts less than with the Z80 in reset
        let mut alone = machine(&COUNTING, &BANK_READ);
        alone.sys.z80.write_reset(0);
        for _ in 0..20_000 {
            alone.tick(&mut Trace::default());
        }
        assert!(g.cpu.d[0] < alone.cpu.d[0], "{} vs {}", g.cpu.d[0], alone.cpu.d[0]);
    }

    #[test]
    fn a_bank_window_access_waits_for_the_68000s_bus_cycle_then_its_wait_states() {
        let mut g = machine(&COUNTING, &BANK_READ);
        let mut t = Trace::default();
        // the Z80's T-states spent on the first access: waiting for the 68000, holding its bus
        let (mut waiting, mut holding) = (0, 0);
        while g.sys.z80.ram.read8(0x1000) != 0x5A {
            let t_state = g.sys.z80.mclk + 7 >= 15;
            let in_cycle = !g.cpu.bus_granted();
            g.tick(&mut t);
            if t_state && g.sys.z80.core.wait == Some(Wait::Bus) {
                match g.sys.z80.bank_access {
                    BankAccess::Waiting => {
                        waiting += 1;
                        assert!(in_cycle, "the 68000 is in a bus cycle");
                    }
                    BankAccess::Holding(_) => holding += 1,
                    BankAccess::Idle => panic!("a wait with no bank access"),
                }
            }
            if matches!(g.sys.z80.bank_access, BankAccess::Holding(_)) {
                assert!(g.cpu.current.is_none() || g.cpu.waiting == Some(Z80_BANK), "the 68000 keeps off its bus");
            }
            assert!(g.cycle() < 1000);
        }
        assert_eq!(holding, Z80_BANK_WAIT as u32, "the wait states once it holds the bus");
        assert!(waiting <= 4, "at most a 68000 bus cycle: {waiting}");
    }

    #[test]
    fn a_vdp_port_access_takes_the_68000s_bus_as_the_bank_window_does() {
        // LD A,($7F08) ; LD ($1000),A ; JR 0: the V counter, forever
        let vdp_read = [0x3A, 0x08, 0x7F, 0x32, 0x00, 0x10, 0x18, 0xF8];
        let mut g = machine(&COUNTING, &vdp_read);
        let mut t = Trace::on();
        let (mut waiting, mut holding, mut first) = (0, 0, true);
        for _ in 0..20_000 {
            let t_state = g.sys.z80.mclk + 7 >= 15;
            let in_cycle = !g.cpu.bus_granted();
            g.tick(&mut t);
            assert!(g.take_stop().is_none());
            if first && t_state && g.sys.z80.core.wait == Some(Wait::Bus) {
                match g.sys.z80.bank_access {
                    BankAccess::Waiting => {
                        waiting += 1;
                        assert!(in_cycle, "the 68000 is in a bus cycle");
                    }
                    BankAccess::Holding(_) => holding += 1,
                    BankAccess::Idle => panic!("a wait with no access in progress"),
                }
            }
            first &= g.sys.z80.core.instr_pc() == 0;
            if matches!(g.sys.z80.bank_access, BankAccess::Holding(_)) {
                assert!(g.sys.z80.vdp_port);
                assert!(g.cpu.current.is_none() || g.cpu.waiting == Some(Z80_BANK), "the 68000 keeps off its bus");
            }
        }
        assert_eq!(holding, Z80_BANK_WAIT as u32, "the wait states once it holds the bus");
        assert!(waiting <= 4, "at most a 68000 bus cycle: {waiting}");
        let z80: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Z80).map(|r| r.text.as_str()).collect();
        assert!(z80.contains(&"VDP port: holding the 68000's bus"), "{z80:?}");
        assert!(!z80.iter().any(|r| r.starts_with("bank window")), "{z80:?}");
        let wait: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Wait).map(|r| r.text.as_str()).collect();
        assert!(wait.contains(&Z80_VDP_PORT), "the 68000 lost clocks to the Z80: {wait:?}");
        assert!(!wait.contains(&Z80_BANK), "{wait:?}");
        assert!(g.sys.happened.z80_bank.is_none(), "not a bank window access");
        let mut alone = machine(&COUNTING, &vdp_read);
        alone.sys.z80.write_reset(0);
        for _ in 0..20_000 {
            alone.tick(&mut Trace::default());
        }
        assert!(g.cpu.d[0] < alone.cpu.d[0], "{} vs {}", g.cpu.d[0], alone.cpu.d[0]);
    }

    #[test]
    fn a_bank_window_write_reaches_work_ram() {
        // LD A,$A5 ; LD ($8010),A ; HALT, with the window on FF0000h (bank 1FEh)
        let mut g = machine(&[], &[0x3E, 0xA5, 0x32, 0x10, 0x80, 0x76]);
        g.sys.z80.bank = 0x1FE;
        g.breakpoints.push(Breakpoint::Z80Bank(None));
        let mut t = Trace::default();
        let stop = run_to_stop(&mut g, &mut t, 2000);
        assert_eq!(stop, Some(Stop::Breakpoint("Z80 bank window write at $8010: 68000 address FF0010".into())));
        assert_eq!(g.sys.ram.read8(0x10), 0xA5);
        assert_eq!(g.sys.happened.write, None, "not a 68000 bus cycle");
    }

    #[test]
    fn z80bank_with_a_range_stops_only_inside_it() {
        let mut g = machine(&[], &BANK_READ);
        g.breakpoints.push(Breakpoint::parse("z80bank:FF0000-FFFFFF").unwrap());
        let mut t = Trace::default();
        assert_eq!(run_to_stop(&mut g, &mut t, 3000), None, "ROM is outside");
        g.breakpoints.push(Breakpoint::parse("z80bank:000100-000100").unwrap());
        assert_eq!(
            run_to_stop(&mut g, &mut t, 3000),
            Some(Stop::Breakpoint("Z80 bank window read at $8100: 68000 address 000100".into()))
        );
    }

    /// LD SP,1F00h ; IM 1 ; loop: EI ; HALT ; LD C,20h ; delay: DEC C ; JR NZ,delay ; JR loop; at
    /// 38h: INC B ; RET. Interrupts stay disabled until the delay has outlasted the INT line, which
    /// would take the handler again and again.
    fn int_program() -> Vec<u8> {
        let mut p = vec![0u8; 0x40];
        let code = [0x31, 0x00, 0x1F, 0xED, 0x56, 0xFB, 0x76, 0x0E, 0x20, 0x0D, 0x20, 0xFD, 0x18, 0xF7];
        p[..code.len()].copy_from_slice(&code);
        p[0x38..0x3A].copy_from_slice(&[0x04, 0xC9]);
        p
    }

    #[test]
    fn z80int_and_z80pc_stop_at_the_vertical_blank() {
        let mut g = machine(&[], &int_program());
        g.breakpoints.push(Breakpoint::parse("z80int").unwrap());
        let mut t = Trace::on();
        let stop = run_to_stop(&mut g, &mut t, CPU_PER_FRAME + 1000);
        assert_eq!(stop, Some(Stop::Breakpoint("Z80 interrupt taken: handler at $0038".into())));
        assert_eq!(g.sys.vdp.line, VINT_LINE[0], "at the start of vertical blank");
        assert!(g.sys.vdp.z80_int());
        assert_eq!((g.sys.z80.core.pc, g.sys.z80.core.iff1), (0x38, false));
        let ints: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Z80).map(|p| p.text.as_str()).collect();
        assert_eq!(ints, ["interrupt taken: mode 1 interrupt, handler at $0038"]);
        let z80: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Z80).map(|r| r.text.as_str()).collect();
        assert!(z80.contains(&"$0006 HALT (halted, waiting for an interrupt)"), "{z80:?}");
        assert!(z80.contains(&"mode 1 interrupt"), "{z80:?}");
        g.breakpoints = vec![Breakpoint::parse("z80pc:0039").unwrap()];
        let stop = run_to_stop(&mut g, &mut t, 100);
        assert_eq!(stop, Some(Stop::Breakpoint("Z80 breakpoint at $0039".into())));
        assert_eq!((g.sys.z80.core.bc >> 8) as u8, 0x00, "INC B ran once: B was FFh");
        // one interrupt a frame
        g.breakpoints.clear();
        for _ in 0..2 * CPU_PER_FRAME {
            g.tick(&mut t);
        }
        assert_eq!((g.sys.z80.core.bc >> 8) as u8, 0x02);
    }

    #[test]
    fn a_z80_with_interrupts_disabled_misses_the_int() {
        // DI before the HALT: no interrupt is taken, the HALT never ends
        let mut p = int_program();
        p[5] = 0xF3; // DI instead of EI
        let mut g = machine(&[], &p);
        g.breakpoints.push(Breakpoint::Z80Int);
        let mut t = Trace::default();
        assert_eq!(run_to_stop(&mut g, &mut t, CPU_PER_FRAME + 1000), None);
    }

    #[test]
    fn z80step_stops_at_the_next_instruction_once() {
        let mut g = machine(&[], &BANK_READ);
        let mut t = Trace::default();
        for _ in 0..123 {
            g.tick(&mut t);
        }
        g.breakpoints.push(Breakpoint::parse("z80step").unwrap());
        let Some(Stop::Breakpoint(why)) = run_to_stop(&mut g, &mut t, 100) else { panic!("no stop") };
        let pc = g.sys.happened.z80_pc.expect("an instruction retired");
        assert_eq!(why, format!("Z80 step: the instruction at ${pc:04X} retired"));
        assert!(!g.breakpoints.contains(&Breakpoint::Z80Step), "one-shot: removed");
        assert_eq!(run_to_stop(&mut g, &mut t, 1000), None);
    }

    #[test]
    fn an_unmapped_z80_access_stops() {
        // LD A,($7000)
        let mut g = machine(&[], &[0x3A, 0x00, 0x70]);
        let mut t = Trace::default();
        let Some(Stop::Breakpoint(why)) = run_to_stop(&mut g, &mut t, 100) else { panic!("no stop") };
        assert_eq!(why, "Z80 read at $7000: nothing answers there (reads $FF)");
        // its own space through the window: LD A,($8000) with bank A00000h >> 15 = 140h
        let mut g = machine(&[], &[0x3A, 0x00, 0x80]);
        g.sys.z80.bank = 0x140;
        let Some(Stop::Breakpoint(why)) = run_to_stop(&mut g, &mut t, 100) else { panic!("no stop") };
        assert!(why.contains("$8000") && why.contains("locks up"), "{why}");
        // OUT ($00),A
        let mut g = machine(&[], &[0xD3, 0x00]);
        let Some(Stop::Breakpoint(why)) = run_to_stop(&mut g, &mut t, 100) else { panic!("no stop") };
        assert!(why.starts_with("Z80 I/O write at $"), "{why}");
    }

    #[test]
    fn the_z80_reads_the_yms_status_busy_and_timer_a_ticked_by_the_machine() {
        // timer A = 3FFh: $24 = FFh (then LD A,($4000) ; LD ($1000),A keeps the status), $25 = 3;
        // $27 = 05h loads and enables it; then the status is polled at $4000
        // until timer A's flag is up, and HALT
        #[rustfmt::skip]
        let z80 = [
            0x3E, 0x24, 0x32, 0x00, 0x40, 0x3E, 0xFF, 0x32, 0x01, 0x40,
            0x3A, 0x00, 0x40, 0x32, 0x00, 0x10,
            0x3E, 0x25, 0x32, 0x00, 0x40, 0x3E, 0x03, 0x32, 0x01, 0x40,
            0x3E, 0x27, 0x32, 0x00, 0x40, 0x3E, 0x05, 0x32, 0x01, 0x40,
            0x3A, 0x00, 0x40, 0xE6, 0x01, 0x28, 0xF9, 0x76,
        ];
        let mut g = machine(&[], &z80);
        let mut t = Trace::default();
        let (mut loaded, mut flagged) = (None, None);
        for _ in 0..2000 {
            g.tick(&mut t);
            if loaded.is_none() && g.sys.sound.ym.regs[0][0x27] == 0x05 {
                loaded = Some(g.cycle());
            }
            if flagged.is_none() && g.sys.sound.ym_status() & 1 != 0 {
                flagged = Some(g.cycle());
                assert_eq!(g.sys.sound.ym.slot, 0, "at a sample's end");
            }
            if g.sys.z80.core.program() == Program::Halted {
                break;
            }
        }
        assert_eq!(g.sys.z80.core.program(), Program::Halted, "the poll saw timer A's flag");
        assert_eq!(g.sys.z80.ram.read8(0x1000), 0x80, "busy just after a data write");
        assert_eq!(g.sys.sound.ym_status() & 3, 1);
        // the flag came within a sample of the load: the machine ticks the YM2612
        let took = flagged.unwrap() - loaded.unwrap();
        assert!((1..=144).contains(&took), "{took}");
    }

    #[test]
    fn a_psg_write_is_taken_not_to_wait_for_the_68000s_bus() {
        // LD A,$9F ; LD ($7F11),A ; JR 0: the PSG written forever, the 68000 busy on its bus. An
        // ESTIMATE: the Z80's side as BlastEm 1.0 times it (tests/vm/genesis/ym_timers.s), the
        // 68000's assumed, not measured (timing::Z80_BANK_WAIT)
        let psg_write = [0x3E, 0x9F, 0x32, 0x11, 0x7F, 0x18, 0xF9];
        let mut g = machine(&COUNTING, &psg_write);
        let mut t = Trace::on();
        for _ in 0..20_000 {
            g.tick(&mut t);
            assert!(g.take_stop().is_none());
            assert_ne!(g.sys.z80.core.wait, Some(Wait::Bus), "the Z80 never waits for the bus");
            assert_eq!(g.sys.z80.bank_access, BankAccess::Idle);
        }
        let wait: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::Wait).map(|r| r.text.as_str()).collect();
        assert!(!wait.contains(&Z80_VDP_PORT), "the 68000 lost nothing: {wait:?}");
        assert!(t.points.iter().any(|p| p.lane == Lane::Psg), "the writes still land");
    }

    #[test]
    fn the_z80s_psg_writes_show_on_the_psg_lane() {
        // LD A,$9F ; LD ($7F11),A ; LD A,$8C ; LD ($7F11),A ; LD A,$1A ; LD ($7F11),A ; HALT
        let z80 = [0x3E, 0x9F, 0x32, 0x11, 0x7F, 0x3E, 0x8C, 0x32, 0x11, 0x7F, 0x3E, 0x1A, 0x32, 0x11, 0x7F, 0x76];
        let mut g = machine(&[], &z80);
        let mut t = Trace::on();
        assert_eq!(run_to_stop(&mut g, &mut t, 500), None);
        let psg: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Psg).map(|p| p.text.as_str()).collect();
        assert_eq!(psg, ["volume 0 15", "tone 0 period 1ACh"]);
        assert_eq!(g.sys.sound.psg[0], 0x1AC);
    }

    #[test]
    fn the_z80_stops_for_busreq_between_machine_cycles_and_only_then_grants() {
        // EX (SP),HL (internal cycles in the middle) ; INC (HL) ; JR 0
        let z80 = [0xE3, 0x34, 0x18, 0xFC];
        let mut ticks_to_grant = vec![];
        for start in 0..40 {
            let mut g = machine(&[], &z80);
            let mut t = Trace::default();
            for _ in 0..1000 + start {
                g.tick(&mut t);
            }
            g.sys.z80.write_busreq(0x0100);
            let mut n = 0;
            loop {
                assert_eq!(g.sys.z80.read_busreq() & 0x0100, 0x0100, "not granted before the Z80 stops");
                g.tick(&mut t);
                n += 1;
                if g.sys.z80.granted {
                    break;
                }
                assert_ne!(g.sys.z80.core.wait, Some(Wait::BusReq));
                assert!(n < 100);
            }
            assert_eq!(g.sys.z80.read_busreq() & 0x0100, 0, "granted");
            assert_eq!(g.sys.z80.core.wait, Some(Wait::BusReq), "stopped before a bus cycle");
            ticks_to_grant.push(n);
            let core = g.sys.z80.core.clone();
            let ram = g.sys.z80.ram.bytes().to_vec();
            for _ in 0..500 {
                g.tick(&mut t);
            }
            assert_eq!(g.sys.z80.core, core, "stopped");
            assert_eq!(g.sys.z80.ram.bytes(), &ram[..]);
            g.sys.z80.write_busreq(0);
            for _ in 0..100 {
                g.tick(&mut t);
            }
            assert_ne!(g.sys.z80.core, core, "running again");
        }
        ticks_to_grant.sort();
        assert!(ticks_to_grant[0] < *ticks_to_grant.last().unwrap(), "the grant follows the Z80: {ticks_to_grant:?}");
    }

    #[test]
    fn a_snapshot_in_the_middle_of_a_z80_instruction_replays_the_same_z80_trace() {
        let mut z80 = int_program();
        // the loop reads the window too: loop: EI ; LD A,($8100) ; HALT ; LD C,20h ; delay: DEC C ;
        // JR NZ,delay ; JR loop
        z80[5..17].copy_from_slice(&[0xFB, 0x3A, 0x00, 0x81, 0x76, 0x0E, 0x20, 0x0D, 0x20, 0xFD, 0x18, 0xF4]);
        let mut a = machine(&COUNTING, &z80);
        let mut t = Trace::default();
        // in a bank window access, its wait states running
        while !matches!(a.sys.z80.bank_access, BankAccess::Holding(1..)) {
            a.tick(&mut t);
            assert!(a.cycle() < CPU_PER_FRAME);
        }
        assert!(matches!(a.sys.z80.core.program(), Program::Instr(..)));
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = machine(&COUNTING, &[]);
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), b.state_hash());
        let (mut ta, mut tb) = (Trace::on(), Trace::on());
        for _ in 0..2 * CPU_PER_FRAME {
            a.tick(&mut ta);
            b.tick(&mut tb);
        }
        assert_eq!(a.state_hash(), b.state_hash());
        let log = |t: &Trace| -> Vec<(u64, u64, String)> {
            t.runs
                .iter()
                .filter(|r| matches!(r.lane, Lane::Z80 | Lane::Wait))
                .map(|r| (r.from, r.to, r.text.clone()))
                .collect()
        };
        let points = |t: &Trace| -> Vec<(u64, String)> {
            t.points.iter().filter(|p| p.lane == Lane::Z80).map(|p| (p.cycle, p.text.clone())).collect()
        };
        assert!(log(&ta).iter().any(|(_, _, s)| s == "$0006 LD A,($8100)"), "{:?}", log(&ta));
        assert_eq!(points(&ta).len(), 2, "two interrupts: {:?}", points(&ta));
        assert_eq!(log(&ta), log(&tb));
        assert_eq!(points(&ta), points(&tb));
    }

    #[test]
    fn a_snapshot_in_the_middle_of_a_vdp_port_access_replays_the_same_lanes() {
        // LD A,($7F08) ; LD ($1000),A ; JR 0: the V counter, forever
        let vdp_read = [0x3A, 0x08, 0x7F, 0x32, 0x00, 0x10, 0x18, 0xF8];
        let mut a = machine(&COUNTING, &vdp_read);
        let mut t = Trace::default();
        // in a VDP port access, its wait states running, a few accesses in
        while !(a.sys.z80.vdp_port && matches!(a.sys.z80.bank_access, BankAccess::Holding(1..)) && a.cycle() > 500) {
            a.tick(&mut t);
            assert!(a.cycle() < CPU_PER_FRAME);
        }
        let busowner = |g: &Genesis| {
            let s = g.state_json(&|_| None);
            let at = s.find("\"busowner\":").unwrap();
            s[at..at + 30].to_string()
        };
        assert!(busowner(&a).starts_with("\"busowner\":\"Z80 VDP port\""), "{}", busowner(&a));
        let mut w = Writer::new();
        a.save(&mut w);
        let mut b = machine(&COUNTING, &[]);
        let mut r = Reader::new(&w.buf);
        b.restore(&mut r);
        assert!(r.done());
        for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
            mb.write_slice(0, ma.bytes());
        }
        assert!(b.sys.z80.vdp_port, "restored as a VDP port access");
        assert_eq!(busowner(&a), busowner(&b));
        assert_eq!(a.state_hash(), b.state_hash());
        let (mut ta, mut tb) = (Trace::on(), Trace::on());
        for _ in 0..20_000 {
            a.tick(&mut ta);
            b.tick(&mut tb);
        }
        assert_eq!(a.state_hash(), b.state_hash());
        let log = |t: &Trace| -> Vec<(u64, u64, String)> {
            t.runs
                .iter()
                .filter(|r| matches!(r.lane, Lane::Z80 | Lane::Wait))
                .map(|r| (r.from, r.to, r.text.clone()))
                .collect()
        };
        let first = |t: &Trace| t.runs.iter().find(|r| r.lane == Lane::Z80).map(|r| r.text.clone());
        assert_eq!(first(&tb).as_deref(), Some("VDP port: holding the 68000's bus"), "the run it was in");
        assert!(log(&ta).iter().any(|(_, _, s)| s == Z80_VDP_PORT), "{:?}", log(&ta));
        assert_eq!(log(&ta), log(&tb));
    }

    #[test]
    fn the_state_shows_the_z80() {
        let mut g = machine(&[], &int_program());
        let mut t = Trace::default();
        for _ in 0..200 {
            g.tick(&mut t);
        }
        let s = g.state_json(&|_| None);
        let z = &s[s.find("\"z80\":{").unwrap()..];
        assert!(z.contains("\"sp\":\"1F00\""), "{z}");
        assert!(z.contains("\"im\":1,\"iff1\":true,\"iff2\":true"), "{z}");
        assert!(z.contains("\"halted\":true"), "{z}");
        assert!(
            z.contains("\"instr\":{\"pc\":\"0006\",\"text\":\"$0006 HALT (halted, waiting for an interrupt)\"}"),
            "{z}"
        );
        assert!(z.contains("\"next\":{\"pc\":\"0007\",\"text\":\"$0007 LD C,$20\"}"), "{z}");
        assert!(z.contains("\"int\":false,\"wait\":null,\"busreq\":false,\"granted\":false,\"reset\":false"), "{z}");
        assert!(s.contains("\"busowner\":\"68000\""), "{s}");
    }
}
