//! The VDP's DMA: transfers from the 68000's bus into VRAM, CRAM or VSRAM, VRAM fills and VRAM
//! copies (Sega's manual, genvdp).
//!
//! A DMA starts on a command's second control word when it has CD5 set and register 1 bit 4
//! allows DMA. Register 23 bits 7-6 pick the kind: `0x` from the 68000's bus, `10` a fill, `11` a
//! copy. Registers 19-20 hold the length (0 means 65536): words for a transfer from the bus, bytes
//! for a fill or a copy. They count down as the DMA runs, and registers 21-22 count the source
//! up, so when it ends they hold what the hardware leaves: length 0, the source moved on. Status
//! bit 1 reads 1 while a DMA runs.
//!
//! - **From the 68000's bus.** The source is registers 21-23 × 2. The VDP asserts BR from the
//!   start until the last word is in the FIFO (`wants_bus`); the 68000 grants it as soon as no bus
//!   cycle of its own runs, goes on with its internal clocks, and waits ("bus granted to DMA") at
//!   its next bus cycle. While the VDP has the bus the system reads each
//!   word the VDP asks for (`dma_source`) and hands it over (`dma_word`); the word goes into the
//!   FIFO with the command's access code and address, as a data port write would, and the
//!   external slots drain it at their usual rate, so the transfer runs at the documented
//!   bandwidth. The source steps by 2 and wraps inside its 128 KB block (only registers 21-22
//!   count). The DMA ends when the FIFO has drained the last word.
//! - **Fill.** The next data port write is written normally, through the FIFO, and moves the
//!   address on as any write does; then each external slot writes the data's high byte at the
//!   address with A0 flipped and moves the address on by the auto-increment, for the length in
//!   bytes, so the first byte lands in the word the data write wrote (BlastEm 1.0,
//!   tests/vm/genesis/vdp_dma.s). Registers 21-22 count up as for a copy. The 68000 keeps its bus.
//! - **Copy.** VRAM to VRAM, one byte per pair of external slots (a read, then a write): from the
//!   source in registers 21-22, which steps by 1, to the address, which steps by the
//!   auto-increment. The 68000 keeps its bus.
//!
//! The `DMA` lane has a span for each transfer ("68000→VRAM FF0000h→1000h, 16 words"). A word
//! from the bus shows as the VDP's own bus cycle on the `bus` lane and as a FIFO entry; each byte a
//! fill or a copy writes is a point on the `slots` lane. Where the timing is not documented (when
//! the transfer starts and ends, how fast the source is read), `timing.rs` says what is assumed.

use super::fifo::Mems;
use super::ports::code_name;
use super::Vdp;
use crate::{Lane, Reader, Trace, Writer};

/// What a DMA does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaKind {
    /// From the 68000's bus (ROM or RAM) into VRAM, CRAM or VSRAM.
    FromBus,
    /// VRAM fill.
    Fill,
    /// VRAM copy.
    Copy,
}

/// A DMA in progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dma {
    pub kind: DmaKind,
    /// Words (or bytes for fill and copy) left.
    pub left: u32,
    /// The next word's 68000 address, or a copy's next VRAM byte.
    pub source: u32,
    /// For a fill: the value, waiting for the data-port write that starts it.
    pub fill: Option<u16>,
    /// The transfer as it started, for the `DMA` lane: its length, source, destination and access
    /// code.
    pub length: u32,
    pub from: u32,
    pub dest: u16,
    pub code: u8,
    /// A copy's byte, read in one external slot and written in the next.
    pub copy_byte: Option<u8>,
}

/// The memory an access code writes.
fn target(code: u8) -> &'static str {
    match code & 0xF {
        1 => "VRAM",
        3 => "CRAM",
        5 => "VSRAM",
        _ => code_name(code),
    }
}

impl Dma {
    /// Its kind on the `DMA` lane.
    fn kind_name(&self) -> &'static str {
        match self.kind {
            DmaKind::FromBus => "68000",
            DmaKind::Fill => "fill",
            DmaKind::Copy => "copy",
        }
    }

    /// Its kind and target, for the panels: `68000→VRAM`, `VRAM fill`, `VRAM copy`.
    pub fn kind_text(&self) -> String {
        match self.kind {
            DmaKind::FromBus => format!("68000→{}", target(self.code)),
            DmaKind::Fill => format!("{} fill", target(self.code)),
            DmaKind::Copy => "VRAM copy".to_string(),
        }
    }

    /// What it does, in words.
    pub fn text(&self) -> String {
        let (n, from, dest, to) = (self.length, self.from, self.dest, target(self.code));
        match self.kind {
            DmaKind::FromBus => format!("68000→{to} {from:06X}h→{dest:04X}h, {n} words"),
            DmaKind::Fill => format!("{to} fill at {dest:04X}h, {n} bytes"),
            DmaKind::Copy => format!("VRAM copy {from:04X}h→{dest:04X}h, {n} bytes"),
        }
    }

    /// Distinguishes one transfer's span from the next's.
    fn key(&self) -> u64 {
        (self.from as u64) << 40 | (self.dest as u64) << 24 | self.length as u64
    }
}

