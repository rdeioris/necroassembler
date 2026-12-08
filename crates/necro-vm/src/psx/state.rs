//! The machine's state at the cursor as JSON, for the debugger's right column: registers, COP0,
//! the GTE (its 64 registers by name, FLAG's set bits by name, the cycles it stays busy and the
//! command keeping it busy), the 5 pipeline stages (instruction, source line or BIOS symbol, stall
//! cause), the bus owner, the write buffer, interrupts, timers, DMA, GPUSTAT and the SPU
//! (control, volumes, transfer, the 24 voices).

use super::bus::Owner;
use super::cpu::decode::{disasm, REG};
use super::cpu::gte::{describe, NAMES as GTE_NAMES};
use super::cpu::STAGES;
use super::dma::NAMES as DMA_NAMES;
use super::Psx;
use crate::json::{arr, hex, obj, str};

impl Psx {
    pub fn state_json(&self, line_of: &dyn Fn(u32) -> Option<(String, u32)>) -> String {
        let cpu = &self.cpu;
        let sys = &self.sys;
        let regs = arr(cpu.regs.iter().map(|&r| hex(r)));
        let named = obj(&REG.iter().zip(cpu.regs.iter()).map(|(n, &v)| (*n, hex(v))).collect::<Vec<_>>());
        let stages = arr(cpu.stages.iter().enumerate().map(|(k, s)| match s {
            None => obj(&[("stage", str(STAGES[k]))]),
            Some(s) => {
                let mut f = vec![
                    ("stage", str(STAGES[k])),
                    ("pc", hex(s.pc)),
                    ("text", str(&disasm(s.pc, s.word))),
                    ("delay", s.delay.to_string()),
                ];
                match line_of(s.pc) {
                    Some((file, line)) => {
                        f.push(("file", str(&file)));
                        f.push(("line", line.to_string()));
                    }
                    None => {
                        if let Some(l) = self.symbols.name_of(s.pc) {
                            f.push(("label", str(&l)));
                        }
                    }
                }
                obj(&f)
            }
        }));
        let bus = match sys.owner {
            Owner::Idle => "idle".to_string(),
            Owner::Cpu => "CPU".to_string(),
            Owner::Dma(n) => format!("DMA{n} ({})", DMA_NAMES[n as usize]),
        };
        let wbuf = arr(cpu.wbuf.entries().map(|e| obj(&[("addr", hex(e.addr)), ("value", hex(e.value)), ("size", e.size.to_string())])));
        let timers = arr(sys.timers.t.iter().map(|t| obj(&[("value", hex(t.value)), ("mode", hex(t.mode)), ("target", hex(t.target))])));
        let dma = arr(sys.dma.ch.iter().map(|c| obj(&[("madr", hex(c.madr)), ("bcr", hex(c.bcr)), ("chcr", hex(c.chcr))])));
        let stall = cpu.stall_now.map(|s| str(s.text())).unwrap_or("null".into());
        let halted = self.halted.as_deref().map(str).unwrap_or("null".into());
        let g = &cpu.gte;
        let gte = obj(&[
            ("regs", obj(&GTE_NAMES.iter().enumerate().map(|(k, n)| (*n, hex(g.read(k as u32)))).collect::<Vec<_>>())),
            ("flag", arr(g.flags().into_iter().map(str))),
            ("busy", g.busy().to_string()),
            ("op", if g.busy() > 0 { str(&describe(g.op())) } else { "null".into() }),
        ]);
        obj(&[
            ("machine", str("psx")),
            ("cycle", sys.cycle.to_string()),
            ("frame", sys.video.frame.to_string()),
            ("scanline", sys.video.line.to_string()),
            ("pc", hex(cpu.pc)),
            ("regs", regs),
            ("named", named),
            ("hi", hex(cpu.hi)),
            ("lo", hex(cpu.lo)),
            (
                "cop0",
                obj(&[
                    ("sr", hex(cpu.cop0.sr)),
                    ("cause", hex(cpu.cop0.cause)),
                    ("epc", hex(cpu.cop0.epc)),
                    ("badvaddr", hex(cpu.cop0.badvaddr)),
                ]),
            ),
            ("gte", gte),
            ("stages", stages),
            ("stall", stall),
            ("bus", str(&bus)),
            ("wbuf", wbuf),
            ("irq", obj(&[("stat", hex(sys.irq.stat)), ("mask", hex(sys.irq.mask))])),
            ("timers", timers),
            ("dma", obj(&[("dpcr", hex(sys.dma.dpcr)), ("dicr", hex(sys.dma.dicr)), ("ch", dma)])),
            ("gpustat", hex(sys.gpu.stat(&sys.video))),
            ("gpu", sys.gpu.state_json()),
            ("spu", sys.spu.state_json()),
            ("pad", sys.pad.buttons.to_string()),
            ("bios", self.bios_mode.to_string()),
            ("sideloaded", self.sideloaded.to_string()),
            ("halted", halted),
        ])
    }
}

