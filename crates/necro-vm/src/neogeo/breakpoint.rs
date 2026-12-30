//! Breakpoints, checked after every tick, in the other machines' string forms (hex numbers, an optional `$`
//! or `0x`):
//!
//! - `pc:000200`: the 68000 instruction there retired, whatever bank it came from; `rom:100200`: the one at
//!   that offset of the P ROM (the gutter's breakpoints).
//! - `read:100000-1000FF`, `write:...`: a bus cycle reads or writes a byte in the range, by the address as
//!   issued (a mirror is its own address).
//! - `irq:1` to `irq:3`: the 68000 takes that level's interrupt (1 the blank, 2 the timer, 3 the reset's).
//! - `exception`: it takes a bus or address error, an illegal instruction, a division by zero and the like.
//! - `unmapped`: an access nothing answers. On by default.
//! - `vram:8200-83FF`: a VRAM word in the range written. `vramfast`: a VRAM access sooner than SNK allows. On
//!   by default. `lspcreg:06`: a register of the video chip written, by its offset from $3C0000.
//! - `spriteoverflow`: more than 96 sprites on a line of the picture. `timer`: the timer reached zero.
//! - `bank`: the P ROM's bank chosen. `latch:SHADOW`: a register of the system latch written.
//! - `watchdog`: the watchdog ran out; the machine resets on the next clock. On by default.
//! - `bios:SYSTEM_IO`: that call of the system ROM started.
//! - `z80pc:0066`: the Z80 instruction there retired. `z80read:F800-FFFF`, `z80write:...`: it reads (opcodes
//!   apart) or writes a byte there. `z80bank`: it chooses a window's bank. `nmi`: it takes a command's NMI.
//! - `soundcmd`, `soundcmd:03`: the 68000 writes a command, or that one. `reply`: the Z80 replies.
//! - `fmkey`, `fmkey:2`: a sample of the YM2610 keyed operators of any FM channel on, or of that one (1-4).
//!   `adpcma`, `adpcma:6`: an ADPCM-A channel is started (1-6). `adpcmb`: ADPCM-B is.
//! - `sampleend`, `sampleend:7`: an ADPCM channel ends (1-6, 7 for ADPCM-B), or starts over.
//! - `ymreg:028`: a register of the YM2610 written: its half, 0 or 1, and its number.
//! - `z80step`: the next Z80 instruction retired, once.
//! - `return:10F2F0`: an `rts`, `rtr` or `rte` that leaves A7 above that (Step Out). `step`: the next 68000
//!   instruction retired, once.

use super::system::CALLS;
use super::ym2610::FM_CHANNELS;
use super::{latch, NeoGeo};
use crate::chips::opn::text::operators;
use crate::m68k::bus::CpuBus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u32),
    Rom(u32),
    /// Inclusive ranges.
    Read(u32, u32),
    Write(u32, u32),
    Irq(u8),
    Exception,
    Unmapped,
    Vram(u16, u16),
    VramFast,
    LspcReg(u8),
    SpriteOverflow,
    Timer,
    Bank,
    /// Its number in `latch::NAMES`.
    Latch(u8),
    Watchdog,
    /// The call's place in `CALLS`.
    Bios(u8),
    Z80Pc(u16),
    Z80Read(u16, u16),
    Z80Write(u16, u16),
    Z80Bank,
    Nmi,
    SoundCmd(Option<u8>),
    Reply,
    /// FM channels 0-3.
    FmKey(Option<u8>),
    /// Channels 0-5.
    AdpcmA(Option<u8>),
    AdpcmB,
    /// By bit of the end flags.
    SampleEnd(Option<u8>),
    YmReg(u16),
    Z80Step,
    Return(u32),
    Step,
}

const FORMS: &str = "pc:ADDR, rom:OFFSET, read:A-B, write:A-B, irq:N, exception, unmapped, vram:A-B, vramfast, \
lspcreg:NN, spriteoverflow, timer, bank, latch:NAME, watchdog, bios:NAME, \
z80pc:ADDR, z80read:A-B, z80write:A-B, z80bank, nmi, soundcmd:NN, reply, fmkey:N, adpcma:N, adpcmb, sampleend:N, \
ymreg:PNN, z80step, return:SP or step";

