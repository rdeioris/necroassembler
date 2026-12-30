//! What a machine did, cycle by cycle: runs (a span of cycles in one lane, e.g. a stall and its
//! cause) and points (one event, e.g. an interrupt raised). Runs with the same key in consecutive
//! cycles grow instead of repeating. When a trace is off, recording costs one branch and the text
//! is never built.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lane {
    If,
    Rd,
    Alu,
    Mem,
    Wb,
    Gte,
    Stall,
    Bus,
    Dma(u8),
    Irq,
    Timer(u8),
    Gpu,
    GpuFifo,
    Spu,
    Audio,
    Mdec,
    Cd,
    Pad,
    Bios,
    /// The 68000 (Mega Drive, Amiga): one run per instruction.
    M68k,
    /// Clocks the 68000 spends waiting, with the bus's cause.
    Wait,
    /// The 68000's exception processing.
    Exception,
    /// The Mega Drive's VDP.
    Vdp,
    /// The VDP's access slots on a line.
    Slots,
    /// The VDP's write FIFO.
    Fifo,
    /// The VDP's DMA.
    VdpDma,
    /// The VDP's lines.
    Line,
    /// The Mega Drive's Z80.
    Z80,
    /// The YM2612 FM synthesizer.
    Ym,
    /// The SN76489 PSG.
    Psg,
    /// The 6502 (the NES, the Atari 2600, the Apple II, the C64): one run per instruction.
    Mos6502,
    /// The NES's PPU: its register accesses, decoded.
    Ppu,
    /// The NES PPU's fetches over a line's dots.
    PpuDots,
    /// The NES's OAM DMA.
    OamDma,
    /// The NES APU's delta modulation channel: its sample fetches and IRQ.
    Dmc,
    /// The NES's APU: register writes, decoded, and the frame counter's steps.
    Apu,
    /// A cartridge mapper's bank switches (the NES's, the Master System's Sega mapper).
    Mapper,
    /// The Atari 2600's TIA: its register writes, decoded, and collisions.
    Tia,
    /// The Atari 2600's RIOT: its timer and ports.
    Riot,
    /// The Atari 2600 TIA's sound registers.
    TiaAudio,
    /// The Apple II's soft switch accesses.
    Switches,
    /// The Apple II's speaker toggles.
    Speaker,
    /// The C64's VIC-II: its register accesses, decoded, and its interrupts.
    Vic,
    /// The VIC-II's DMA: the badlines' and the sprites' fetch windows, BA low.
    VicDma,
    /// The C64's CIA 1: register accesses, timer underflows, its interrupt.
    Cia1,
    /// The C64's CIA 2, the same.
    Cia2,
    /// The C64's SID: register accesses, decoded, and the gates.
    Sid,
    /// The C64's banking: the 6510's port and the VIC-II's bank.
    Bank,
    /// The YM2413 FM synthesizer (the Master System's FM sound unit).
    Fm,
    /// The Amiga's copper: its instructions, and its WAITs while they hold.
    Copper,
    /// The Amiga's blitter: one run per blit.
    Blitter,
    /// The Amiga's custom registers: one point per write.
    Custom,
    /// Paula's audio channels: blocks, DMA on and off, direct-mode words.
    Paula,
    /// The Amiga's CIA-A (level 2: timers, TOD, the overlay, the LED, the fire buttons).
    CiaA,
    /// The Amiga's CIA-B (level 6: timers, TOD, the disk lines).
    CiaB,
    /// The Neo Geo's video chip: its register accesses, decoded, and palette writes.
    Video,
    /// The Neo Geo's sprites: how many are on each line's list, and those dropped.
    Sprites,
    /// The Neo Geo's Z80's bus: its accesses and the ROM windows' banks.
    Z80Bus,
    /// The Neo Geo's commands from the 68000 to the Z80, and the replies.
    SoundCmd,
    /// The YM2610: register writes, decoded, keys and timers.
    Ym2610,
    /// The YM2610's ADPCM: sample ROM reads, starts and ends.
    Adpcm,
    /// The Neo Geo's system latch, bank, watchdog, card and clock chip.
    System,
}

