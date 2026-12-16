//! The Amiga 500 (OCS, PAL, 512 KB of chip RAM) around the 68000 the Mega Drive uses. One
//! timeline cycle is one 68000 clock: a quarter of the 28.375 MHz master clock, half a colour
//! clock. At power-on the overlay maps the ROM at $000000, so the 68000's reset reads its stack
//! and its PC from the ROM; the ROM then clears CIA-A's OVL bit and chip RAM appears there.
//! There is no Kickstart: tests boot the project's stand-in ROM (`tests/emulator/support/amiga_boot.s`).

pub mod agnus;
pub mod breakpoint;
pub mod bus;
pub mod cia;
pub mod custom;
mod debuggable;
pub mod denise;
pub mod hunks;
pub mod input;
pub mod lanes;
pub mod paula;
pub mod state;
pub mod timing;

pub use self::breakpoint::Breakpoint;
pub use self::bus::{Happened, System};
pub use self::lanes::lanes;

use self::agnus::blitter::blit_text;
use self::paula::int::NAMES;
use self::timing::SAMPLE_TICKS;
use crate::m68k::M68k;
use crate::{Component, Lane, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// A chip pointer with its high word (`low` false) or its low word set to `v` (a write to a
/// register pair such as BPL1PTH and BPL1PTL), masked to chip RAM.
pub fn set_half(pt: u32, low: bool, v: u16) -> u32 {
    let pt = if low { pt & 0xFFFF_0000 | v as u32 } else { pt & 0xFFFF | (v as u32) << 16 };
    pt & timing::CHIP_MASK
}

/// The input changes kept for the pad lane between two ticks.
const PAD_NOTES: usize = 16;

pub struct Amiga {
    pub cpu: M68k,
    pub sys: System,
    /// Settings, not machine state: neither saved nor restored.
    pub breakpoints: Vec<Breakpoint>,
    cycle: u64,
    stop: Option<Stop>,
    /// The audio sample the last tick made, if it made one: not saved (`take_sample` takes it
    /// on the tick that made it).
    sample: Option<(i16, i16)>,
    /// Input changes since the last tick, for the pad lane: not saved. At most `PAD_NOTES`: a
    /// host that sends input without ticking keeps only the latest.
    pad_notes: Vec<String>,
    /// The tick the running blit's BLTSIZE was written on, the key of its run on the blitter
    /// lane: not saved (a restore starts the run again).
    blit_from: u64,
}

impl Amiga {
    /// A machine with `rom` (256 or 512 KB) at $F80000, powered on: overlay on, 68000 in reset.
    pub fn new(rom: &[u8]) -> Result<Amiga, String> {
        if rom.len() != 256 * 1024 && rom.len() != 512 * 1024 {
            return Err(format!("the ROM is {} bytes: it must be 256 or 512 KB", rom.len()));
        }
        let mut cpu = M68k::new();
        cpu.reset();
        Ok(Amiga {
            cpu,
            sys: System::new(rom),
            breakpoints: vec![],
            cycle: 0,
            stop: None,
            sample: None,
            pad_notes: vec![],
            blit_from: 0,
        })
    }

    /// A point on the IRQ lane for each Paula source requested or cleared on this tick, and one
    /// when the level on the 68000's IPL lines changes.
    fn int_points(&self, trace: &mut Trace, cycle: u64) {
        let h = &self.sys.happened;
        if !trace.enabled || h.int_set | h.int_cleared == 0 && h.ipl.is_none() {
            return;
        }
        if let Some(level) = h.ipl {
            trace.point(Lane::Irq, cycle, "ipl", || format!("IPL {level}"));
        }
        for (bits, what) in [(h.int_set, "requested"), (h.int_cleared, "cleared")] {
            for name in NAMES.iter().enumerate().filter(|(i, _)| bits >> i & 1 != 0).map(|(_, n)| n) {
                trace.point(Lane::Irq, cycle, "int", || format!("{name} {what}"));
            }
        }
    }

    /// The lanes the 68000's clock may add to: a point on the custom lane for a register written
    /// on this tick (by the 68000 or the copper), and the blit's run, from its BLTSIZE write to
    /// its last D write.
    fn trace_writes(&self, trace: &mut Trace, cycle: u64) {
        let h = &self.sys.happened;
        if let Some(w) = h.custom_write {
            trace.point(Lane::Custom, cycle, "custom", || w.text());
        }
        let b = &self.sys.agnus.blitter;
        if b.busy || h.dma_write.is_some() {
            let size = (b.height & 0x3FF) << 6 | b.width & 63;
            trace.span(Lane::Blitter, cycle, "blit", self.blit_from, || blit_text(b.con0, b.con1, size));
        }
    }

    fn check_breakpoints(&mut self) {
        if self.breakpoints.is_empty() {
            return;
        }
        if let Some(why) = self.breakpoints.iter().find_map(|b| b.hit(self)) {
            self.stop = Some(Stop::Breakpoint(why));
        }
    }
}

impl Machine for Amiga {
    fn cycle(&self) -> u64 {
        self.cycle
    }

    fn tick(&mut self, trace: &mut Trace) {
        if self.cpu.halted.is_some() {
            return;
        }
        let c = self.cycle;
        self.sys.cycle = c;
        self.sys.happened = Happened::default();
        for note in self.pad_notes.drain(..) {
            trace.point(Lane::Pad, c, "input", || note);
        }
        self.sys.chipset(trace);
        self.sample = self.sys.paula.sample_tick();
        if c >= timing::CPU_START {
            self.cpu.tick(&mut self.sys, trace, c);
        }
        self.sys.trace_slot(trace);
        self.int_points(trace, c);
        if self.sys.happened.blit.is_some() {
            self.blit_from = c;
        }
        if trace.enabled {
            self.trace_writes(trace, c);
        }
        // the tick the 68000 halts (a double bus fault) stops the run; later ticks do nothing
        if let Some(why) = &self.cpu.halted {
            self.stop = Some(Stop::Error(why.clone()));
        } else {
            self.check_breakpoints();
        }
        self.cycle += 1;
    }

    fn retired(&self) -> Option<u32> {
        self.cpu.retired
    }

    /// Input 0: the mouse in port 1, input 1: the joystick in port 2 (see `input::Input::apply`).
    fn input(&mut self, port: u32, value: u32) {
        if port <= 1 {
            self.sys.input.apply(port, value);
            if self.pad_notes.len() == PAD_NOTES {
                self.pad_notes.remove(0);
            }
            self.pad_notes.push(input::Input::describe(port, value));
        }
    }

    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.sample.take()
    }

    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / SAMPLE_TICKS) as usize
    }

    fn take_stop(&mut self) -> Option<Stop> {
        self.stop.take()
    }

    fn halted(&self) -> Option<String> {
        self.cpu.halted.clone()
    }

    fn save(&self, w: &mut Writer) {
        w.u64(self.cycle);
        self.cpu.save(w);
        self.sys.save(w);
    }

    fn restore(&mut self, r: &mut Reader) {
        self.pad_notes.clear();
        self.cycle = r.u64();
        self.cpu.restore(r);
        self.sys.restore(r);
        self.stop = None;
        self.sample = None;
        self.blit_from = self.cycle;
    }

    /// Chip RAM, Agnus's slot map, then Denise's frame buffer.
    fn memories(&self) -> Vec<&PagedMem> {
        vec![&self.sys.chip, &self.sys.agnus.slots, &self.sys.denise.frame]
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        vec![&mut self.sys.chip, &mut self.sys.agnus.slots, &mut self.sys.denise.frame]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amiga::agnus::Owner;
    use crate::amiga::timing::SLOT_MAP;
    use crate::mem::be16;
    use crate::{Machine, Trace};

    #[test]
    fn the_rom_boots_through_the_overlay() {
        // SSP 80000h, PC FC0010h: moveq #5,d0 ; bra.s *
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        rom[0x10..0x14].copy_from_slice(&[0x70, 0x05, 0x60, 0xFE]);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..200 {
            m.tick(&mut t);
        }
        assert_eq!(m.cpu.d[0], 5);
        assert_eq!(m.cpu.a[7], 0x0008_0000);
    }

    #[test]
    fn a_rom_of_another_size_is_refused() {
        assert!(Amiga::new(&[0; 1000]).is_err());
    }

    #[test]
    fn a_restored_snapshot_runs_on_identically() {
        // SSP 80000h, PC FC0010h: clear OVL, then count in d0 and store it at $100 forever
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        #[rustfmt::skip]
        let code = [
            0x13, 0xFC, 0x00, 0x03, 0x00, 0xBF, 0xE2, 0x01, // move.b #3,$BFE201
            0x13, 0xFC, 0x00, 0x02, 0x00, 0xBF, 0xE0, 0x01, // move.b #2,$BFE001
            0x52, 0x80,                                     // addq.l #1,d0
            0x31, 0xC0, 0x01, 0x00,                         // move.w d0,$100.w
            0x60, 0xF8,                                     // bra.s the addq
        ];
        rom[0x10..0x10 + code.len()].copy_from_slice(&code);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..333 {
            m.tick(&mut t);
        }
        let mut w = Writer::new();
        m.save(&mut w);
        let chip = m.sys.chip.clone();
        let slots = m.sys.agnus.slots.clone();
        let frame = m.sys.denise.frame.clone();
        for _ in 0..777 {
            m.tick(&mut t);
        }
        let after = m.state_hash();
        assert!(!m.sys.overlay());
        assert_ne!(be16(&m.sys.chip, 0x100), 0);
        let mut n = Amiga::new(&rom).unwrap();
        let mut r = Reader::new(&w.buf);
        n.restore(&mut r);
        assert!(r.done());
        n.sys.chip = chip;
        n.sys.agnus.slots = slots;
        n.sys.denise.frame = frame;
        for _ in 0..777 {
            n.tick(&mut t);
        }
        assert_eq!(n.state_hash(), after);
    }

    #[test]
    fn a_wait_shows_its_cause_on_the_wait_lane() {
        // the ROM of a_restored_snapshot_runs_on_identically: its first instruction writes CIA-A
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        #[rustfmt::skip]
        let code = [
            0x13, 0xFC, 0x00, 0x03, 0x00, 0xBF, 0xE2, 0x01, // move.b #3,$BFE201
            0x13, 0xFC, 0x00, 0x02, 0x00, 0xBF, 0xE0, 0x01, // move.b #2,$BFE001
            0x52, 0x80,                                     // addq.l #1,d0
            0x31, 0xC0, 0x01, 0x00,                         // move.w d0,$100.w
            0x60, 0xF8,                                     // bra.s the addq
        ];
        rom[0x10..0x10 + code.len()].copy_from_slice(&code);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::on();
        for _ in 0..300 {
            m.tick(&mut t);
        }
        let waits: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::Wait).map(|r| r.text.as_str()).collect();
        assert!(waits.contains(&"E clock"), "{waits:?}");
        assert!(!waits.contains(&"bus granted to DMA"), "{waits:?}");
    }

    #[test]
    fn a_double_bus_fault_stops_the_run_with_an_error() {
        // SSP $00080001 (odd), PC FC0010h: move.w d0,-(sp) ; bra.s *
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 1, 0, 0xFC, 0, 0x10]);
        rom[0x10..0x14].copy_from_slice(&[0x3F, 0x00, 0x60, 0xFE]);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::default();
        let mut stop = None;
        for _ in 0..1000 {
            m.tick(&mut t);
            if let Some(s) = m.take_stop() {
                stop = Some(s);
                break;
            }
        }
        let Some(Stop::Error(why)) = stop else { panic!("no error: {stop:?}") };
        assert!(why.contains("double bus fault"), "{why}");
        assert!(m.halted().is_some());
        let at = m.cycle();
        m.tick(&mut t);
        assert_eq!(m.cycle(), at, "a halted machine does not tick");
    }

    #[test]
    fn the_slots_lane_has_one_run_per_dma_cck_and_one_per_stretch_the_68000_shares() {
        // SSP 80000h, PC FC0010h: clear OVL, then read chip RAM forever
        let mut rom = vec![0u8; 256 * 1024];
        rom[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        #[rustfmt::skip]
        let code = [
            0x13, 0xFC, 0x00, 0x03, 0x00, 0xBF, 0xE2, 0x01, // move.b #3,$BFE201
            0x13, 0xFC, 0x00, 0x02, 0x00, 0xBF, 0xE0, 0x01, // move.b #2,$BFE001
            0x30, 0x38, 0x01, 0x00,                         // move.w $100.w,d0
            0x60, 0xFA,                                     // bra.s the move
        ];
        rom[0x10..0x10 + code.len()].copy_from_slice(&code);
        let mut m = Amiga::new(&rom).unwrap();
        let mut t = Trace::on();
        for _ in 0..2000 {
            m.tick(&mut t);
        }
        let slots: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::Slots).collect();
        assert!(slots.iter().all(|r| r.from % 2 == 0), "a run starts with its CCK");
        assert!(slots.iter().any(|r| r.kind == "cpu" && r.text == "CPU and free" && r.to - r.from + 1 > 2));
        assert!(slots.iter().filter(|r| r.kind == "dma").all(|r| r.to - r.from + 1 == 2), "a DMA CCK is a run");
        assert!(slots.len() < 1000 / 4, "{} runs in 1000 CCKs", slots.len());
        let cpu = (0..SLOT_MAP).filter(|&i| m.sys.agnus.slots.read8(i) == Owner::Cpu.code()).count();
        assert!(cpu > 50, "{cpu} CCKs of the 68000's in the slot map");
    }

    #[test]
    fn input_without_ticks_keeps_only_the_latest_notes_and_a_restore_drops_them() {
        let mut m = Amiga::new(&[0; 256 * 1024]).unwrap();
        let mut w = Writer::new();
        m.save(&mut w);
        for i in 0..40 {
            m.input(1, i & 1);
        }
        assert_eq!(m.pad_notes.len(), PAD_NOTES);
        assert_eq!(m.pad_notes.last().map(String::as_str), Some("joystick up"));
        m.restore(&mut Reader::new(&w.buf));
        assert!(m.pad_notes.is_empty());
    }

    /// Assembles `src` (necroassembler's 68000 syntax, `.org $FC0000, $FFFFFF`) into a 256 KB ROM.
    fn assemble_rom(src: &str) -> Vec<u8> {
        let out = necroassembler::assemble_str(src, "68000", &necroassembler::source::NoFs).map_err(|e| e.render());
        let bytes = out.unwrap().bytes;
        assert_eq!(bytes.len(), 256 * 1024);
        bytes
    }

    const TIMER_IRQ_ROM: &str = "
        .org    $FC0000, $FFFFFF
        dc.l    $80000, reset
