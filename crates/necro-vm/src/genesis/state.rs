//! The Mega Drive's state at the cursor as JSON, for the debugger's right column: the 68000
//! (`crate::m68k::state::cpu_json`: registers, SR and its flags by name, IRD and IRC, the
//! instruction running and the prefetched one with their source lines, the bus cycle in progress,
//! the wait cause, the exception being processed), the VDP (its 24 registers raw and decoded, the
//! command latch, the FIFO's entries, the DMA in progress, the status, the HV counter, the beam,
//! the pending interrupts), the bus owner (the 68000 or a VDP DMA), the interrupt level on IPL, the
//! Z80's BUSREQ, RESET and bank, the pad and TMSS.
//!
//! Every address and PC is 24 bits, written as 6 hex digits: only A23-A1 go out.

use super::Genesis;
use crate::json::{arr, obj, str};

const MASK: u32 = 0xFF_FFFF;

fn h2(v: u8) -> String {
    format!("\"{v:02X}\"")
}

fn h4(v: u16) -> String {
    format!("\"{v:04X}\"")
}

fn h6(v: u32) -> String {
    format!("\"{:06X}\"", v & MASK)
}

impl Genesis {
    /// The state as a JSON object; `line_of` gives the source file and line of a 24-bit address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let cpu = &self.cpu;
        let sys = &self.sys;
        let vdp = &sys.vdp;
        let cpu_json = crate::m68k::state::cpu_json(cpu, sys, line_of);
        let fifo = arr(vdp
            .fifo
            .entries()
            .into_iter()
            .map(|(code, addr, value)| obj(&[("code", h2(code)), ("addr", h4(addr)), ("value", h4(value))])));
        let dma = match &vdp.dma {
            None => "null".to_string(),
            Some(d) => obj(&[("kind", str(&d.kind_text())), ("source", h6(d.source)), ("left", d.left.to_string())]),
        };
        let vdp_json = obj(&[
            ("regs", arr(vdp.regs.iter().map(|&r| h2(r)))),
            ("decoded", arr(vdp.decoded().iter().map(|s| str(s)))),
            ("pending", vdp.pending.to_string()),
            ("code", h2(vdp.code)),
            ("addr", h4(vdp.addr)),
            ("fifo", fifo),
            ("dma", dma),
            // bits 15-10 are the open bus, as a read sees them
            ("status", h4(sys.open_bus & 0xFC00 | vdp.status_bits())),
            ("hv", h4(vdp.hv())),
            ("h40", vdp.h40().to_string()),
            ("line", vdp.line.to_string()),
            ("pixel", vdp.pixel.to_string()),
            ("vint", vdp.vint_pending.to_string()),
            ("hint", vdp.hint_pending.to_string()),
        ]);
        // a DMA from the 68000's bus holds it while the 68000 has granted it; the Z80 does not run
        // yet, so it never takes the 68000's bus
        let owner = if vdp.wants_bus() && cpu.bus_granted() { "VDP DMA" } else { "68000" };
        let z80 = &sys.z80;
        obj(&[
            ("machine", str("genesis")),
            ("cycle", self.cycle.to_string()),
            ("frame", vdp.frame.to_string()),
            ("scanline", vdp.line.to_string()),
            ("pixel", vdp.pixel.to_string()),
            ("cpu", cpu_json),
            ("busowner", str(owner)),
            ("vdp", vdp_json),
            ("irq", obj(&[("ipl", vdp.ipl().to_string())])),
            (
                "z80",
                obj(&[
                    ("busreq", z80.busreq.to_string()),
                    ("granted", z80.granted.to_string()),
                    ("reset", z80.reset.to_string()),
                    ("bank", h6(z80.bank_address())),
                ]),
            ),
            ("pad", sys.io.pad.to_string()),
            ("tmss", sys.io.tmss_unlocked.to_string()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use crate::genesis::Genesis;
    use crate::{Machine, Trace};

    /// Vectors SSP FFFE00h, PC 200h; from 200h on, `moveq #5,d0` over and over.
    fn moveq_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x800];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        for k in (0x200..0x800).step_by(2) {
            rom[k..k + 2].copy_from_slice(&[0x70, 0x05]);
        }
        rom
    }

    #[test]
    fn the_state_names_the_68000_and_the_vdp() {
        let mut g = Genesis::new(&moveq_rom()).unwrap();
        let mut t = Trace::default();
        for _ in 0..300 {
            g.tick(&mut t);
        }
        let s = g.state_json(&|pc| (pc == 0x200).then(|| ("main.s".to_string(), 3)));
        assert!(s.starts_with("{\"machine\":\"genesis\",") && s.ends_with('}'), "{s}");
        assert!(s.contains("\"ird\":\"7005\""), "{s}");
        assert!(s.contains("\"irc\":\"7005\""), "{s}");
        assert!(s.contains("\"h40\":"), "{s}");
        assert!(s.contains("\"busowner\":\"68000\""), "{s}");
        assert!(s.contains("\"d\":[\"00000005\","), "{s}");
        assert!(
            s.contains("\"a\":[\"00000000\",") && s.contains("\"00FFFE00\"],\"usp\":\"000000\",\"ssp\":\"FFFE00\""),
            "{s}"
        );
        assert!(s.contains("\"sr\":\"2700\",\"flags\":\"S I=7\""), "{s}");
        assert!(s.contains("\"regs\":[\"00\","), "{s}");
        assert!(s.contains("\"decoded\":[\"reg 0 = 00h: "), "{s}");
        assert!(s.contains("\"dma\":null"), "{s}");
        assert!(s.contains("\"z80\":{\"busreq\":false,\"granted\":false,\"reset\":true,\"bank\":\"000000\"}"), "{s}");
        assert!(s.contains("\"pad\":0,\"tmss\":false"), "{s}");
        assert_eq!(s.matches('{').count(), s.matches('}').count());
        assert_eq!(s.matches('[').count(), s.matches(']').count());
    }

    /// The whole state JSON's hash after 5000 clocks of `moveq_rom`.
    const PINNED: u64 = 5241762221186083613;

    #[test]
    fn the_state_json_is_pinned() {
        // the 68000 part moves to m68k/state.rs in this task: not a byte of the Mega Drive's may change
        let mut g = Genesis::new(&moveq_rom()).unwrap();
        let mut t = Trace::default();
        for _ in 0..5000 {
            g.tick(&mut t);
        }
        let s = g.state_json(&|pc| (pc == 0x200).then(|| ("main.s".to_string(), 3)));
        assert_eq!(crate::fnv64(crate::FNV_START, s.as_bytes()), PINNED, "{s}");
    }

    #[test]
    fn the_state_shows_the_source_line_and_the_bus_cycle() {
        let mut g = Genesis::new(&moveq_rom()).unwrap();
        let mut t = Trace::default();
        while g.cpu.opcode().is_none() || g.cpu.current.is_none() {
            g.tick(&mut t);
        }
        let s = g.state_json(&|_| Some(("main.s".to_string(), 7)));
        assert!(
            s.contains("\"instr\":{\"pc\":\"000200\",\"text\":\"moveq #5,d0\",\"file\":\"main.s\",\"line\":7}"),
            "{s}"
        );
        assert!(s.contains("\"bus\":\"fetch.w 000204 (clock "), "{s}");
        assert!(s.contains("\"exception\":null"), "{s}");
        let fresh = Genesis::new(&moveq_rom()).unwrap();
        assert!(fresh.state_json(&|_| None).contains("\"instr\":null"), "reset runs no instruction");
        assert!(fresh.state_json(&|_| None).contains("\"exception\":\"reset\""));
    }

    #[test]
    fn a_branch_to_itself_shows_itself_as_the_next_instruction() {
        // vectors SSP FFFE00h, PC 200h; at 200h: bra.s *
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x202].copy_from_slice(&[0x60, 0xFE]);
        let mut g = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        for _ in 0..200 {
            g.tick(&mut t);
        }
        while !g.cpu.next_latched() {
            g.tick(&mut t);
            assert!(g.cycle() < 400, "the branch never latched its target");
        }
        let s = g.state_json(&|_| Some(("main.s".to_string(), 9)));
        assert!(s.contains("\"instr\":{\"pc\":\"000200\",\"text\":\"bra.s "), "{s}");
        assert!(s.contains("\"next\":{\"pc\":\"000200\",\"file\":\"main.s\",\"line\":9}"), "{s}");
    }
}