impl Lane {
    pub fn name(&self) -> String {
        match self {
            Lane::If => "IF".into(),
            Lane::Rd => "RD".into(),
            Lane::Alu => "ALU".into(),
            Lane::Mem => "MEM".into(),
            Lane::Wb => "WB".into(),
            Lane::Gte => "GTE".into(),
            Lane::Stall => "stall".into(),
            Lane::Bus => "bus".into(),
            Lane::Dma(n) => format!("DMA{n}"),
            Lane::Irq => "IRQ".into(),
            Lane::Timer(n) => format!("timer{n}"),
            Lane::Gpu => "GPU".into(),
            Lane::GpuFifo => "GPU FIFO".into(),
            Lane::Spu => "SPU".into(),
            Lane::Audio => "Audio".into(),
            Lane::Mdec => "MDEC".into(),
            Lane::Cd => "CD".into(),
            Lane::Pad => "pad".into(),
            Lane::Bios => "BIOS".into(),
            Lane::M68k => "68k".into(),
            Lane::Wait => "wait".into(),
            Lane::Exception => "exception".into(),
            Lane::Vdp => "VDP".into(),
            Lane::Slots => "slots".into(),
            Lane::Fifo => "FIFO".into(),
            Lane::VdpDma => "DMA".into(),
            Lane::Line => "line".into(),
            Lane::Z80 => "Z80".into(),
            Lane::Ym => "YM".into(),
            Lane::Psg => "PSG".into(),
            Lane::Mos6502 => "6502".into(),
            Lane::Ppu => "PPU".into(),
            Lane::PpuDots => "dots".into(),
            Lane::OamDma => "OAM DMA".into(),
            Lane::Dmc => "DMC".into(),
            Lane::Apu => "APU".into(),
            Lane::Mapper => "mapper".into(),
            Lane::Tia => "TIA".into(),
            Lane::Riot => "RIOT".into(),
            Lane::TiaAudio => "TIA audio".into(),
            Lane::Switches => "switches".into(),
            Lane::Speaker => "speaker".into(),
            Lane::Vic => "VIC-II".into(),
            Lane::VicDma => "VIC DMA".into(),
            Lane::Cia1 => "CIA 1".into(),
            Lane::Cia2 => "CIA 2".into(),
            Lane::Sid => "SID".into(),
            Lane::Bank => "bank".into(),
            Lane::Fm => "FM".into(),
            Lane::Copper => "copper".into(),
            Lane::Blitter => "blitter".into(),
            Lane::Custom => "custom".into(),
            Lane::Paula => "Paula".into(),
            Lane::CiaA => "CIA-A".into(),
            Lane::CiaB => "CIA-B".into(),
            Lane::Video => "video".into(),
            Lane::Sprites => "sprites".into(),
            Lane::Z80Bus => "Z80 bus".into(),
            Lane::SoundCmd => "sound cmd".into(),
            Lane::Ym2610 => "YM2610".into(),
            Lane::Adpcm => "ADPCM".into(),
            Lane::System => "system".into(),
        }
    }
    /// The lane of `lanes` called `s`.
    pub fn parse(s: &str, lanes: &[Lane]) -> Option<Lane> {
        lanes.iter().copied().find(|l| l.name() == s)
    }
}

/// Cycles `from..=to` in one lane.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub lane: Lane,
    pub from: u64,
    pub to: u64,
    pub kind: &'static str,
    pub text: String,
    pub key: u64,
}

/// One event.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub lane: Lane,
    pub cycle: u64,
    pub kind: &'static str,
    pub text: String,
}

#[derive(Clone, Default)]
pub struct Trace {
    pub enabled: bool,
    pub runs: Vec<Run>,
    pub points: Vec<Point>,
    open: HashMap<Lane, usize>,
}