reset:  move.w  #$2700,sr
        move.b  #3,$BFE201              ; OVL and LED are outputs
        move.b  #2,$BFE001              ; OVL = 0
        lea     handler(pc),a0
        move.l  a0,$68.w                ; level 2 autovector
        move.b  #20,$BFE401             ; CIA-A timer A: 20 E clocks
        move.b  #0,$BFE501
        move.b  #$81,$BFED01            ; ICR: enable timer A
        move.b  #$19,$BFEE01            ; CRA: load, one-shot, start
        move.w  #$C008,$DFF09A          ; INTENA: INTEN and PORTS
        move.w  #$2000,sr               ; mask 0
.loop:  bra.s   .loop
handler:
        moveq   #1,d1
        move.b  $BFED01,d0              ; reading the ICR releases /IRQ
        move.w  #$0008,$DFF09C          ; clear PORTS
        rte
";

    /// Clears OVL, starts CIA-A's timer A one-shot with a latch of 5, and reads the ICR until it
    /// reads a request.
    const CIA_ROM: &str = "
        .org    $FC0000, $FFFFFF
        dc.l    $80000, reset
reset:  move.b  #3,$BFE201              ; OVL and LED are outputs
        move.b  #2,$BFE001              ; OVL = 0, LED off
        move.b  #5,$BFE401              ; timer A: 5 E clocks
        move.b  #0,$BFE501
        move.b  #$19,$BFEE01            ; CRA: load, one-shot, start
