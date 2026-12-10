//! The Mega Drive's state at the cursor as JSON, for the debugger's right column: the 68000
//! (registers, SR and its flags by name, IRD and IRC, the instruction running and the prefetched one
//! with their source lines, the one that retired on this cycle and the address after it, the bus cycle in progress, the wait cause, the exception being
//! processed), the VDP (its 24 registers raw and decoded, the command latch, the FIFO's entries, the
//! DMA in progress, the status, the HV counter, the beam, the pending interrupts), the bus owner
//! (the 68000, a VDP DMA or the Z80's bank window), the interrupt level on IPL, the Z80 (its
//! registers, the instruction running and the next, its INT line, what it waits for, BUSREQ,
//! RESET and the bank), the sound chips (`sound`: the YM2612's registers, timers, LFO, DAC and
//! channels, the PSG's tones and noise), the pad and TMSS.
//!
//! Every address and PC is 24 bits, written as 6 hex digits: only A23-A1 go out.

use super::m68k::bus::{CpuBus, Kind};
use super::m68k::disasm::disasm as m68k_disasm;
use super::m68k::kind_name;
use super::z80::BankAccess;
use super::Genesis;
use crate::json::{arr, hex, obj, str};
use crate::z80::dasm::dasm;
use crate::z80::{flags as z80_flags, Wait};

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

/// SR's set flags by name, and the interrupt mask always: `S I=7 Z`.
fn flags(sr: u16) -> String {
    let mut f = vec![];
    if sr & 0x8000 != 0 {
        f.push("T".to_string());
    }
    if sr & 0x2000 != 0 {
        f.push("S".to_string());
    }
    f.push(format!("I={}", sr >> 8 & 7));
    for (bit, name) in [(4, "X"), (3, "N"), (2, "Z"), (1, "V"), (0, "C")] {
        if sr >> bit & 1 != 0 {
            f.push(name.to_string());
        }
    }
    f.join(" ")
}