impl Trace {
    pub fn on() -> Self {
        Trace { enabled: true, ..Default::default() }
    }

    /// Records that `lane` is doing `kind` (identified by `key`) at `cycle`.
    #[inline]
    pub fn span(&mut self, lane: Lane, cycle: u64, kind: &'static str, key: u64, text: impl FnOnce() -> String) {
        if !self.enabled {
            return;
        }
        if let Some(&i) = self.open.get(&lane) {
            let r = &mut self.runs[i];
            if r.key == key && r.kind == kind && r.to + 1 == cycle {
                r.to = cycle;
                return;
            }
        }
        self.runs.push(Run { lane, from: cycle, to: cycle, kind, text: text(), key });
        self.open.insert(lane, self.runs.len() - 1);
    }

    #[inline]
    pub fn point(&mut self, lane: Lane, cycle: u64, kind: &'static str, text: impl FnOnce() -> String) {
        if self.enabled {
            self.points.push(Point { lane, cycle, kind, text: text() });
        }
    }

    /// Forgets what was recorded, except the last run of each lane, which can still grow: a long
    /// replay can be looked at piece by piece without a run that crosses a piece looking new.
    pub fn keep_open(&mut self) {
        let mut runs = Vec::with_capacity(self.open.len());
        for i in self.open.values_mut() {
            runs.push(std::mem::replace(&mut self.runs[*i], Run { lane: Lane::If, from: 0, to: 0, kind: "", text: String::new(), key: 0 }));
            *i = runs.len() - 1;
        }
        self.runs = runs;
        self.points.clear();
    }
}

/// Runs to draw `from..=to` on `width` pixels: in each lane, runs narrower than a pixel that
/// follow each other closely become one run of kind "many", so a zoomed-out view stays small.
/// `runs` is iterated once per lane and never copied, so it can be a filter over a large trace.
pub fn merge<'a, I>(runs: I, from: u64, to: u64, width: u32) -> Vec<Run>
where
    I: IntoIterator<Item = &'a Run> + Clone,
{
    let pixel = ((to - from + 1) / width.max(1) as u64).max(1);
    let mut lanes: Vec<Lane> = runs.clone().into_iter().map(|r| r.lane).collect();
    lanes.sort();
    lanes.dedup();
    let mut out = vec![];
    for lane in lanes {
        let mut group: Option<(Run, u32)> = None;
        for r in runs.clone().into_iter().filter(|r| r.lane == lane && r.to >= from && r.from <= to) {
            let narrow = r.to - r.from + 1 < pixel;
            match (&mut group, narrow) {
                (Some((g, n)), true) if r.from <= g.to + pixel => {
                    g.to = r.to;
                    *n += 1;
                }
                _ => {
                    if let Some(g) = group.take() {
                        out.push(finish(g));
                    }
                    if narrow {
                        group = Some((r.clone(), 1));
                    } else {
                        out.push(r.clone());
                    }
                }
            }
        }
        if let Some(g) = group {
            out.push(finish(g));
        }
    }
    out
}

