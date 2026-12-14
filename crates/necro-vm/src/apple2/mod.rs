//! The Apple II+: an NMOS 6502 at 1.020484 MHz, 48 KB of RAM, the soft switches, the speaker and
//! the keyboard, and the video scanner that reads the RAM on every cycle (`video.rs`). One timeline
//! cycle is one CPU cycle (the line's long cycle counted as one, `timing`).
//!
//! **A tick.** The video fetches the byte the scanner addresses (PHASE 1: `Bus::before_cpu`), the
//! CPU makes its access (PHASE 2), then the speaker counts the cycle and the scanner steps
//! (`Bus::after_cpu`). No card is in a slot: no IRQ, no NMI, no DMA.
//!
//! **The program** is a DOS 3.3 binary file (what `necro -t apple2` writes): its load address
//! (LE16), its length (LE16), its bytes, loaded into RAM as `BLOAD` would. **The ROM** is the stub
//! (`stub.rs`), patched to jump to the load address after it blanks the text page; or, when given,
//! Apple's 12 KB ROM for $D000-$FFFF, which boots as a real II+ does (no disk card: into Applesoft;
//! the program is in RAM, to `CALL`). **The character generator** is font8x8 (`chips::font`) in
//! the Apple's codes, or, when given, a character ROM (`glyph`), in either of the two the Apple II
//! had (Sather, chapter 8, "Text video output" and Figure 8.3):
//!
//! - **512 bytes**, the 2513 of the first revisions: 64 characters × 8 rows. Its address is the
//!   row (VA-VC) and the code's bits 0-5 (DL0-DL5); DL6 and DL7 don't reach it.
//! - **2 KB**, the 2316 from revision 7 (the II+'s 341-0036): 256 characters × 8 rows, byte
//!   `code × 8 + row`. DL6 and DL7 address it too, above DL0-DL5, so a replacement EPROM can show a
//!   different set for each quarter; Apple's holds the same 64 upper-case characters in all four.
//!
//! In both, inverse and flash are the hardware's, not the ROM's: the INVERT TEXT signal (DL7 low
//! and DL6 low, or DL6 high with the ~2 Hz flasher on) complements the ROM's dots through an
//! exclusive-OR before the shifter (`render::text_dots`). So the ROM holds every character upright,
//! and the hardware shows a 2 KB ROM's first quarter (codes $00-$3F) inverse and its second ($40-$7F)
//! flashing, whatever their dots.
//! Each byte's bits 0-6 are the 7 dots, bit 0 the leftmost. ESTIMATE: the bit order and DL6 on A9,
//! DL7 on A10 aren't confirmed (Sather draws only the 2513's wiring); a dump the other way round
//! needs its bits reversed or its quarters swapped.
//!
//! **Power-on.** The RAM is 0, the switches are text, page 1, lo-res, the scanner at
//! `timing::POWER_ON_*` (an ESTIMATE). The CPU runs its RESET sequence (seven cycles, the vector at
//! $FFFC). Every run is the same.
//!
//! **A JAM** halts the machine with an error naming the opcode and its address.
//!
//! **In the debugger**: the lanes (`lanes.rs`), the breakpoints (`breakpoint.rs`), the state
//! (`state.rs`) and the rest of `Debuggable` (`debuggable.rs`).

pub mod breakpoint;
pub mod bus;
pub mod debuggable;
pub mod keyboard;
pub mod lanes;
pub mod render;
pub mod speaker;
pub mod state;
pub mod stub;
pub mod timing;
pub mod video;

pub use self::breakpoint::Breakpoint;
pub use self::bus::Bus;
pub use self::lanes::lanes;
use self::lanes::{Before, Happened};
use crate::chips::font;
use crate::mos6502::debug::{trace_cycle, CommonBreak};
use crate::mos6502::{Mos6502, Mos6502Bus, Tick, Variant};
use crate::{Component, Machine, PagedMem, Reader, Stop, Trace, Writer};

/// The machine with a program in its RAM.
pub struct Apple2 {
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
    /// The program's load address and length.
    pub load: u16,
    pub length: u16,
    /// The character ROM, if one was given.
    pub charrom: Option<Vec<u8>>,
    stop: Option<Stop>,
    halted: Option<String>,
}