#[cfg(test)]
mod tests {
    use crate::psx::exe::tests::exe_bytes;
    use crate::psx::Psx;
    use crate::{Machine, Trace};

    #[test]
    fn the_state_names_stages_registers_and_lines() {
        let code: Vec<u8> = [0x2408_0005u32, 0x1000_FFFF, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &code), None).unwrap();
        let mut t = Trace::default();
        for _ in 0..60 {
            p.tick(&mut t);
        }
        let s = p.state_json(&|pc| (pc == 0x8001_0000).then(|| ("main.s".to_string(), 3)));
        assert!(s.starts_with("{\"machine\":\"psx\",") && s.ends_with('}'), "the view picks its panels by it");
        assert!(s.contains("\"regs\":[\"00000000\",\"00000000\""), "{s}");
        assert!(s.contains("\"t0\":\"00000005\""), "{s}");
        assert!(s.contains("\"stage\":\"IF\""));
        assert!(s.contains("\"gpustat\":"));
        assert!(s.contains("\"gpu\":{\"env\":"));
        assert!(s.contains("\"timers\":["));
        assert!(s.contains("\"bus\":"));
        let first = p.state_json(&|_| Some(("main.s".to_string(), 3)));
        assert!(first.contains("\"file\":\"main.s\",\"line\":3"), "{first}");
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }

    #[test]
    fn the_state_shows_the_spu() {
        let code: Vec<u8> = [0x1000_FFFFu32, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &code), None).unwrap();
        let mut t = Trace::default();
        p.sys.spu.write(0x1AA, 0xC000, 0, &mut t);
        let s = p.state_json(&|_| None);
        assert!(s.contains("\"spu\":{\"cnt\":\"0000C000\""), "{s}");
        assert!(s.contains("\"cntbits\":[\"enable\",\"unmute\"]"), "{s}");
        assert_eq!(s.matches("\"phase\":\"off\"").count(), 24);
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }

    #[test]
    fn the_state_shows_the_gte() {
        let code: Vec<u8> = [0x1000_FFFFu32, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut p = Psx::new(&exe_bytes(0x8001_0000, 0x8001_0000, &code), None).unwrap();
        let idle = p.state_json(&|_| None);
        assert!(idle.contains("\"gte\":{\"regs\":{\"vxy0\":\"00000000\""), "{idle}");
        assert!(idle.contains("\"lzcr\":\"00000020\"") && idle.contains("\"flag\":\"00000000\""), "{idle}");
        assert!(idle.contains("\"flag\":[],\"busy\":0,\"op\":null"), "{idle}");
        p.cpu.gte.command(0x0008_0030); // RTPT with every register 0: H >= 2 * SZ3
        let busy = p.state_json(&|_| None);
        assert!(busy.contains("\"flag\":[\"error\",\"divide\"],\"busy\":23,\"op\":\"RTPT sf=1 lm=0\""), "{busy}");
        assert_eq!(busy.matches('{').count(), busy.matches('}').count());
    }
}