fn finish((mut r, n): (Run, u32)) -> Run {
    if n > 1 {
        r.kind = "many";
        r.text = format!("{n} events");
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_with_the_same_key_grows() {
        let mut t = Trace::on();
        for c in 10..15 {
            t.span(Lane::Stall, c, "stall", 3, || "bus owned by DMA".into());
        }
        t.span(Lane::Stall, 15, "stall", 4, || "load".into());
        t.span(Lane::Stall, 17, "stall", 4, || "load".into()); // a gap: a new run
        assert_eq!(t.runs.len(), 3);
        assert_eq!((t.runs[0].from, t.runs[0].to), (10, 14));
        assert_eq!(t.runs[0].text, "bus owned by DMA");
        assert_eq!((t.runs[2].from, t.runs[2].to), (17, 17));
    }

    #[test]
    fn lanes_do_not_mix() {
        let mut t = Trace::on();
        t.span(Lane::If, 1, "instr", 1, || "a".into());
        t.span(Lane::Rd, 2, "instr", 1, || "b".into());
        t.span(Lane::If, 2, "instr", 1, || "a".into());
        assert_eq!(t.runs.len(), 2);
        assert_eq!(t.runs[0].to, 2);
    }

    #[test]
    fn an_off_trace_never_builds_text() {
        let mut t = Trace::default();
        t.span(Lane::Bus, 1, "dma", 0, || panic!("text built"));
        t.point(Lane::Irq, 1, "irq", || panic!("text built"));
        assert!(t.runs.is_empty() && t.points.is_empty());
    }

    #[test]
    fn lane_names_round_trip() {
        let all = crate::psx::lanes();
        for &l in &all {
            assert_eq!(Lane::parse(&l.name(), &all), Some(l));
        }
        assert_eq!(Lane::Dma(2).name(), "DMA2");
        assert_eq!(all[5], Lane::Gte, "after the pipeline");
    }

    #[test]
    fn lanes_are_parsed_within_a_machine() {
        let psx = crate::psx::lanes();
        assert_eq!(Lane::parse("GPU", &psx), Some(Lane::Gpu));
        assert_eq!(Lane::parse("VDP", &psx), None, "not a PlayStation lane");
        let md = [Lane::M68k, Lane::Bus, Lane::Vdp, Lane::VdpDma];
        assert_eq!(Lane::parse("VDP", &md), Some(Lane::Vdp));
        assert_eq!(Lane::parse("DMA", &md), Some(Lane::VdpDma));
        assert_eq!(Lane::parse("bus", &md), Some(Lane::Bus), "shared lanes keep their name");
    }

    #[test]
    fn mega_drive_lane_names() {
        let names: Vec<String> = [
            Lane::M68k,
            Lane::Wait,
            Lane::Exception,
            Lane::Vdp,
            Lane::Slots,
            Lane::Fifo,
            Lane::VdpDma,
            Lane::Line,
            Lane::Z80,
            Lane::Ym,
            Lane::Psg,
        ]
        .iter()
        .map(|l| l.name())
        .collect();
        assert_eq!(names, ["68k", "wait", "exception", "VDP", "slots", "FIFO", "DMA", "line", "Z80", "YM", "PSG"]);
    }

    #[test]
    fn merging_joins_runs_narrower_than_a_pixel() {
        let mut runs = vec![];
        for k in 0..100u64 {
            runs.push(Run { lane: Lane::Gpu, from: k * 10, to: k * 10 + 1, kind: "gp0", text: "x".into(), key: k });
        }
        runs.push(Run { lane: Lane::Gpu, from: 2000, to: 5000, kind: "long", text: "long".into(), key: 0 });
        // 10,000 cycles on 100 pixels: a pixel is 100 cycles
        let m = merge(&runs, 0, 9_999, 100);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].from, m[0].to, m[0].kind), (0, 991, "many"));
        assert_eq!(m[0].text, "100 events");
        assert_eq!(m[1].kind, "long");
    }

    #[test]
    fn keeping_the_open_runs_lets_them_grow() {
        let mut t = Trace::on();
        t.span(Lane::Stall, 1, "stall", 3, || "a".into());
        t.span(Lane::Stall, 2, "stall", 4, || "b".into());
        t.span(Lane::If, 2, "instr", 1, || "c".into());
        t.point(Lane::Irq, 2, "irq", || "d".into());
        t.keep_open();
        assert_eq!(t.runs.len(), 2);
        assert!(t.points.is_empty());
        t.span(Lane::Stall, 3, "stall", 4, || "b".into());
        t.span(Lane::If, 3, "instr", 2, || "e".into());
        let mut runs: Vec<_> = t.runs.iter().map(|r| (r.lane, r.from, r.to)).collect();
        runs.sort();
        assert_eq!(runs, [(Lane::If, 2, 2), (Lane::If, 3, 3), (Lane::Stall, 2, 3)]);
    }
}
