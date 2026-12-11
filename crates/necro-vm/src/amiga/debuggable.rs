//! The Amiga as the debugger's session sees it.

use super::breakpoint::Breakpoint;
use super::timing::{FRAME_H, FRAME_W};
use super::Amiga;
use crate::{Debuggable, Lane};

impl Debuggable for Amiga {
    const TARGET: &'static str = "amiga";
    const CODE_STEP: u32 = 2;
    /// About 14 ms of Amiga time; the events window and the search budget are the PlayStation's.
    const SNAPSHOT_EVERY: u64 = 100_000;
    const EVENTS_MAX: u64 = 500_000;
    const FIND_BUDGET: u64 = crate::timeline::FIND_BUDGET;
    /// 7,093,790 / 161 = 44,061 samples a second.
    const SAMPLE_CYCLES: u64 = super::timing::SAMPLE_TICKS;
    /// The frame buffer, the largest space: 800 x 572 x 2 bytes.
    const MEMORY_MAX: u32 = (FRAME_W * FRAME_H * 2) as u32;
    fn lanes() -> Vec<Lane> {
        super::lanes()
    }
    /// Only A23-A1 go out.
    fn line_key(addr: u32) -> u32 {
        addr & 0xFF_FFFF
    }
    /// "cpu" is the 68000's 24-bit space as `System::peek8` sees it (overlay included, no side
    /// effects); "chip" chip RAM; "rom" the ROM; "custom" the last value written to each register,
    /// big-endian from `custom[]` (512 bytes); "frame" Denise's frame buffer; "slots" Agnus's slot map.
    fn spaces() -> &'static [&'static str] {
        &["cpu", "chip", "rom", "custom", "frame", "slots"]
    }
    fn peek(&self, space: &str, a: u32) -> u8 {
        let mem = match space {
            "cpu" => return self.sys.peek8(a),
            "rom" => return self.sys.rom.get(a as usize).copied().unwrap_or(0),
            "custom" if a < 0x200 => {
                return (self.sys.custom[(a as usize / 2) & 0xFF] >> if a & 1 == 0 { 8 } else { 0 }) as u8
            }
            "chip" => &self.sys.chip,
            "frame" => &self.sys.denise.frame,
            "slots" => &self.sys.agnus.slots,
            _ => return 0,
        };
        mem.bytes().get(a as usize).copied().unwrap_or(0)
    }
    fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        Amiga::state_json(self, line_of)
    }
    /// The list replaces the breakpoints; nothing is always on (`unmapped` only when asked).
    fn set_breakpoints(&mut self, list: &[String]) -> Result<(), String> {
        self.breakpoints = list.iter().map(|s| Breakpoint::parse(s)).collect::<Result<_, _>>()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SSP 80000h, PC FC0010h: nop.
    fn rom() -> Vec<u8> {
        let mut r = vec![0u8; 256 * 1024];
        r[0..8].copy_from_slice(&[0, 8, 0, 0, 0, 0xFC, 0, 0x10]);
        r[0x10..0x12].copy_from_slice(&[0x4E, 0x71]);
        r
    }

    fn peek(m: &Amiga, space: &str, a: u32) -> u8 {
        <Amiga as Debuggable>::peek(m, space, a)
    }

    #[test]
    fn every_space_reads_its_memory() {
        let mut m = Amiga::new(&rom()).unwrap();
        m.sys.chip.write8(0x10, 0xAB);
        assert_eq!(peek(&m, "cpu", 0), 0x00, "the ROM's first long through the overlay");
        assert_eq!(peek(&m, "cpu", 1), 0x08);
        assert_eq!(peek(&m, "cpu", 0x10), 0x4E, "the ROM, not chip RAM, while the overlay is on");
        assert_eq!((peek(&m, "rom", 0), peek(&m, "rom", 1), peek(&m, "rom", 5)), (0, 8, 0xFC), "the ROM");
        m.sys.cia_a.ddra = 3;
        m.sys.cia_a.pra = 2;
        assert!(!m.sys.overlay());
        assert_eq!(peek(&m, "cpu", 0x10), 0xAB, "chip RAM with the overlay off");
        assert_eq!(peek(&m, "cpu", 0xFF00_0010), 0xAB, "24 bits");
        assert_eq!(peek(&m, "chip", 0x10), 0xAB);
        assert_eq!(peek(&m, "cpu", 0xFC_0010), 0x4E, "the ROM at FC0000");
        m.sys.custom[0x180 / 2] = 0x0F00;
        assert_eq!((peek(&m, "custom", 0x180), peek(&m, "custom", 0x181)), (0x0F, 0x00), "big-endian");
        assert_eq!(peek(&m, "custom", 0x200), 0, "past the registers");
        m.sys.denise.frame.write8(5, 0x66);
        m.sys.agnus.slots.write8(7, 0x03);
        assert_eq!(peek(&m, "frame", 5), 0x66);
        assert_eq!(peek(&m, "slots", 7), 0x03);
        assert_eq!(peek(&m, "chip", 512 * 1024), 0, "past the end");
        assert_eq!(peek(&m, "rom", 256 * 1024), 0, "past the end");
        assert_eq!(peek(&m, "frame", Amiga::MEMORY_MAX), 0, "past the end");
        assert_eq!(peek(&m, "nonsense", 0), 0);
        assert_eq!(Amiga::MEMORY_MAX, 915_200);
        assert_eq!(Amiga::line_key(0xFF_FC_0010), 0xFC_0010);
    }

    #[test]
    fn breakpoints_are_replaced_by_the_list() {
        let mut m = Amiga::new(&rom()).unwrap();
        m.set_breakpoints(&["pc:FC0010".to_string(), "blit".to_string()]).unwrap();
        assert_eq!(m.breakpoints, [Breakpoint::Pc(0xFC_0010), Breakpoint::Blit]);
        assert!(m.set_breakpoints(&["nonsense".to_string()]).is_err());
        assert_eq!(m.breakpoints, [Breakpoint::Pc(0xFC_0010), Breakpoint::Blit], "unchanged");
    }
}