/// A DOS 3.3 binary file's load address and bytes.
pub fn parse_binary(bin: &[u8]) -> Result<(u16, &[u8]), String> {
    if bin.len() < 4 {
        return Err("a DOS 3.3 binary file starts with a 4-byte header (load address, length)".into());
    }
    let load = u16::from_le_bytes([bin[0], bin[1]]);
    let len = u16::from_le_bytes([bin[2], bin[3]]) as usize;
    let body = &bin[4..];
    if body.len() < len {
        return Err(format!("the header says {len} bytes, the file has {}", body.len()));
    }
    if load as usize + len > bus::RAM_SIZE {
        return Err(format!("{len} bytes loaded at ${load:04X} don't fit in the RAM ($0000-$BFFF)"));
    }
    Ok((load, &body[..len]))
}

impl Apple2 {
    /// The machine at power-on with the DOS 3.3 binary file `bin` in its RAM. `rom` is Apple's ROM
    /// for $D000-$FFFF (12,288 bytes), `charrom` a character ROM (512 or 2,048 bytes); without them,
    /// the stub and font8x8.
    pub fn new(bin: &[u8], rom: Option<&[u8]>, charrom: Option<&[u8]>) -> Result<Apple2, String> {
        let (load, body) = parse_binary(bin)?;
        let image = match rom {
            Some(r) if r.len() == stub::ROM_SIZE => r.to_vec(),
            Some(r) => {
                let size = stub::ROM_SIZE;
                return Err(format!("the Apple II+ ROM is {size} bytes ($D000-$FFFF), not {}", r.len()));
            }
            None => stub::rom(load),
        };
        if let Some(c) = charrom {
            if c.len() != 512 && c.len() != 2048 {
                return Err(format!("a character ROM is 512 or 2048 bytes, not {}", c.len()));
            }
        }
        let mut bus = Bus::new(image, rom.is_some());
        bus.ram.write_slice(load as usize, body);
        Ok(Apple2 {
            cpu: Mos6502::new(Variant::Nmos),
            bus,
            common: vec![CommonBreak::Jam],
            chips: vec![],
            last_tick: Tick::Busy,
            load,
            length: body.len() as u16,
            charrom: charrom.map(|c| c.to_vec()),
            stop: None,
            halted: None,
        })
    }

    /// The CPU's view of memory without side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }

    /// The character generator: row `row` (0-7) of the character `code`, bit 0 the leftmost dot,
    /// upright (the renderer inverts; see the module's notes on the two ROMs).
    pub fn glyph(&self, code: u8, row: usize) -> u8 {
        match &self.charrom {
            // the 2316: DL0-DL7 and the row
            Some(c) if c.len() == 2048 => c[code as usize * 8 + row],
            // the 2513: DL0-DL5 and the row
            Some(c) => c[(code & 0x3F) as usize * 8 + row],
            None => font::glyph(render::ascii(code))[row],
        }
    }

    /// The frame as a 560 × 192 RGB picture (`render`).
    pub fn picture(&self) -> Vec<u8> {
        render::rgb(self.bus.video.frame.bytes(), &|c, r| self.glyph(c, r))
    }
}

impl Machine for Apple2 {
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
        self.bus.before_cpu();
        let tick = self.cpu.tick(&mut self.bus);
        self.last_tick = tick;
        self.bus.after_cpu();
        let bus = &self.bus;
        trace_cycle(trace, cycle, &self.cpu, tick, "RDY", &|a| bus.peek_at(a));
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

    /// The 48 KB of RAM and the frame.
    fn memories(&self) -> Vec<&PagedMem> {
        self.bus.memories()
    }

    fn memories_mut(&mut self) -> Vec<&mut PagedMem> {
        self.bus.memories_mut()
    }

    /// The speaker's sample, every `timing::SAMPLE_CYCLES` cycles.
    fn take_sample(&mut self) -> Option<(i16, i16)> {
        self.bus.speaker.sample.take()
    }

    fn samples_before(&self, cycle: u64) -> usize {
        (cycle / timing::SAMPLE_CYCLES) as usize
    }