impl Genesis {
    /// The state as a JSON object; `line_of` gives the source file and line of a 24-bit address.
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let cpu = &self.cpu;
        let sys = &self.sys;
        let vdp = &sys.vdp;
        let source = |f: &mut Vec<(&str, String)>, pc: u32| {
            if let Some((file, line)) = line_of(pc & MASK) {
                f.push(("file", str(&file)));
                f.push(("line", line.to_string()));
            }
        };
        let running = cpu.opcode().map(|op| (cpu.instr_pc() & MASK, op));
        let instr = match running {
            None => "null".to_string(),
            Some((pc, op)) => {
                let mut f = vec![("pc", h6(pc)), ("text", str(&cpu.instr_text(op, sys)))];
                source(&mut f, pc);
                obj(&f)
            }
        };
        // the instruction in IRD, once the running one's `Ir` has latched it
        let next = if cpu.next_latched() {
            let mut f = vec![("pc", h6(cpu.ird_pc))];
            source(&mut f, cpu.ird_pc);
            obj(&f)
        } else {
            "null".to_string()
        };
        // the instruction that retired on this cycle (where a breakpoint or a step stops), and the
        // address after it, in address order (where a call returns to)
        let retired = match cpu.retired {
            None => "null".to_string(),
            Some(pc) => {
                let pc = pc & MASK;
                let (text, len) = m68k_disasm(pc, &|a| sys.peek(a & MASK).unwrap_or(0));
                let mut f = vec![("pc", h6(pc)), ("text", str(&text)), ("after", h6(pc + len))];
                source(&mut f, pc);
                obj(&f)
            }
        };
        // the cycle's clock: a cycle is 4 clocks, and wait clocks after the third while waiting
        let bus = match cpu.current {
            None => "null".to_string(),
            Some((a, clock)) => {
                let size = if a.byte { "b" } else { "w" };
                let k = clock as u32 + 1;
                let at = if cpu.waiting.is_some() && k >= 3 {
                    format!("clock {k}, waiting")
                } else {
                    format!("clock {k} of 4")
                };
                let what = if a.rmw && a.kind == Kind::Read { "tas" } else { kind_name(a.kind) };
                str(&format!("{what}.{size} {:06X} ({at})", a.addr & MASK))
            }
        };
        // A7 is the active one; the field of the active one is stale
        let (usp, ssp) = if cpu.supervisor() { (cpu.usp, cpu.a[7]) } else { (cpu.a[7], cpu.ssp) };
        let opt = |s: Option<String>| s.map_or_else(|| "null".to_string(), |s| str(&s));
        let cpu_json = obj(&[
            ("d", arr(cpu.d.iter().map(|&v| hex(v)))),
            ("a", arr(cpu.a.iter().map(|&v| hex(v)))),
            ("usp", h6(usp)),
            ("ssp", h6(ssp)),
            ("pc", h6(cpu.pc)),
            ("sr", h4(cpu.sr)),
            ("flags", str(&flags(cpu.sr))),
            ("ird", h4(cpu.ird)),
            ("irc", h4(cpu.irc)),
            ("instr", instr),
            ("next", next),
            ("retired", retired),
            ("bus", bus),
            ("wait", opt(cpu.waiting.map(str::to_string))),
            ("exception", opt(cpu.processing())),
        ]);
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
        // a DMA from the 68000's bus holds it while the 68000 has granted it; the Z80's bank window
        // while it holds it
        let owner = if matches!(sys.z80.bank_access, BankAccess::Holding(_)) {
            if sys.z80.vdp_port {
                "Z80 VDP port"
            } else {
                "Z80 bank window"
            }
        } else if vdp.wants_bus() && cpu.bus_granted() {
            "VDP DMA"
        } else {
            "68000"
        };
        let z80 = &sys.z80;
        let core = &z80.core;
        let z80_wait = match (core.wait, z80.bank_access) {
            (Some(Wait::BusReq), _) => str("busreq"),
            (_, BankAccess::Waiting) => str(&format!("{}: the 68000's bus cycle", z80.bus_via())),
            (_, BankAccess::Holding(_)) => str(&format!("{}: wait states", z80.bus_via())),
            (Some(Wait::Bus), _) => str("wait"),
            _ => "null".to_string(),
        };
        // the instruction after the one running, in address order
        let next_pc = core.instr_pc().wrapping_add(dasm(|a| sys.z80_peek(a), core.instr_pc()).1);
        let z80_json = obj(&[
            ("af", h4(core.af)),
            ("bc", h4(core.bc)),
            ("de", h4(core.de)),
            ("hl", h4(core.hl)),
            ("af2", h4(core.af2)),
            ("bc2", h4(core.bc2)),
            ("de2", h4(core.de2)),
            ("hl2", h4(core.hl2)),
            ("ix", h4(core.ix)),
            ("iy", h4(core.iy)),
            ("sp", h4(core.sp)),
            ("pc", h4(core.pc)),
            ("i", h2(core.i)),
            ("r", h2(core.r)),
            ("im", core.im.to_string()),
            ("iff1", core.iff1.to_string()),
            ("iff2", core.iff2.to_string()),
            ("memptr", h4(core.memptr)),
            ("flags", str(&z80_flags(core.f()))),
            ("halted", core.halted.to_string()),
            ("instr", obj(&[("pc", h4(core.instr_pc())), ("text", str(&sys.z80_instr_text()))])),
            (
                "next",
                obj(&[
                    ("pc", h4(next_pc)),
                    ("text", str(&format!("${next_pc:04X} {}", dasm(|a| sys.z80_peek(a), next_pc).0))),
                ]),
            ),
            ("int", vdp.z80_int().to_string()),
            ("wait", z80_wait),
            ("busreq", z80.busreq.to_string()),
            ("granted", z80.granted.to_string()),
            ("reset", z80.reset.to_string()),
            ("bank", h6(z80.bank_address())),
        ]);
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
            ("z80", z80_json),
            ("sound", sys.sound.state_json()),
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
        assert!(s.contains("\"z80\":{\"af\":\"FFFF\",\"bc\":\"FFFF\","), "{s}");
        assert!(s.contains("\"pc\":\"0000\",\"i\":\"00\",\"r\":\"00\",\"im\":0,\"iff1\":false"), "{s}");
        assert!(s.contains("\"instr\":{\"pc\":\"0000\",\"text\":\"$0000 NOP\"},\"next\":{\"pc\":\"0001\""), "{s}");
        assert!(
            s.contains(
                "\"int\":false,\"wait\":null,\"busreq\":false,\"granted\":false,\"reset\":true,\"bank\":\"000000\"}"
            ),
            "{s}"
        );
        assert!(s.contains("\"pad\":0,\"tmss\":false"), "{s}");
        assert!(s.contains("\"reset\":true,\"bank\":\"000000\"},\"sound\":{\"ym\":{\"regs\":[[\"00\","), "{s}");
        for key in ["addr", "busy", "timers", "lfo", "ch3mode", "dac", "channels", "operators", "psg", "tones", "noise"]
        {
            assert!(s.contains(&format!("\"{key}\":")), "{key} in {s}");
        }
        assert!(s.contains("\"latch\":\"00\"}},\"pad\":0"), "{s}");
        assert_eq!(s.matches('{').count(), s.matches('}').count());
        assert_eq!(s.matches('[').count(), s.matches(']').count());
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

    #[test]
    fn the_state_names_the_instruction_that_retired_and_what_follows_it() {
        // vectors SSP FFFE00h, PC 200h; at 200h: moveq #5,d0; bsr.w 208h (4 bytes); at 206h bra.s *
        let mut rom = moveq_rom();
        rom[0x202..0x206].copy_from_slice(&[0x61, 0x00, 0x00, 0x04]);
        rom[0x206..0x208].copy_from_slice(&[0x60, 0xFE]);
        let mut g = Genesis::new(&rom).unwrap();
        let mut t = Trace::default();
        assert!(g.state_json(&|_| None).contains("\"retired\":null"), "nothing has retired at reset");
        while g.cpu.retired != Some(0x202) {
            g.tick(&mut t);
            assert!(g.cycle() < 400, "the bsr never retired");
        }
        let s = g.state_json(&|pc| (pc == 0x202).then(|| ("main.s".to_string(), 4)));
        assert!(
            s.contains("\"retired\":{\"pc\":\"000202\",\"text\":\"bsr.w $000208\",\"after\":\"000206\",\"file\":\"main.s\",\"line\":4}"),
            "{s}"
        );
    }
}