impl Vdp {
    /// The second control word asked for a DMA and register 1 allows it: starts it from
    /// registers 19-23.
    pub(super) fn start_dma(&mut self, trace: &mut Trace, cycle: u64) {
        let r = &self.regs;
        let length = match (r[20] as u32) << 8 | r[19] as u32 {
            0 => 0x10000,
            n => n,
        };
        let (kind, source) = match r[23] >> 6 {
            2 => (DmaKind::Fill, (r[22] as u32) << 8 | r[21] as u32),
            3 => (DmaKind::Copy, (r[22] as u32) << 8 | r[21] as u32),
            _ => (DmaKind::FromBus, (r[23] as u32 & 0x7F) << 17 | (r[22] as u32) << 9 | (r[21] as u32) << 1),
        };
        // UNVERIFIED: a DMA command while another DMA runs (a fill or a copy, the 68000 keeps its
        // bus) replaces it
        let d = Dma {
            kind,
            left: length,
            source,
            fill: None,
            length,
            from: source,
            dest: self.addr,
            code: self.code,
            copy_byte: None,
        };
        trace.point(Lane::Vdp, cycle, "command", || format!("DMA: {}", d.text()));
        self.dma = Some(d);
        self.dma_started = true;
    }

    /// True while a 68000-to-VDP DMA holds the 68000's bus (BR is asserted).
    pub fn wants_bus(&self) -> bool {
        matches!(self.dma, Some(Dma { kind: DmaKind::FromBus, left, .. }) if left > 0)
    }

    /// One word of a 68000-to-VDP DMA, read by the system from the 68000's address space: the
    /// address of the next word while the FIFO has room for it.
    pub fn dma_source(&self) -> Option<u32> {
        match &self.dma {
            Some(d) if self.wants_bus() && !self.fifo.is_full() => Some(d.source),
            _ => None,
        }
    }

    /// The word at `dma_source()`: into the FIFO, as a data port write at the address.
    pub fn dma_word(&mut self, v: u16, trace: &mut Trace, cycle: u64) {
        if self.dma_source().is_none() {
            return;
        }
        let (code, addr) = (self.code, self.addr);
        self.fifo.push(code, addr, v);
        trace.point(Lane::Fifo, cycle, "push", || format!("DMA {} {addr:04X}h <- {v:04X}h", code_name(code)));
        self.addr = addr.wrapping_add(self.regs[15] as u16);
        let d = self.dma.as_mut().expect("a DMA from the bus");
        // only the low 16 bits of the word address count: the source stays in its 128 KB block
        d.source = d.source & !0x1_FFFF | d.source.wrapping_add(2) & 0x1_FFFF;
        d.left -= 1;
        self.dma_counters();
    }

    /// Registers 19-22 follow the DMA's counters: the length left, the source (in words for a
    /// transfer from the bus). A fill counts registers 21-22 up by one a byte as a copy does,
    /// though it reads nothing there (BlastEm 1.0, tests/vm/genesis/vdp_dma.s).
    fn dma_counters(&mut self) {
        let Some(d) = &self.dma else { return };
        let left = d.left as u16;
        self.regs[19] = left as u8;
        self.regs[20] = (left >> 8) as u8;
        let source = match d.kind {
            DmaKind::FromBus => d.source >> 1,
            DmaKind::Copy | DmaKind::Fill => d.source,
        };
        self.regs[21] = source as u8;
        self.regs[22] = (source >> 8) as u8;
    }

    /// A data port write: the value a fill waits for.
    pub(super) fn dma_data_written(&mut self, v: u16) {
        if let Some(d @ Dma { kind: DmaKind::Fill, fill: None, .. }) = &mut self.dma {
            d.fill = Some(v);
        }
    }