    /// Port 0 is the keyboard: a key press, its ASCII code (`Keyboard::press`).
    fn input(&mut self, port: u32, value: u32) {
        if port == 0 {
            self.bus.keyboard.press(value as u8);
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
pub(crate) mod tests {
    use super::*;
    use crate::apple2::timing::*;

    /// A DOS 3.3 binary file of `code` loaded at $0803.
    pub(crate) fn bin(code: &[u8]) -> Vec<u8> {
        let mut f = vec![0x03, 0x08];
        f.extend((code.len() as u16).to_le_bytes());
        f.extend(code);
        f
    }

    pub(crate) fn run(m: &mut Apple2, cycles: u64) {
        let mut t = Trace::default();
        for _ in 0..cycles {
            m.tick(&mut t);
        }
    }

    /// Cycles the stub takes from power-on to the program's first opcode fetch: RESET (7), 9 cycles
    /// of setup, 12 of switches, LDA and INX (4), 256 loops of 4 STAs (5 each), INX and BNE (2 + 3,
    /// 2 the last time), and the JMP (3).
    pub(crate) const STUB_CYCLES: u64 = 7 + 2 + 2 + 2 + 4 * 4 + 2 + 2 + 256 * (4 * 5 + 2 + 3) - 1 + 3;

    #[test]
    fn the_stub_clears_the_text_page_and_jumps_to_the_program() {
        // INC $10; JMP $0803
        let mut m = Apple2::new(&bin(&[0xE6, 0x10, 0x4C, 0x03, 0x08]), None, None).unwrap();
        m.bus.ram.write_slice(0x0400, &[0x55; 0x400]);
        let mut t = Trace::default();
        while m.retired() != Some(0xFF22) {
            m.tick(&mut t);
        }
        assert_eq!(m.cycle(), STUB_CYCLES);
        assert!(m.bus.ram.bytes()[0x400..0x800].iter().all(|&b| b == 0xA0));
        assert_eq!((m.cpu.s, m.cpu.pc), (0xFF, 0x0803));
        assert!(m.bus.video.text && !m.bus.video.mixed && !m.bus.video.page2 && !m.bus.video.hires);
        run(&mut m, 80);
        assert_eq!(m.bus.ram.read8(0x10), 10);
    }

    #[test]
    fn a_frame_is_17030_cycles_and_the_long_cycle_is_one_tick() {
        let mut m = Apple2::new(&bin(&[0x4C, 0x03, 0x08]), None, None).unwrap();
        let mut ends = vec![];
        let mut t = Trace::default();
        while ends.len() < 3 {
            let f = m.bus.video.frame_count;
            m.tick(&mut t);
            if m.bus.video.frame_count != f {
                ends.push(m.cycle());
            }
        }
        assert_eq!(ends, [17_030, 34_060, 51_090]);
        assert_eq!(CYCLES_PER_FRAME, 17_030);
    }

    /// The floating bus at known scanner positions: the text page (and its HBL mirror at $1400)
    /// holds a pattern of each byte's address; the program reads TXTSET ($C051: text stays) 256
    /// times and stores what it got. A read's cycle, from power-on, gives the scanner's position
    /// (it starts at the long cycle of line $1C0, `timing::POWER_ON_*`); the byte must be the RAM at
    /// that position's address.
    #[test]
    fn the_floating_bus_reads_the_byte_the_scanner_fetched() {
        // a loop: LDA $C051; STA $9000,X; INX; BNE: 256 reads, each the scanner's byte then
        let code = [0xA2, 0x00, 0xAD, 0x51, 0xC0, 0x9D, 0x00, 0x90, 0xE8, 0xD0, 0xF7, 0x4C, 0x0E, 0x08];
        let mut m = Apple2::new(&bin(&code), None, None).unwrap();
        let mut t = Trace::default();
        // fill text page 1 and its HBL mirror with a pattern of their addresses after the stub
        while m.cpu.pc != 0x0803 {
            m.tick(&mut t);
        }
        for a in (0x0400..0x0800).chain(0x1400..0x1800) {
            m.bus.ram.write8(a, (a ^ (a >> 8)) as u8);
        }
        let mut reads = vec![];
        for _ in 0..256 * 14 + 10 {
            let c = m.cycle();
            m.tick(&mut t);
            if m.cpu.last.addr == 0xC051 {
                reads.push((c, m.cpu.last.value));
            }
        }
        assert_eq!(reads.len(), 256);
        for (i, &(c, v)) in reads.iter().enumerate() {
            // the scanner's state on cycle c
            let mut vid = video::Video::new();
            for _ in 0..c % CYCLES_PER_FRAME {
                vid.step();
            }
            let a = vid.address();
            let (sv, sh) = (vid.v, vid.h);
            assert_eq!(v, (a ^ (a >> 8)) as u8, "read {i} at cycle {c}: scanner {sv:03X}/{sh:02X} at {a:04X}");
            assert_eq!(m.bus.ram.read8(0x9000 + i), v);
        }
        // and one known position: line 0's first displayed byte, $0400, at cycle 70 × 65 + 25
        let mut vid = video::Video::new();
        for _ in 0..70 * 65 + 25 {
            vid.step();
        }
        assert_eq!((vid.v, vid.h, vid.address()), (0x100, 0x58, 0x0400));
    }

    #[test]
    fn a_jam_halts_the_machine() {
        let mut m = Apple2::new(&bin(&[0xEA, 0x02]), None, None).unwrap();
        run(&mut m, STUB_CYCLES + 30);
        assert_eq!(m.halted().as_deref(), Some("JAM opcode 02 at 0804"));
        assert!(matches!(m.take_stop(), Some(Stop::Error(_))));
    }

    #[test]
    fn save_and_restore_continue_identically() {
        // INC $10; BIT $C030; JMP $0803
        let b = bin(&[0xE6, 0x10, 0x2C, 0x30, 0xC0, 0x4C, 0x03, 0x08]);
        let mut a = Apple2::new(&b, None, None).unwrap();
        run(&mut a, 23_333);
        let mut w = Writer::new();
        a.save(&mut w);
        let mut c = Apple2::new(&b, None, None).unwrap();
        let mut rd = Reader::new(&w.buf);
        c.restore(&mut rd);
        assert!(rd.done());
        for (mc, ma) in c.memories_mut().into_iter().zip(a.memories()) {
            mc.write_slice(0, ma.bytes());
        }
        assert_eq!(a.state_hash(), c.state_hash());
        run(&mut a, 50_000);
        run(&mut c, 50_000);
        assert_eq!(a.state_hash(), c.state_hash());
        assert!(a.bus.speaker.frame_toggles > 0);
    }

    #[test]
    fn the_file_and_the_roms_are_checked() {
        assert!(Apple2::new(&[0x03, 0x08], None, None).is_err());
        assert!(Apple2::new(&[0x03, 0x08, 5, 0, 1], None, None).err().unwrap().contains("5 bytes"));
        assert!(Apple2::new(&[0xFF, 0xBF, 2, 0, 1, 2], None, None).is_err());
        assert!(Apple2::new(&bin(&[]), Some(&[0; 100]), None).is_err());
        assert!(Apple2::new(&bin(&[]), None, Some(&[0; 100])).is_err());
        // Apple's ROM is used as given: its reset vector
        let mut rom = vec![0xEA; 0x3000];
        rom[0x2FFC..0x2FFE].copy_from_slice(&[0x00, 0xE0]);
        let mut m = Apple2::new(&bin(&[0xEA]), Some(&rom), Some(&[0x7F; 512])).unwrap();
        run(&mut m, 9);
        assert_eq!(m.cpu.running.pc, 0xE000);
        assert_eq!(m.glyph(0xC1, 3), 0x7F);
        assert_eq!(m.bus.ram.read8(0x0803), 0xEA);
    }

    #[test]
    fn a_2k_character_rom_is_addressed_by_all_8_bits_and_inverted_by_the_hardware() {
        // each quarter's character 1 ('A') a different row 0; the 512-byte ROM ignores DL6-DL7
        let mut c = vec![0; 2048];
        for (q, dots) in [0x01u8, 0x03, 0x07, 0x0F].into_iter().enumerate() {
            c[q * 0x200 + 8] = dots;
        }
        let m = Apple2::new(&bin(&[0xEA]), None, Some(&c)).unwrap();
        assert_eq!([0x01, 0x41, 0x81, 0xC1].map(|code| m.glyph(code, 0)), [0x01, 0x03, 0x07, 0x0F]);
        let m512 = Apple2::new(&bin(&[0xEA]), None, Some(&c[..512])).unwrap();
        assert_eq!([0x01, 0x41, 0x81, 0xC1].map(|code| m512.glyph(code, 0)), [0x01; 4]);
        // the picture: $01 (inverse) is the complement of its quarter's dots, $C1 (normal) as is
        let mut f = vec![0; video::FRAME_SIZE];
        f[0] = 0x01;
        f[1] = 0xC1;
        f[video::MODE_OFFSET] = video::MODE_TEXT;
        let (d, _) = render::line_dots(&f, 0, &|code, row| m.glyph(code, row));
        let dots = |col: usize| (0..7).map(|b| d[col * 14 + 2 * b] as u8).collect::<Vec<_>>();
        assert_eq!(dots(0), [0, 1, 1, 1, 1, 1, 1]);
        assert_eq!(dots(1), [1, 1, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn keys_come_in_on_port_0() {
        // wait: LDA $C000; BPL wait; STA $10; BIT $C010; JMP wait
        let code = [0xAD, 0x00, 0xC0, 0x10, 0xFB, 0x85, 0x10, 0x2C, 0x10, 0xC0, 0x4C, 0x03, 0x08];
        let mut m = Apple2::new(&bin(&code), None, None).unwrap();
        run(&mut m, STUB_CYCLES + 100);
        m.input(0, b'z' as u32);
        run(&mut m, 100);
        assert_eq!(m.bus.ram.read8(0x10), 0xDA);
        assert!(!m.bus.keyboard.strobe);
    }
}