.poll:  move.b  $BFED01,d0
        beq.s   .poll
.done:  bra.s   .done
";

    #[test]
    fn the_cia_lanes_show_port_writes_underflows_and_icr_reads() {
        let mut m = Amiga::new(&assemble_rom(CIA_ROM)).unwrap();
        let mut t = Trace::on();
        for _ in 0..2000 {
            m.tick(&mut t);
        }
        let points = |lane| t.points.iter().filter(move |p| p.lane == lane);
        let find = |text: &str| points(Lane::CiaA).find(|p| p.text == text).map(|p| p.cycle);
        let pra = points(Lane::CiaA).find(|p| p.kind == "port").expect("a port write");
        assert_eq!(pra.text, "PRA = 02 (OVL off, LED off)");
        let start = find("CRA = 19").expect("CRA written");
        let underflow = find("timer A underflow").expect("an underflow");
        assert!(underflow > start && underflow - start < 100, "{start} -> {underflow}");
        let read = find("ICR read: TA").expect("the ICR read with TA");
        assert!(read > underflow);
        assert!(points(Lane::CiaA).any(|p| p.text == "ICR read: none"), "read before the underflow");
        assert_eq!(points(Lane::CiaB).count(), 0, "CIA-B is not touched");
    }

    #[test]
    fn a_cia_timer_interrupts_the_68000_at_level_2() {
        // the Irq breakpoint stops on the tick the interrupt is taken
        let mut tl = crate::Timeline::new(Amiga::new(&assemble_rom(TIMER_IRQ_ROM)).unwrap());
        tl.m.breakpoints = vec![Breakpoint::Irq(2)];
        let Some(Stop::Breakpoint(why)) = tl.run(2000) else { panic!("no level 2 interrupt") };
        assert!(why.contains("level 2"), "{why}");
        assert_eq!(tl.m.cpu.last_exception.map(|e| e.0), Some(26));
        // the whole run, traced
        let mut m = Amiga::new(&assemble_rom(TIMER_IRQ_ROM)).unwrap();
        let mut t = Trace::on();
        for _ in 0..2000 {
            m.tick(&mut t);
        }
        assert_eq!(m.cpu.d[1], 1, "the handler ran");
        assert_eq!(m.cpu.sr >> 8 & 7, 0, "and returned to mask 0");
        let text = |lane| t.points.iter().filter(|p| p.lane == lane).map(|p| p.text.clone()).collect::<Vec<_>>();
        assert!(
            text(Lane::Exception).iter().any(|s| s.to_lowercase().contains("level 2")),
            "{:?}",
            text(Lane::Exception)
        );
        assert!(text(Lane::Irq).iter().any(|s| s == "PORTS requested"));
        assert!(text(Lane::Irq).iter().any(|s| s == "PORTS cleared"));
        // the level on IPL rises to 2 after the request, and falls once the handler clears it
        let ipl: Vec<_> = t.points.iter().filter(|p| p.kind == "ipl").map(|p| (p.cycle, p.text.as_str())).collect();
        assert_eq!(ipl.iter().map(|p| p.1).collect::<Vec<_>>(), ["IPL 2", "IPL 0"], "{ipl:?}");
        let requested = t.points.iter().find(|p| p.text == "PORTS requested").unwrap().cycle;
        assert!(ipl[0].0 > requested, "{requested} -> {ipl:?}");
    }
}