    /// An external slot the FIFO doesn't need: a fill writes a byte, a copy reads or writes one.
    /// False when no fill or copy uses it.
    pub(super) fn dma_slot(&mut self, trace: &mut Trace, cycle: u64) -> bool {
        let inc = self.regs[15] as u16;
        let Some(d) = &mut self.dma else { return false };
        if d.left == 0 {
            return false;
        }
        match (d.kind, d.fill, d.copy_byte) {
            (DmaKind::Fill, Some(v), _) => {
                let a = self.addr;
                self.addr = a.wrapping_add(inc);
                d.source = (d.source + 1) & 0xFFFF;
                if d.code & 0xF == 1 {
                    let (a, b) = (a ^ 1, (v >> 8) as u8);
                    self.vram.write8(a as usize, b);
                    trace.point(Lane::Slots, cycle, "fill", || format!("fill VRAM {a:04X}h = {b:02X}h"));
                } else {
                    // UNVERIFIED: a fill of CRAM or VSRAM writes the whole word
                    let mut m = Mems { vram: &mut self.vram, cram: &mut self.cram, vsram: &mut self.vsram };
                    if let Some((a, w)) = m.write_word(d.code, a, v) {
                        let to = target(d.code);
                        trace.point(Lane::Slots, cycle, "fill", || format!("fill {to} {a:02X}h = {w:04X}h"));
                    }
                }
                d.left -= 1;
            }
            (DmaKind::Copy, _, None) => {
                d.copy_byte = Some(self.vram.read8(d.source as usize & 0xFFFF));
            }
            (DmaKind::Copy, _, Some(b)) => {
                let (from, to) = (d.source as u16, self.addr);
                self.vram.write8(to as usize, b);
                trace.point(Lane::Slots, cycle, "copy", || format!("copy VRAM {from:04X}h→{to:04X}h = {b:02X}h"));
                self.addr = to.wrapping_add(inc);
                d.source = (d.source + 1) & 0xFFFF;
                d.copy_byte = None;
                d.left -= 1;
            }
            _ => return false,
        }
        self.dma_counters();
        true
    }

    /// Ends a DMA that has moved everything: a transfer from the bus once the FIFO has drained
    /// its last word.
    pub(super) fn dma_done(&mut self) {
        if matches!(&self.dma, Some(d) if d.left == 0) && self.fifo.is_empty() {
            self.dma = None;
        }
    }

    /// The `DMA` lane's span while a DMA runs.
    pub(super) fn trace_dma(&self, trace: &mut Trace, cycle: u64) {
        if let Some(d) = &self.dma {
            trace.span(Lane::VdpDma, cycle, d.kind_name(), d.key(), || d.text());
        }
    }
}

pub(super) fn save(dma: &Option<Dma>, w: &mut Writer) {
    w.bool(dma.is_some());
    let Some(d) = dma else { return };
    w.u8(d.kind as u8);
    w.u32(d.left);
    w.u32(d.source);
    w.bool(d.fill.is_some());
    w.u16(d.fill.unwrap_or(0));
    w.u32(d.length);
    w.u32(d.from);
    w.u16(d.dest);
    w.u8(d.code);
    w.bool(d.copy_byte.is_some());
    w.u8(d.copy_byte.unwrap_or(0));
}