const MASK: u32 = 0xFF_FFFF;
/// The opcodes of RTS, RTR and RTE.
const RETURNS: [u16; 3] = [0x4E75, 0x4E77, 0x4E73];
/// The first autovector: a level N interrupt takes vector 24 + N.
const AUTOVECTOR: u8 = 24;
/// The exceptions a faulty program takes, by vector.
const FAULTS: [(u8, &str); 9] = [
    (2, "bus error"),
    (3, "address error"),
    (4, "illegal instruction"),
    (5, "division by zero"),
    (6, "CHK"),
    (7, "TRAPV"),
    (8, "privilege violation"),
    (10, "line A instruction"),
    (11, "line F instruction"),
];

fn hex(s: &str) -> Result<u32, String> {
    u32::from_str_radix(s.trim_start_matches("0x").trim_start_matches('$'), 16)
        .map_err(|_| format!("'{s}' is not a hex number"))
}

fn range(s: &str, last: u32) -> Result<(u32, u32), String> {
    let (a, b) = s.split_once('-').unwrap_or((s, s));
    let (a, b) = (hex(a)?, hex(b)?);
    if a > b || b > last {
        return Err(format!("'{s}': expected a range up to {last:X}, its start first"));
    }
    Ok((a, b))
}

impl Breakpoint {
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        use Breakpoint::*;
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let named = |names: &mut dyn Iterator<Item = &'static str>| -> Result<u8, String> {
            let names: Vec<&str> = names.collect();
            names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(arg))
                .map(|n| n as u8)
                .ok_or_else(|| format!("'{s}': expected one of {}", names.join(", ")))
        };
        let plain = [
            ("exception", Exception),
            ("unmapped", Unmapped),
            ("vramfast", VramFast),
            ("spriteoverflow", SpriteOverflow),
            ("timer", Timer),
            ("bank", Bank),
            ("watchdog", Watchdog),
            ("z80bank", Z80Bank),
            ("nmi", Nmi),
            ("soundcmd", SoundCmd(None)),
            ("reply", Reply),
            ("fmkey", FmKey(None)),
            ("adpcma", AdpcmA(None)),
            ("adpcmb", AdpcmB),
            ("sampleend", SampleEnd(None)),
            ("z80step", Z80Step),
            ("step", Step),
        ];
        // a channel counted from 1
        let channel = |last: u8| match arg.parse::<u8>() {
            Ok(n) if (1..=last).contains(&n) => Ok(n - 1),
            _ => Err(format!("'{s}': expected a channel, 1-{last}")),
        };
        if let Some((_, b)) = plain.iter().find(|(n, _)| *n == s) {
            return Ok(*b);
        }
        Ok(match kind {
            "pc" => Pc(hex(arg)? & MASK),
            "rom" => Rom(hex(arg)?),
            "read" => range(arg, MASK).map(|(a, b)| Read(a, b))?,
            "write" => range(arg, MASK).map(|(a, b)| Write(a, b))?,
            "irq" => match arg {
                "1" | "2" | "3" => Irq(arg.as_bytes()[0] - b'0'),
                _ => return Err(format!("'{s}': expected a level, 1-3")),
            },
            "vram" => range(arg, 0xFFFF).map(|(a, b)| Vram(a as u16, b as u16))?,
            "lspcreg" => match hex(arg)? {
                r if r <= 0xE && r & 1 == 0 => LspcReg(r as u8),
                _ => return Err(format!("'{s}': expected a register's offset, 00-0E and even")),
            },
            "latch" => Latch(named(&mut latch::NAMES.into_iter())?),
            "bios" => Bios(named(&mut CALLS.iter().map(|c| c.0))?),
            "z80pc" => Z80Pc(range(arg, 0xFFFF)?.0 as u16),
            "z80read" => range(arg, 0xFFFF).map(|(a, b)| Z80Read(a as u16, b as u16))?,
            "z80write" => range(arg, 0xFFFF).map(|(a, b)| Z80Write(a as u16, b as u16))?,
            "soundcmd" => SoundCmd(Some(range(arg, 0xFF)?.0 as u8)),
            "fmkey" => FmKey(Some(channel(4)?)),
            "adpcma" => AdpcmA(Some(channel(6)?)),
            "sampleend" => SampleEnd(Some(channel(7)?)),
            "ymreg" => YmReg(range(arg, 0x1FF)?.0 as u16),
            "return" => Return(hex(arg)? & MASK),
            _ => return Err(format!("unknown breakpoint '{s}': expected {FORMS}")),
        })
    }

    /// Why it stops at this tick, if it does.
    pub fn hit(&self, m: &NeoGeo) -> Option<String> {
        let h = &m.sys.happened;
        let ev = &m.sys.lspc.events;
        let ym = &m.sys.ym.events;
        let retired = || m.cpu.retired.map(|pc| pc & MASK);
        let overlaps = |r: Option<(u32, u32)>, lo, hi| r.filter(|&(a, b)| a <= hi && b >= lo).map(|r| r.0);
        match *self {
            Breakpoint::Pc(a) => retired().filter(|&pc| pc == a).map(|pc| format!("breakpoint at {pc:06X}")),
            Breakpoint::Rom(o) => {
                let pc = retired()?;
                (m.sys.cart.offset(pc)? == o as usize)
                    .then(|| format!("breakpoint at {pc:06X}, offset {o:06X} of the P ROM"))
            }
            Breakpoint::Read(a, b) => overlaps(h.read, a, b).map(|a| format!("read at {a:06X}")),
            Breakpoint::Write(a, b) => overlaps(h.write, a, b).map(|a| format!("write at {a:06X}")),
            Breakpoint::Irq(level) => match m.cpu.last_exception {
                Some((v, at)) if v == AUTOVECTOR + level => Some(format!("level {level} interrupt taken at {at:06X}")),
                _ => None,
            },
            Breakpoint::Exception => {
                let (v, at) = m.cpu.last_exception?;
                let (_, name) = FAULTS.iter().find(|f| f.0 == v)?;
                Some(format!("{name} at {at:06X}"))
            }
            Breakpoint::Unmapped => h.unmapped.clone(),
            Breakpoint::Vram(a, b) => ev.vram.filter(|v| (a..=b).contains(v)).map(|v| format!("VRAM ${v:04X} written")),
            Breakpoint::VramFast => ev.too_soon.clone(),
            Breakpoint::LspcReg(r) => (ev.reg? == r).then(|| format!("video register $3C00{r:02X} written")),
            Breakpoint::SpriteOverflow => ev.overflow.map(|(raster, n)| {
                let line = raster - super::timing::FIRST_VISIBLE;
                format!("{} sprites on picture line {line}: {n} dropped", 96 + n)
            }),
            Breakpoint::Timer => ev.timer.then(|| "the timer reached zero".to_string()),
            Breakpoint::Bank => h.bank.map(|b| format!("P ROM bank {} at $200000", b + 1)),
            Breakpoint::Latch(n) => (h.latch? == n).then(|| format!("REG_{} written", latch::NAMES[n as usize])),
            Breakpoint::Watchdog => h
                .watchdog
                .then(|| "the watchdog ran out: REG_DIPSW wasn't written in time; the next clock resets".into()),
            Breakpoint::Bios(n) => {
                let (name, at) = CALLS[n as usize];
                (retired()? == at).then(|| format!("system call {name}"))
            }
            Breakpoint::Z80Pc(a) => (h.z80_pc? == a).then(|| format!("Z80 breakpoint at ${a:04X}")),
            Breakpoint::Z80Read(a, b) => {
                h.z80_read.filter(|v| (a..=b).contains(v)).map(|v| format!("the Z80 read ${v:04X}"))
            }
            Breakpoint::Z80Write(a, b) => {
                h.z80_write.filter(|v| (a..=b).contains(v)).map(|v| format!("the Z80 wrote ${v:04X}"))
            }
            Breakpoint::Z80Bank => h.z80_bank.map(|n| {
                let (start, _) = super::z80bus::WINDOWS[n as usize];
                format!("the Z80 chose bank {} at ${start:04X}", m.sys.z80.banks[n as usize])
            }),
            Breakpoint::Nmi => h.nmi.then(|| format!("the Z80 took the NMI of command ${:02X}", m.sys.z80.command)),
            Breakpoint::SoundCmd(want) => {
                h.command.filter(|v| want.is_none_or(|w| w == *v)).map(|v| format!("command ${v:02X} to the Z80"))
            }
            Breakpoint::Reply => h.reply.map(|v| format!("the Z80 replied ${v:02X}")),
            Breakpoint::FmKey(want) => (0..4u8).filter(|&n| want.is_none_or(|w| w == n)).find_map(|n| {
                let ops = ym.fm_keys >> (FM_CHANNELS[n as usize] * 4) & 15;
                (ops != 0).then(|| format!("FM {} key on {}", n + 1, operators(ops)))
            }),
            Breakpoint::AdpcmA(want) => (0..6u8)
                .find(|&n| ym.adpcm_a >> n & 1 != 0 && want.is_none_or(|w| w == n))
                .map(|n| format!("ADPCM-A {} started", n + 1)),
            Breakpoint::AdpcmB => ym.adpcm_b.then(|| "ADPCM-B started".to_string()),
            Breakpoint::SampleEnd(want) => {
                // 7 is ADPCM-B, bit 7
                let bit = |n: u8| if n == 6 { 7 } else { n };
                let n = (0..7u8).find(|&n| ym.ended >> bit(n) & 1 != 0 && want.is_none_or(|w| w == n))?;
                Some(if n == 6 { "ADPCM-B ended".into() } else { format!("ADPCM-A {} ended", n + 1) })
            }
            Breakpoint::YmReg(r) => (ym.reg? == r)
                .then(|| format!("YM2610 register ${:02X} of {} written", r as u8, ["A", "B"][(r >> 8) as usize])),
            Breakpoint::Z80Step => h.z80_pc.map(|pc| format!("Z80 step: the instruction at ${pc:04X} retired")),
            Breakpoint::Return(sp) => {
                let pc = retired()?;
                let a7 = m.cpu.a[7] & MASK;
                (RETURNS.contains(&m.sys.peek(pc)?) && a7 > sp).then(|| format!("returned at {pc:06X}"))
            }
            Breakpoint::Step => retired().map(|pc| format!("step: the instruction at {pc:06X} retired")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_form() {
        use Breakpoint::*;
        for (s, b) in [
            ("pc:000200", Pc(0x200)),
            ("pc:FF000200", Pc(0x200)),
            ("rom:100200", Rom(0x10_0200)),
            ("read:100000-1000FF", Read(0x10_0000, 0x10_00FF)),
            ("write:$100010", Write(0x10_0010, 0x10_0010)),
            ("irq:1", Irq(1)),
            ("exception", Exception),
            ("unmapped", Unmapped),
            ("vram:8200-83FF", Vram(0x8200, 0x83FF)),
            ("vramfast", VramFast),
            ("lspcreg:06", LspcReg(6)),
            ("spriteoverflow", SpriteOverflow),
            ("timer", Timer),
            ("bank", Bank),
            ("latch:shadow", Latch(8)),
            ("latch:PALBANK0", Latch(7)),
            ("watchdog", Watchdog),
            ("bios:SYSTEM_INT1", Bios(0)),
            ("return:10F2F0", Return(0x10_F2F0)),
            ("z80pc:$0066", Z80Pc(0x66)),
            ("z80read:F800-FFFF", Z80Read(0xF800, 0xFFFF)),
            ("z80write:F800", Z80Write(0xF800, 0xF800)),
            ("z80bank", Z80Bank),
            ("nmi", Nmi),
            ("soundcmd", SoundCmd(None)),
            ("soundcmd:03", SoundCmd(Some(3))),
            ("reply", Reply),
            ("fmkey", FmKey(None)),
            ("fmkey:4", FmKey(Some(3))),
            ("adpcma:1", AdpcmA(Some(0))),
            ("adpcmb", AdpcmB),
            ("sampleend:7", SampleEnd(Some(6))),
            ("ymreg:128", YmReg(0x128)),
            ("z80step", Z80Step),
            ("step", Step),
        ] {
            assert_eq!(Breakpoint::parse(s), Ok(b), "{s}");
        }
        for s in [
            "pc:zz",
            "irq:4",
            "read:2-1",
            "vram:0-10000",
            "lspcreg:07",
            "lspcreg:10",
            "latch:NOPE",
            "bios:",
            "step:1",
            "z80pc:10000",
            "soundcmd:100",
            "fmkey:5",
            "adpcma:0",
            "sampleend:8",
            "ymreg:200",
            "dma",
        ] {
            assert!(Breakpoint::parse(s).unwrap_err().contains(s.split(':').next_back().unwrap()), "{s}");
        }
    }
}
