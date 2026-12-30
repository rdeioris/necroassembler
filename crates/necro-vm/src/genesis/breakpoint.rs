//! Breakpoints, checked after every cycle, in the PlayStation's string forms: `pc:000200` breaks
//! when the instruction there retires; `read:FF0000-FF0003` and `write:...` when a bus cycle reads
//! or writes a byte in the range; `irq:N` when the 68000 takes a level N interrupt; `vdpreg:NN`
//! when VDP register NN is written; `dma` when a VDP DMA starts; `unmapped` on an access nothing
//! answers and `tmss` on the VDP touched while TMSS is locked (both always on).
//!
//! The Z80's: `z80pc:0038` when the Z80 instruction there retires (16 bits); `z80int` when the Z80
//! takes an interrupt; `z80bank` when the Z80 accesses the 68000's bus through its bank window
//! (`z80bank:A00000-A0FFFF` when the 68000 address is in the range); `z80step` when the next Z80
//! instruction retires, once: the machine removes it when it hits.
//!
//! The YM2612's: `ymkey` when a sample of the YM2612 keyed an operator of any channel on, `ymkey:N`
//! of channel N (1-6); `ymtimer` when timer A or B overflows, `ymtimer:A` or `ymtimer:B` for one.
//! Both are seen at the end of the sample (144 ticks) they happen in.
//!
//! `return:FFFDFC` when an `rts`, `rtr` or `rte` retires and leaves A7 above $FFFDFC: given A7
//! where a step out starts, the return of the function it is in (a deeper call's return leaves A7
//! at or below it, recursion included). The debugger's Step Out runs to it.
//!
//! The 68000's PC has 32 bits but only A23-A1 go out, and Mega Drive code often runs at $FFxxxx
//! with a PC of $00FFxxxx or $FFFFxxxx: every address here is 24 bits.
//!
//! Work RAM's 64 KB answers all over $E00000-$FFFFFF. `read:` and `write:` compare its addresses
//! as $FF0000-$FFFFFF: an access through a mirror is taken at $FFxxxx (the stop names the address
//! as issued), and a range inside one mirror's 64 KB is read as the same range at $FFxxxx.

use super::Genesis;
use crate::m68k::bus::CpuBus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u32),
    /// Inclusive range.
    Read(u32, u32),
    Write(u32, u32),
    /// An interrupt level, 1-7.
    Irq(u8),
    VdpReg(u8),
    Dma,
    Unmapped,
    Tmss,
    Z80Pc(u16),
    Z80Int,
    /// An inclusive range of 68000 addresses, or any.
    Z80Bank(Option<(u32, u32)>),
    Z80Step,
    /// A channel, 0-5, or any.
    YmKey(Option<u8>),
    /// The timers: bit 0 A, bit 1 B.
    YmTimer(u8),
    /// A return (`rts`, `rtr`, `rte`) that leaves A7 above this (24 bits).
    Return(u32),
}

/// The opcodes of RTS, RTR and RTE.
const RETURNS: [u16; 3] = [0x4E75, 0x4E77, 0x4E73];

const MASK: u32 = 0xFF_FFFF;
/// Where work RAM's mirrors start; `| RAM` moves an address in them onto $FF0000-$FFFFFF.
const RAM: u32 = 0xFF_0000;
const RAM_MIRRORS: u32 = 0xE0_0000;

/// An inclusive range of addresses in work RAM's mirrors as the same range at $FF0000-$FFFFFF;
/// any other range as it is. The end moves with the start, so a range across a mirror's end goes
/// on past $FFFFFF.
fn in_ram((a, b): (u32, u32)) -> (u32, u32) {
    if a >= RAM_MIRRORS {
        (a | RAM, (a | RAM) + (b - a))
    } else {
        (a, b)
    }
}
/// The first autovector: a level N interrupt takes vector 24 + N.
const AUTOVECTOR: u8 = 24;

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s.trim_start_matches("0x").trim_start_matches('$'), 16)
        .map_err(|_| format!("'{s}' is not a hex number"))
}