pub(super) fn restore(r: &mut Reader) -> Option<Dma> {
    if !r.bool() {
        return None;
    }
    let kind = r.u8();
    let (left, source) = (r.u32(), r.u32());
    let some = r.bool();
    let fill = r.u16();
    let (length, from, dest, code) = (r.u32(), r.u32(), r.u16(), r.u8());
    let some_byte = r.bool();
    let byte = r.u8();
    // a corrupt kind restores as no DMA, after every field has been read
    let kind = [DmaKind::FromBus, DmaKind::Fill, DmaKind::Copy].get(kind as usize).copied()?;
    Some(Dma {
        kind,
        left,
        source,
        fill: some.then_some(fill),
        length,
        from,
        dest,
        code,
        copy_byte: some_byte.then_some(byte),
    })
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::genesis::timing::MCLK_PER_LINE;
    use crate::Component;

    /// A VDP in H40 with the display on and DMA allowed, its beam at the start of vblank.
    fn vdp_in_vblank() -> (Vdp, Trace) {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.regs[1] = 0x54; // display on, DMA on, V28
        v.regs[12] = 0x81; // H40
        v.regs[15] = 2;
        while v.line != 225 {
            v.tick(7, &mut t, 0);
        }
        (v, t)
    }

    /// Sets the DMA's length and 68000 source address (regs 19-23).
    fn dma_regs(v: &mut Vdp, t: &mut Trace, words: u16, source: u32) {
        let s = source >> 1;
        for (r, b) in [
            (19, words as u8),
            (20, (words >> 8) as u8),
            (21, s as u8),
            (22, (s >> 8) as u8),
            (23, (s >> 16) as u8 & 0x7F),
        ] {
            v.write_control(0x8000 | (r << 8) | b as u16, t, 0);
        }
    }

    /// Runs the VDP, handing it words from `src` (word address -> value) when it asks; returns
    /// the 68000 clocks it took.
    fn run_dma(v: &mut Vdp, t: &mut Trace, src: impl Fn(u32) -> u16) -> u32 {
        let mut clocks = 0;
        while v.dma.is_some() {
            v.tick(7, t, 0);
            if let Some(a) = v.dma_source() {
                v.dma_word(src(a), t, 0);
            }
            clocks += 1;
            assert!(clocks < 2_000_000, "never ended");
        }
        clocks
    }

    #[test]
    fn a_dma_from_the_68000s_bus_fills_vram_and_wants_the_bus_while_it_runs() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 16, 0xFF_0000);
        v.write_control(0x5000, &mut t, 0); // VRAM write at 1000h ...
        v.write_control(0x0080, &mut t, 0); // ... with CD5: DMA
        assert!(v.wants_bus());
        run_dma(&mut v, &mut t, |a| (a & 0xFFFF) as u16);
        assert!(!v.wants_bus());
        for k in 0..16usize {
            let w = u16::from_be_bytes([v.vram.bytes()[0x1000 + 2 * k], v.vram.bytes()[0x1001 + 2 * k]]);
            assert_eq!(w, (2 * k) as u16, "word {k}");
        }
    }

    #[test]
    fn dma_bandwidth_in_vblank_matches_the_table() {
        // Sega Retro: 205 bytes a line in H40 blanking. 1000 words = 2000 bytes: 10 lines (9.76).
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 1000, 0xFF_0000);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let first = v.line;
        run_dma(&mut v, &mut t, |_| 0);
        let lines = v.line - first;
        assert!(lines == 9 || lines == 10, "{lines} lines");
    }

    #[test]
    fn a_vram_fill_writes_the_high_byte_from_the_address_after_the_data_write() {
        let (mut v, mut t) = vdp_in_vblank();
        v.write_control(0x8F01, &mut t, 0); // auto-increment 1
        for (r, b) in [(19u16, 8u16), (20, 0), (21, 0x34), (22, 0x12), (23, 0x80)] {
            v.write_control(0x8000 | r << 8 | b, &mut t, 0);
        }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0); // fill at 0000h
        v.write_data(0xAB55, &mut t, 0);
        run_dma(&mut v, &mut t, |_| 0);
        // the data write itself (the address moves on to 0001h), then the high byte at the
        // address with A0 flipped for 0001h-0008h: 0000h, 0003h, 0002h, ... 0009h; 0008h is left
        assert_eq!(&v.vram.bytes()[0..11], &[0xAB, 0x55, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0x00, 0xAB, 0x00]);
        assert_eq!(v.regs[19..23], [0, 0, 0x3C, 0x12], "the source counted up by the length");
    }

    #[test]
    fn a_vram_copy_moves_bytes() {
        let (mut v, mut t) = vdp_in_vblank();
        for k in 0..4 {
            v.vram.write8(0x2000 + k, 0x10 + k as u8);
        }
        v.write_control(0x8F01, &mut t, 0);
        for (r, b) in [(19u16, 4u16), (20, 0), (21, 0x00), (22, 0x20), (23, 0xC0)] {
            v.write_control(0x8000 | r << 8 | b, &mut t, 0);
        }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x00C0, &mut t, 0); // copy to 0000h (code 110001: 31h)
        run_dma(&mut v, &mut t, |_| 0);
        assert_eq!(&v.vram.bytes()[0..4], &[0x10, 0x11, 0x12, 0x13]);
    }

    #[test]
    fn the_source_wraps_inside_its_128_kb_block() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 2, 0x01_FFFE);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let mut seen = vec![];
        while v.dma.is_some() {
            v.tick(7, &mut t, 0);
            if let Some(a) = v.dma_source() {
                seen.push(a);
                v.dma_word(0, &mut t, 0);
            }
        }
        assert_eq!(seen, [0x01_FFFE, 0x00_0000]);
        // the high bits stay: the last word of RAM wraps to the start of its block, FE0000h
        dma_regs(&mut v, &mut t, 2, 0xFF_FFFE);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let mut seen = vec![];
        while v.dma.is_some() {
            v.tick(7, &mut t, 0);
            if let Some(a) = v.dma_source() {
                seen.push(a);
                v.dma_word(0, &mut t, 0);
            }
        }
        assert_eq!(seen, [0xFF_FFFE, 0xFE_0000]);
        assert_eq!(v.regs[21..24], [0x01, 0x00, 0x7F], "FE0002h / 2 = 7F0001h: register 23 untouched");
    }

    #[test]
    fn a_data_write_lost_to_a_full_fifo_does_not_start_a_fill() {
        let mut v = Vdp::new();
        let mut t = Trace::default();
        v.regs[1] = 0x54;
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0000, &mut t, 0);
        for k in 0..4 {
            v.write_data(k, &mut t, 0);
        }
        for (r, b) in [(19u16, 4u16), (20, 0), (23, 0x80)] {
            v.write_control(0x8000 | r << 8 | b, &mut t, 0);
        }
        v.write_control(0x4100, &mut t, 0);
        v.write_control(0x0080, &mut t, 0); // fill at 0100h
        assert!(v.fifo.is_full());
        v.write_data(0xAB55, &mut t, 0); // lost
        assert_eq!(v.dma.as_ref().map(|d| d.fill), Some(None));
        v.settle();
        assert_eq!(v.dma.as_ref().map(|d| (d.fill, d.left)), Some((None, 4)), "still waiting for its data");
        v.write_data(0x7700, &mut t, 0);
        assert_eq!(v.dma.as_ref().and_then(|d| d.fill), Some(0x7700));
    }

    #[test]
    fn a_corrupt_dma_kind_restores_as_no_dma() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 4, 0xFF_0000);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let mut w = Writer::new();
        super::save(&v.dma, &mut w);
        w.buf[1] = 9; // the kind
        w.u8(0x5A);
        let mut r = Reader::new(&w.buf);
        assert_eq!(super::restore(&mut r), None);
        assert_eq!(r.u8(), 0x5A, "every field was read");
    }

    #[test]
    fn the_registers_hold_what_the_dma_leaves_and_the_status_shows_it_running() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 3, 0xFF_0100);
        v.write_control(0x4000, &mut t, 0);
        assert_eq!(v.status_bits() & 2, 0);
        v.write_control(0x0080, &mut t, 0);
        assert!(v.dma_started);
        assert_eq!(v.status_bits() & 2, 2, "DMA busy");
        run_dma(&mut v, &mut t, |_| 0x1234);
        assert_eq!(v.status_bits() & 2, 0);
        // length 0, the source 3 words on (FF0106h / 2 = 7F8083h), register 23 untouched
        assert_eq!(v.regs[19..24], [0, 0, 0x83, 0x80, 0x7F]);
        assert_eq!(v.addr, 6);
        // a copy leaves its source in registers 21-22 as bytes
        v.write_control(0x8F01, &mut t, 0);
        for (r, b) in [(19u16, 2u16), (20, 0), (21, 0xFF), (22, 0x10), (23, 0xC0)] {
            v.write_control(0x8000 | r << 8 | b, &mut t, 0);
        }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x00C0, &mut t, 0);
        run_dma(&mut v, &mut t, |_| 0);
        assert_eq!(v.regs[19..23], [0, 0, 0x01, 0x11]);
    }

    #[test]
    fn dma_needs_register_1_bit_4() {
        let (mut v, mut t) = vdp_in_vblank();
        v.regs[1] = 0x44; // DMA off
        dma_regs(&mut v, &mut t, 16, 0xFF_0000);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        assert!(v.dma.is_none() && !v.wants_bus() && !v.dma_started);
    }

    #[test]
    fn a_dma_to_cram_takes_a_slot_a_word() {
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 64, 0xFF_0000);
        v.write_control(0xC000, &mut t, 0); // CRAM write at 0 ...
        v.write_control(0x0080, &mut t, 0); // ... with DMA
        let cram = run_dma(&mut v, &mut t, |a| (a as u16 & 0x7F) * 0x22);
        assert_eq!(v.cram.bytes()[0..4], [0x00, 0x00, 0x00, 0x44]);
        assert_eq!(v.cram.bytes()[0x7E..0x80], [0x00, 0xAC], "7Eh x 22h = 10BCh, 9 bits of colour");
        let (mut v, mut t) = vdp_in_vblank();
        dma_regs(&mut v, &mut t, 64, 0xFF_0000);
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let vram = run_dma(&mut v, &mut t, |_| 0);
        assert!(vram > cram * 3 / 2, "VRAM {vram} clocks, CRAM {cram}");
    }

    #[test]
    fn the_dma_lane_has_one_span_for_the_transfer_and_the_slots_lane_the_bytes() {
        let (mut v, _) = vdp_in_vblank();
        let mut t = Trace::on();
        dma_regs(&mut v, &mut t, 16, 0xFF_0000);
        v.write_control(0x5000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        let mut c = 0;
        while v.dma.is_some() {
            v.tick(7, &mut t, c);
            if let Some(a) = v.dma_source() {
                v.dma_word(a as u16, &mut t, c);
            }
            c += 1;
        }
        let spans: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::VdpDma).map(|r| r.text.as_str()).collect();
        assert_eq!(spans, ["68000→VRAM FF0000h→1000h, 16 words"]);
        let vdp: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Vdp).map(|p| p.text.as_str()).collect();
        assert!(vdp.contains(&"DMA: 68000→VRAM FF0000h→1000h, 16 words"), "{vdp:?}");
        // a fill
        let mut t = Trace::on();
        v.write_control(0x8F01, &mut t, 0);
        for (r, b) in [(19u16, 2u16), (20, 0), (23, 0x80)] {
            v.write_control(0x8000 | r << 8 | b, &mut t, 0);
        }
        v.write_control(0x4020, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        v.write_data(0x7700, &mut t, 0);
        while v.dma.is_some() {
            v.tick(7, &mut t, c);
            c += 1;
        }
        let spans: Vec<&str> = t.runs.iter().filter(|r| r.lane == Lane::VdpDma).map(|r| r.text.as_str()).collect();
        assert_eq!(spans, ["VRAM fill at 0020h, 2 bytes"]);
        let slots: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Slots).map(|p| p.text.as_str()).collect();
        assert_eq!(slots, ["fill VRAM 0020h = 77h", "fill VRAM 0023h = 77h"]);
    }

    #[test]
    fn a_fill_waits_for_its_data_write_and_leaves_the_68000_its_bus() {
        let (mut v, mut t) = vdp_in_vblank();
        for (r, b) in [(19u16, 4u16), (20, 0), (23, 0x80)] {
            v.write_control(0x8000 | r << 8 | b, &mut t, 0);
        }
        v.write_control(0x4000, &mut t, 0);
        v.write_control(0x0080, &mut t, 0);
        assert!(!v.wants_bus());
        for _ in 0..MCLK_PER_LINE / 7 {
            v.tick(7, &mut t, 0);
        }
        assert_eq!(v.dma.as_ref().map(|d| d.left), Some(4), "nothing before the data write");
        assert_eq!(v.status_bits() & 2, 2);
    }

    #[test]
    fn save_and_restore_keep_a_dma_in_progress() {
        for kind in 0..3 {
            let (mut a, mut t) = vdp_in_vblank();
            a.write_control(0x8F01, &mut t, 0);
            match kind {
                0 => dma_regs(&mut a, &mut t, 100, 0xFF_0000),
                1 => a.write_control(0x9780, &mut t, 0),
                _ => a.write_control(0x97C0, &mut t, 0),
            }
            a.write_control(0x9364, &mut t, 0);
            a.write_control(0x4000, &mut t, 0);
            a.write_control(0x0080, &mut t, 0);
            if kind == 1 {
                a.write_data(0xAB55, &mut t, 0);
            }
            for _ in 0..30 {
                a.tick(7, &mut t, 0);
                if let Some(s) = a.dma_source() {
                    a.dma_word(s as u16, &mut t, 0);
                }
            }
            assert!(a.dma.is_some());
            let mut w = Writer::new();
            a.save(&mut w);
            let mut b = Vdp::new();
            let mut r = Reader::new(&w.buf);
            b.restore(&mut r);
            assert!(r.done());
            b.vram.write_slice(0, a.vram.bytes());
            assert_eq!(a.dma, b.dma);
            let src = |s: u32| s as u16;
            run_dma(&mut a, &mut t, src);
            run_dma(&mut b, &mut t, src);
            assert_eq!(a.vram.bytes(), b.vram.bytes(), "kind {kind}");
            assert_eq!((a.regs, a.addr, a.line, a.pixel), (b.regs, b.addr, b.line, b.pixel));
        }
    }
}