fn range(s: &str) -> Result<(u32, u32), String> {
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (hex(a)? & MASK, hex(b)? & MASK),
        None => (hex(s)? & MASK, hex(s)? & MASK),
    };
    if a > b {
        return Err(format!("'{s}': the range ends before it starts"));
    }
    // inside one mirror of work RAM: the same range at $FFxxxx
    Ok(if a >= RAM_MIRRORS && a >> 16 == b >> 16 { in_ram((a, b)) } else { (a, b) })
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let level = || arg.parse::<u8>().ok().filter(|n| (1..=7).contains(n));
        let register = || hex(arg).ok().filter(|n| *n <= 0x17).map(|n| n as u8);
        Ok(match kind {
            "pc" => Breakpoint::Pc(hex(arg)? & MASK),
            "read" => range(arg).map(|(a, b)| Breakpoint::Read(a, b))?,
            "write" => range(arg).map(|(a, b)| Breakpoint::Write(a, b))?,
            "irq" => Breakpoint::Irq(level().ok_or_else(|| format!("'{s}': expected a level, 1-7"))?),
            "vdpreg" => Breakpoint::VdpReg(register().ok_or_else(|| format!("'{s}': expected a VDP register, 00-17"))?),
            "dma" if arg.is_empty() => Breakpoint::Dma,
            "unmapped" if arg.is_empty() => Breakpoint::Unmapped,
            "tmss" if arg.is_empty() => Breakpoint::Tmss,
            "z80pc" => {
                let pc = hex(arg)?;
                Breakpoint::Z80Pc(u16::try_from(pc).map_err(|_| format!("'{s}': expected a Z80 address, 0000-FFFF"))?)
            }
            "z80int" if arg.is_empty() => Breakpoint::Z80Int,
            "z80bank" if arg.is_empty() => Breakpoint::Z80Bank(None),
            "z80bank" => Breakpoint::Z80Bank(Some(range(arg)?)),
            "z80step" if arg.is_empty() => Breakpoint::Z80Step,
            "ymkey" if arg.is_empty() => Breakpoint::YmKey(None),
            "ymkey" => {
                let ch = arg.parse::<u8>().ok().filter(|n| (1..=6).contains(n));
                Breakpoint::YmKey(Some(ch.ok_or_else(|| format!("'{s}': expected a YM2612 channel, 1-6"))? - 1))
            }
            "return" => Breakpoint::Return(hex(arg).map_err(|_| format!("'{s}': expected a stack pointer"))? & MASK),
            "ymtimer" => Breakpoint::YmTimer(match arg {
                "" => 3,
                "A" | "a" => 1,
                "B" | "b" => 2,
                _ => return Err(format!("'{s}': expected timer A or B")),
            }),
            _ => {
                return Err(format!(
                    "unknown breakpoint '{s}': expected pc:ADDR, read:A-B, write:A-B, irq:N, vdpreg:NN, dma, unmapped, tmss, z80pc:ADDR, z80int, z80bank, z80bank:A-B, z80step, ymkey, ymkey:N, ymtimer, ymtimer:A, ymtimer:B or return:SP"
                ))
            }
        })
    }

    /// Why it stops at this cycle, if it does.
    pub fn hit(&self, g: &Genesis) -> Option<String> {
        let h = &g.sys.happened;
        let overlaps = |r: Option<(u32, u32)>, lo: u32, hi: u32| {
            r.filter(|&r| {
                let (a, b) = in_ram(r);
                a <= hi && b >= lo
            })
        };
        match *self {
            Breakpoint::Pc(a) => {
                let pc = g.cpu.retired? & MASK;
                (pc == a).then(|| format!("breakpoint at {pc:06X}"))
            }
            Breakpoint::Read(lo, hi) => overlaps(h.read, lo, hi).map(|(a, _)| format!("read at {a:06X}")),
            Breakpoint::Write(lo, hi) => overlaps(h.write, lo, hi).map(|(a, _)| format!("write at {a:06X}")),
            Breakpoint::Irq(level) => match g.cpu.last_exception {
                Some((v, at)) if v == AUTOVECTOR + level => Some(format!("level {level} interrupt taken at {at:06X}")),
                _ => None,
            },
            Breakpoint::VdpReg(n) => (h.vdp_reg == Some(n)).then(|| format!("VDP register {n:02X}h written")),
            Breakpoint::Dma => h.dma.then(|| "VDP DMA started".to_string()),
            Breakpoint::Unmapped => h.unmapped.clone(),
            Breakpoint::Tmss => h.tmss.clone(),
            Breakpoint::Z80Pc(a) => (h.z80_pc? == a).then(|| format!("Z80 breakpoint at ${a:04X}")),
            Breakpoint::Z80Int => h.z80_int.map(|v| format!("Z80 interrupt taken: handler at ${v:04X}")),
            Breakpoint::Z80Bank(r) => {
                let (addr, a, write) = h.z80_bank?;
                let (lo, hi) = r.unwrap_or((0, MASK));
                let (x, _) = in_ram((a, a));
                (x >= lo && x <= hi).then(|| {
                    let what = if write { "write" } else { "read" };
                    format!("Z80 bank window {what} at ${addr:04X}: 68000 address {a:06X}")
                })
            }
            Breakpoint::Z80Step => h.z80_pc.map(|pc| format!("Z80 step: the instruction at ${pc:04X} retired")),
            Breakpoint::YmKey(want) => (0..6u8).filter(|&ch| want.is_none_or(|w| w == ch)).find_map(|ch| {
                let ops = h.ym_key_on >> (ch * 4) & 15;
                (ops != 0).then(|| {
                    let ops: Vec<String> = (0..4).filter(|k| ops >> k & 1 != 0).map(|k| (k + 1).to_string()).collect();
                    format!("YM2612 ch{} key on {}", ch + 1, ops.join(" "))
                })
            }),
            Breakpoint::Return(sp) => {
                let pc = g.cpu.retired? & MASK;
                // the last byte of the free stack: a stack from the very top of RAM ($01000000) is 0 in 24 bits
                let free = g.cpu.a[7].wrapping_sub(1) & MASK;
                (RETURNS.contains(&g.sys.peek(pc)?) && free >= sp).then(|| format!("returned at {pc:06X}"))
            }
            Breakpoint::YmTimer(timers) => [(1, "A"), (2, "B")]
                .iter()
                .find(|(bit, _)| timers & h.ym_overflow & bit != 0)
                .map(|(_, name)| format!("YM2612 timer {name} overflowed")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Stop, Timeline};

    #[test]
    fn parses_every_form() {
        assert_eq!(Breakpoint::parse("pc:000200"), Ok(Breakpoint::Pc(0x200)));
        assert_eq!(Breakpoint::parse("pc:FFFF0100"), Ok(Breakpoint::Pc(0xFF_0100)), "24 bits");
        assert_eq!(Breakpoint::parse("read:FF0000-FF0003"), Ok(Breakpoint::Read(0xFF_0000, 0xFF_0003)));
        assert_eq!(Breakpoint::parse("write:FF0010"), Ok(Breakpoint::Write(0xFF_0010, 0xFF_0010)));
        assert_eq!(Breakpoint::parse("irq:6"), Ok(Breakpoint::Irq(6)));
        assert_eq!(Breakpoint::parse("vdpreg:01"), Ok(Breakpoint::VdpReg(1)));
        assert_eq!(Breakpoint::parse("vdpreg:17"), Ok(Breakpoint::VdpReg(0x17)));
        assert_eq!(Breakpoint::parse("dma"), Ok(Breakpoint::Dma));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
        assert_eq!(Breakpoint::parse("tmss"), Ok(Breakpoint::Tmss));
        assert!(Breakpoint::parse("irq:0").is_err());
        assert!(Breakpoint::parse("irq:8").is_err());
        assert!(Breakpoint::parse("vdpreg:18").is_err());
        assert!(Breakpoint::parse("read:FF0003-FF0000").is_err());
        assert!(Breakpoint::parse("pc:zz").is_err());
        let e = Breakpoint::parse("gp0:28").unwrap_err();
        assert!(e.contains("gp0:28") && e.contains("vdpreg") && e.contains("z80step"), "{e}");
    }

    #[test]
    fn parses_the_z80s_forms() {
        assert_eq!(Breakpoint::parse("z80pc:0038"), Ok(Breakpoint::Z80Pc(0x38)));
        assert_eq!(Breakpoint::parse("z80pc:$FFFF"), Ok(Breakpoint::Z80Pc(0xFFFF)));
        assert_eq!(Breakpoint::parse("z80int"), Ok(Breakpoint::Z80Int));
        assert_eq!(Breakpoint::parse("z80bank"), Ok(Breakpoint::Z80Bank(None)));
        assert_eq!(Breakpoint::parse("z80bank:A00000-A0FFFF"), Ok(Breakpoint::Z80Bank(Some((0xA0_0000, 0xA0_FFFF)))));
        assert_eq!(Breakpoint::parse("z80bank:E01234"), Ok(Breakpoint::Z80Bank(Some((0xFF_1234, 0xFF_1234)))));
        assert_eq!(Breakpoint::parse("z80step"), Ok(Breakpoint::Z80Step));
        let e = Breakpoint::parse("z80pc:10000").unwrap_err();
        assert!(e.contains("z80pc:10000") && e.contains("0000-FFFF"), "{e}");
        assert!(Breakpoint::parse("z80pc:zz").is_err());
        assert!(Breakpoint::parse("z80bank:FF0010-FF0000").is_err());
        assert!(Breakpoint::parse("z80int:1").is_err());
        assert!(Breakpoint::parse("z80step:1").is_err());
    }

    #[test]
    fn the_z80s_breakpoints_look_at_what_the_z80_did() {
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        assert_eq!(Breakpoint::Z80Pc(0x38).hit(&g), None);
        g.sys.happened.z80_pc = Some(0x38);
        assert_eq!(Breakpoint::Z80Pc(0x38).hit(&g), Some("Z80 breakpoint at $0038".into()));
        assert_eq!(Breakpoint::Z80Pc(0x39).hit(&g), None);
        assert!(Breakpoint::Z80Step.hit(&g).is_some());
        assert_eq!(Breakpoint::Z80Int.hit(&g), None);
        g.sys.happened.z80_int = Some(0x38);
        assert_eq!(Breakpoint::Z80Int.hit(&g), Some("Z80 interrupt taken: handler at $0038".into()));
        // a write through the window onto work RAM's mirror at E01234h
        g.sys.happened.z80_bank = Some((0x9234, 0xE0_1234, true));
        let want = Some("Z80 bank window write at $9234: 68000 address E01234".to_string());
        assert_eq!(Breakpoint::Z80Bank(None).hit(&g), want);
        assert_eq!(Breakpoint::parse("z80bank:FF1200-FF12FF").unwrap().hit(&g), want, "work RAM's mirrors");
        assert_eq!(Breakpoint::parse("z80bank:000000-3FFFFF").unwrap().hit(&g), None);
    }

    #[test]
    fn parses_the_ym2612s_forms() {
        assert_eq!(Breakpoint::parse("ymkey"), Ok(Breakpoint::YmKey(None)));
        assert_eq!(Breakpoint::parse("ymkey:1"), Ok(Breakpoint::YmKey(Some(0))));
        assert_eq!(Breakpoint::parse("ymkey:6"), Ok(Breakpoint::YmKey(Some(5))));
        assert_eq!(Breakpoint::parse("ymtimer"), Ok(Breakpoint::YmTimer(3)));
        assert_eq!(Breakpoint::parse("ymtimer:A"), Ok(Breakpoint::YmTimer(1)));
        assert_eq!(Breakpoint::parse("ymtimer:B"), Ok(Breakpoint::YmTimer(2)));
        for bad in ["ymkey:0", "ymkey:7", "ymkey:x"] {
            let e = Breakpoint::parse(bad).unwrap_err();
            assert!(e.contains(bad) && e.contains("1-6"), "{e}");
        }
        let e = Breakpoint::parse("ymtimer:C").unwrap_err();
        assert!(e.contains("ymtimer:C") && e.contains("A or B"), "{e}");
        let e = Breakpoint::parse("ym").unwrap_err();
        assert!(e.contains("ymkey:N") && e.contains("ymtimer:A"), "{e}");
    }

    #[test]
    fn the_ym2612s_breakpoints_look_at_the_sample_just_ended() {
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        assert_eq!(Breakpoint::YmKey(None).hit(&g), None);
        g.sys.happened.ym_key_on = 0xF << 4 | 0b0101 << 20; // ch2 all four, ch6 ops 1 and 3
        assert_eq!(Breakpoint::YmKey(None).hit(&g), Some("YM2612 ch2 key on 1 2 3 4".into()));
        assert_eq!(Breakpoint::YmKey(Some(5)).hit(&g), Some("YM2612 ch6 key on 1 3".into()));
        assert_eq!(Breakpoint::YmKey(Some(0)).hit(&g), None);
        assert_eq!(Breakpoint::YmTimer(3).hit(&g), None);
        g.sys.happened.ym_overflow = 2;
        assert_eq!(Breakpoint::YmTimer(3).hit(&g), Some("YM2612 timer B overflowed".into()));
        assert_eq!(Breakpoint::YmTimer(1).hit(&g), None);
        assert_eq!(Breakpoint::YmTimer(2).hit(&g), Some("YM2612 timer B overflowed".into()));
    }

    /// Run `t` to its next stop, the stop's text and cycle.
    fn next_stop(t: &mut Timeline<Genesis>) -> (String, u64) {
        let Some(Stop::Breakpoint(why)) = t.run(100_000) else { panic!("no stop") };
        (why, t.cycle())
    }

    #[test]
    fn ymkey_stops_at_a_channels_key_on_and_ymtimer_at_an_overflow() {
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        let mut w = |port: u8, reg: u8, v: u8| {
            g.sys.sound.ym.write(port * 2, reg);
            g.sys.sound.ym.write(port * 2 + 1, v);
        };
        w(0, 0x28, 0xF0); // ch1 now
        w(0, 0x26, 0xFE); // timer B: 2 counts, 32 samples
        w(0, 0x24, 0xFC); // timer A: 1024 - 1010 = 14 samples
        w(0, 0x25, 0x02);
        w(0, 0x27, 0x03);
        let mut t = Timeline::new(g);
        t.m.breakpoints = vec![Breakpoint::parse("ymkey:2").unwrap(), Breakpoint::parse("ymtimer:A").unwrap()];
        assert_eq!(next_stop(&mut t), ("YM2612 timer A overflowed".to_string(), 14 * 144));
        // channel 2 keyed on 100 ticks into a sample: operator 4's slot (19) is still to come in
        // it, the others' in the next one; each stop comes at its sample's end
        assert_eq!(t.run(100), None);
        t.m.sys.sound.ym.write(0, 0x28);
        t.m.sys.sound.ym.write(1, 0xF1);
        assert_eq!(next_stop(&mut t), ("YM2612 ch2 key on 4".to_string(), 15 * 144));
        assert_eq!(next_stop(&mut t), ("YM2612 ch2 key on 1 2 3".to_string(), 16 * 144));
        t.m.breakpoints = vec![Breakpoint::parse("ymtimer:B").unwrap()];
        assert_eq!(next_stop(&mut t), ("YM2612 timer B overflowed".to_string(), 32 * 144));
    }

    /// Vectors: SSP FFFE00h, PC 200h; `code` at 200h.
    fn rom(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x400];
        rom[0..8].copy_from_slice(&[0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]);
        rom[0x200..0x200 + code.len()].copy_from_slice(code);
        rom
    }

    #[test]
    fn stops_on_a_write_then_on_a_read_then_on_a_pc() {
        // move.w #$1234,$FFFF0010 ; move.w $FF0010,d0 ; bra.s *
        let code = [0x33, 0xFC, 0x12, 0x34, 0xFF, 0xFF, 0x00, 0x10, 0x30, 0x39, 0x00, 0xFF, 0x00, 0x10, 0x60, 0xFE];
        let mut t = Timeline::new(Genesis::new(&rom(&code)).unwrap());
        t.m.breakpoints = vec![Breakpoint::Write(0xFF_0011, 0xFF_0011)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "write at FF0010", "a word's range overlaps the byte");
        t.m.breakpoints = vec![Breakpoint::Read(0xFF_0000, 0xFF_00FF)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "read at FF0010", "the move to d0 reads before it retires");
        t.m.breakpoints = vec![Breakpoint::parse("pc:208").unwrap(), Breakpoint::Pc(0x20E)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "breakpoint at 000208", "the move to d0 retired");
        t.m.breakpoints.clear();
        assert_eq!(t.run(100), None);
        assert_eq!(t.m.cpu.d[0] & 0xFFFF, 0x1234);
    }

    #[test]
    fn reads_and_writes_through_work_rams_mirrors_match_at_ff0000() {
        assert_eq!(Breakpoint::parse("write:E01234-E01235"), Ok(Breakpoint::Write(0xFF_1234, 0xFF_1235)));
        assert_eq!(Breakpoint::parse("read:E00000-FFFFFF"), Ok(Breakpoint::Read(0xE0_0000, 0xFF_FFFF)));
        assert_eq!(Breakpoint::parse("read:A00000-A0FFFF"), Ok(Breakpoint::Read(0xA0_0000, 0xA0_FFFF)));
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        g.sys.happened.write = Some((0xE0_1234, 0xE0_1235));
        assert_eq!(Breakpoint::Write(0xFF_1234, 0xFF_1234).hit(&g), Some("write at E01234".into()));
        assert_eq!(Breakpoint::parse("write:E81234").unwrap().hit(&g), Some("write at E01234".into()));
        assert_eq!(Breakpoint::Write(0xFF_1236, 0xFF_1237).hit(&g), None);
        g.sys.happened.read = Some((0xFE_FFFE, 0xFF_0001)); // a long across a mirror's end
        assert_eq!(Breakpoint::Read(0xFF_FFFE, 0xFF_FFFF).hit(&g), Some("read at FEFFFE".into()));
        g.sys.happened.read = Some((0xA0_1234, 0xA0_1235)); // the Z80's RAM is not work RAM
        assert_eq!(Breakpoint::Read(0xFF_1234, 0xFF_1235).hit(&g), None);
    }

    #[test]
    fn return_stops_on_the_return_of_the_function_it_started_in() {
        assert_eq!(Breakpoint::parse("return:00FFFDFC"), Ok(Breakpoint::Return(0xFF_FDFC)));
        assert_eq!(Breakpoint::parse("return:FFFFFDFC"), Ok(Breakpoint::Return(0xFF_FDFC)), "24 bits");
        let e = Breakpoint::parse("return:zz").unwrap_err();
        assert!(e.contains("return:zz") && e.contains("stack pointer"), "{e}");
        assert!(Breakpoint::parse("return").is_err());
        // 200: bsr.s f ; 202: nop ; 204: bra.s * ; f, 206: bsr.s g ; 208: rts ; g, 20A: rts
        let code = [0x61, 0x04, 0x4E, 0x71, 0x60, 0xFE, 0x61, 0x02, 0x4E, 0x75, 0x4E, 0x75];
        let mut t = Timeline::new(Genesis::new(&rom(&code)).unwrap());
        t.m.breakpoints = vec![Breakpoint::Pc(0x200)];
        let Some(Stop::Breakpoint(_)) = t.run(1000) else { panic!("no stop") };
        let sp = t.m.cpu.a[7] & MASK;
        assert_eq!(sp, 0xFF_FDFC, "in f: the return address pushed");
        t.m.breakpoints = vec![Breakpoint::Return(sp)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "returned at 000208", "g's return leaves A7 at f's: not f's return");
        assert_eq!(t.m.cpu.a[7] & MASK, 0xFF_FE00);
        assert_eq!(t.run(1000), None, "nothing returns above $FFFE00 after it");
    }

    #[test]
    fn return_stops_with_a_stack_from_the_very_top_of_ram() {
        // 200: bsr.s f ; 202: bra.s * ; f, 204: rts
        let mut rom = rom(&[0x61, 0x02, 0x60, 0xFE, 0x4E, 0x75]);
        rom[0..4].copy_from_slice(&[0x01, 0x00, 0x00, 0x00]);
        let mut t = Timeline::new(Genesis::new(&rom).unwrap());
        t.m.breakpoints = vec![Breakpoint::Return(0xFF_FFFC)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "returned at 000204");
        assert_eq!(t.m.cpu.a[7] & MASK, 0);
    }

    #[test]
    fn a_pc_in_ram_matches_on_24_bits() {
        // jmp $FFFF0000 ; in RAM: bra.s *
        let code = [0x4E, 0xF9, 0xFF, 0xFF, 0x00, 0x00];
        let mut g = Genesis::new(&rom(&code)).unwrap();
        g.sys.ram.write_slice(0, &[0x60, 0xFE]);
        let mut t = Timeline::new(g);
        t.m.breakpoints = vec![Breakpoint::Pc(0xFF_0000)];
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert_eq!(why, "breakpoint at FF0000");
        assert_eq!(t.m.cpu.retired, Some(0xFFFF_0000), "the PC keeps its 32 bits");
    }

    #[test]
    fn unmapped_and_tmss_stop_by_default() {
        // move.w $500000,d0
        let mut t = Timeline::new(Genesis::new(&rom(&[0x30, 0x39, 0x00, 0x50, 0x00, 0x00, 0x60, 0xFE])).unwrap());
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert!(why.contains("read at 500000"), "{why}");
        // move.w $C00004,d0
        let mut t = Timeline::new(Genesis::new(&rom(&[0x30, 0x39, 0x00, 0xC0, 0x00, 0x04, 0x60, 0xFE])).unwrap());
        let Some(Stop::Breakpoint(why)) = t.run(1000) else { panic!("no stop") };
        assert!(why.contains("TMSS"), "{why}");
    }

    #[test]
    fn irq_matches_the_level_of_the_autovector_taken() {
        let mut g = Genesis::new(&rom(&[0x60, 0xFE])).unwrap();
        g.cpu.last_exception = Some((30, 0x200));
        assert_eq!(Breakpoint::Irq(6).hit(&g), Some("level 6 interrupt taken at 000200".into()));
        assert_eq!(Breakpoint::Irq(4).hit(&g), None);
        g.cpu.last_exception = Some((32, 0x200)); // TRAP #0
        assert_eq!(Breakpoint::Irq(6).hit(&g), None);
        g.sys.happened.vdp_reg = Some(1);
        g.sys.happened.dma = true;
        assert!(Breakpoint::VdpReg(1).hit(&g).is_some());
        assert!(Breakpoint::VdpReg(2).hit(&g).is_none());
        assert!(Breakpoint::Dma.hit(&g).is_some());
    }
}
