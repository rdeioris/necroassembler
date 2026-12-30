//! Breakpoints, checked after every tick, in the other machines' string forms (hex numbers, an
//! optional `$` or `0x`):
//!
//! - `pc:0038`: the Z80 instruction at that address retired, whatever bank it came from.
//! - `rom:01A2C0`: an instruction whose opcode was fetched from that ROM offset retired: one
//!   instruction of one bank (the gutter's breakpoints, `lineBreak: "rom"` in the description).
//! - `read:C000-C0FF`, `write:C000-C0FF` (or one address): a memory read or write in the range, by
//!   the Z80 address as issued (a RAM mirror at $E000-$FFFF is its own address). A read is any
//!   read but an opcode fetch: operands, data, the stack.
//! - `in:BE`, `in:7E-7F`, `out:BF`, `out:F0-F1`: an I/O read or write of a port in the range, by
//!   the port's low byte (what the Master System decodes).
//! - `int`: the Z80 took INT (its processing ended, at the handler); `nmi`: it took NMI (Pause).
//! - `vdpint:frame`, `vdpint:line`: the VDP raised that interrupt, enabled or not.
//! - `vdpreg:01`: VDP register 1 written (00-0A, hex).
//! - `vdplost`: a VDP data port access was lost (it came while the one before waited for its
//!   slot). On by default.
//! - `mapper`: a mapper register written ($FFFC-$FFFF); `mapper:0`, `mapper:1`, `mapper:2` a slot's
//!   bank ($FFFD, $FFFE, $FFFF); `mapper:ctl` the control register ($FFFC).
//! - `fmkey`: the YM2413 keyed a channel or a rhythm sound on (seen at the end of the sample it
//!   happened in); `fmkey:3` channel 3 (1-9); `fmkey:BD` the bass drum (`SD`, `TOM`, `TCY`, `HH`).
//! - `unmapped`: a read of something not there (a device port $3E disabled, a port with nothing
//!   behind it). On by default.
//! - `return:DFEE`: a return (`RET`, a `RET cc` taken, `RETI`, `RETN`) retired and left SP above
//!   $DFEE. Given SP where a Step Out starts, the return of the function it is in: a deeper call's
//!   return leaves SP at or below it, recursion included. The debugger's Step Out runs to it.
//! - `step`: the next instruction retired, once: the machine drops it when it hits.

use super::Sms;
use super::Source;
use crate::chips::ym2413::RHYTHM_NAMES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u16),
    Rom(u32),
    /// Inclusive ranges.
    Read(u16, u16),
    Write(u16, u16),
    In(u8, u8),
    Out(u8, u8),
    Int,
    Nmi,
    FrameInt,
    LineInt,
    VdpReg(u8),
    VdpLost,
    /// Any mapper register (`None`), or one: 0 the control, 1-3 slots 0-2.
    Mapper(Option<u8>),
    /// Any key on (`None`), or the one of `Happened::fm_keys`'s bit.
    FmKey(Option<u8>),
    Unmapped,
    /// A return that leaves SP above this.
    Return(u16),
    Step,
}

const FORMS: &str = "pc:ADDR, rom:OFFSET, read:A-B, write:A-B, in:PP-PP, out:PP-PP, int, nmi, vdpint:frame, \
vdpint:line, vdpreg:NN, vdplost, mapper, mapper:N, mapper:ctl, fmkey, fmkey:N, unmapped, return:SP or step";

fn hex(s: &str) -> Result<u32, String> {
    let digits = s.trim_start_matches("0x").trim_start_matches('$');
    u32::from_str_radix(digits, 16).map_err(|_| format!("'{s}' is not a hex number"))
}

/// `A-B` or `A`, each at most `max`.
fn range(s: &str, max: u32, what: &str) -> Result<(u32, u32), String> {
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (hex(a)?, hex(b)?),
        None => (hex(s)?, hex(s)?),
    };
    if a > max || b > max {
        return Err(format!("'{s}': expected {what}"));
    }
    if a > b {
        return Err(format!("'{s}': the range ends before it starts"));
    }
    Ok((a, b))
}

/// Whether the instruction at `pc` is a return: RET, RET cc, RETN or RETI (ED 45-7D, the odd
/// columns 5 and D: RETN, RETI and RETN's undocumented mirrors).
fn is_return(m: &Sms, pc: u16) -> bool {
    match m.sys.peek(pc) {
        0xC9 => true,
        op if op & 0xC7 == 0xC0 => true,
        0xED => {
            let op = m.sys.peek(pc.wrapping_add(1));
            op & 0xC7 == 0x45
        }
        _ => false,
    }
}

impl Breakpoint {
    /// A breakpoint from its string form.
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let (kind, arg) = s.split_once(':').unwrap_or((s, ""));
        let with = |r: Result<Breakpoint, String>| r.map_err(|e| format!("bad breakpoint '{s}': {e}"));
        let addr = |what| {
            let v = hex(arg)?;
            u16::try_from(v).map_err(|_| format!("expected {what}, 0000-FFFF"))
        };
        match (kind, arg) {
            ("pc", _) => with(addr("a Z80 address").map(Breakpoint::Pc)),
            ("rom", _) => with(hex(arg).map(Breakpoint::Rom)),
            ("read", _) => {
                with(range(arg, 0xFFFF, "Z80 addresses, 0000-FFFF").map(|(a, b)| Breakpoint::Read(a as u16, b as u16)))
            }
            ("write", _) => {
                with(range(arg, 0xFFFF, "Z80 addresses, 0000-FFFF").map(|(a, b)| Breakpoint::Write(a as u16, b as u16)))
            }
            ("in", _) => with(range(arg, 0xFF, "ports, 00-FF").map(|(a, b)| Breakpoint::In(a as u8, b as u8))),
            ("out", _) => with(range(arg, 0xFF, "ports, 00-FF").map(|(a, b)| Breakpoint::Out(a as u8, b as u8))),
            ("int", "") => Ok(Breakpoint::Int),
            ("nmi", "") => Ok(Breakpoint::Nmi),
            ("vdpint", "frame") => Ok(Breakpoint::FrameInt),
            ("vdpint", "line") => Ok(Breakpoint::LineInt),
            ("vdpint", _) => Err(format!("bad breakpoint '{s}': expected vdpint:frame or vdpint:line")),
            ("vdpreg", _) => match hex(arg) {
                Ok(n) if (n as usize) < super::vdp::REGS => Ok(Breakpoint::VdpReg(n as u8)),
                _ => Err(format!("bad breakpoint '{s}': VDP registers are 00-0A")),
            },
            ("vdplost", "") => Ok(Breakpoint::VdpLost),
            ("mapper", "") => Ok(Breakpoint::Mapper(None)),
            ("mapper", "ctl") | ("mapper", "CTL") => Ok(Breakpoint::Mapper(Some(0))),
            ("mapper", "0" | "1" | "2") => Ok(Breakpoint::Mapper(Some(arg.parse::<u8>().unwrap() + 1))),
            ("mapper", _) => Err(format!("bad breakpoint '{s}': expected a slot, 0-2, or ctl")),
            ("fmkey", "") => Ok(Breakpoint::FmKey(None)),
            ("fmkey", k) => match (k.parse::<u8>(), RHYTHM_NAMES.iter().position(|n| n.eq_ignore_ascii_case(k))) {
                (Ok(n @ 1..=9), _) => Ok(Breakpoint::FmKey(Some(n - 1))),
                (_, Some(i)) => Ok(Breakpoint::FmKey(Some(9 + i as u8))),
                _ => Err(format!("bad breakpoint '{s}': FM keys are 1-9, BD, SD, TOM, TCY and HH")),
            },
            ("unmapped", "") => Ok(Breakpoint::Unmapped),
            ("return", _) => with(addr("a stack pointer").map(Breakpoint::Return)),
            ("step", "") => Ok(Breakpoint::Step),
            _ => Err(format!("unknown breakpoint '{s}': expected {FORMS}")),
        }
    }

    /// `fmkey`'s string for `Happened::fm_keys`'s bit `bit`.
    fn fmkey_name(bit: u8) -> String {
        if bit < 9 {
            format!("fmkey:{}", bit + 1)
        } else {
            format!("fmkey:{}", RHYTHM_NAMES[bit as usize - 9])
        }
    }

    /// Why the last tick hit this breakpoint, if it did.
    pub fn hit(&self, m: &Sms) -> Option<String> {
        let h = &m.sys.happened;
        let within = |v: Option<u16>, a: u16, b: u16| v.filter(|v| (a..=b).contains(v));
        let port = |v: Option<u8>, a: u8, b: u8| v.filter(|v| (a..=b).contains(v));
        match *self {
            Breakpoint::Pc(a) => (h.pc? == a).then(|| format!("pc:{a:04X}")),
            Breakpoint::Rom(o) => {
                h.pc?;
                (m.retired_source() == Some(Source::Rom(o))).then(|| format!("rom:{o:06X}"))
            }
            Breakpoint::Read(a, b) => within(h.read, a, b).map(|v| format!("read ${v:04X}")),
            Breakpoint::Write(a, b) => within(h.write, a, b).map(|v| format!("write ${v:04X}")),
            Breakpoint::In(a, b) => port(h.port_in, a, b).map(|p| format!("in ${p:02X}")),
            Breakpoint::Out(a, b) => port(h.port_out, a, b).map(|p| format!("out ${p:02X}")),
            Breakpoint::Int => h.int_taken.then(|| "int".to_string()),
            Breakpoint::Nmi => h.nmi_taken.then(|| "nmi".to_string()),
            Breakpoint::FrameInt => h.frame_int.then(|| "vdpint:frame".to_string()),
            Breakpoint::LineInt => h.line_int.then(|| "vdpint:line".to_string()),
            Breakpoint::VdpReg(n) => (h.vdp_reg? == n).then(|| format!("vdpreg:{n:02X}")),
            Breakpoint::VdpLost => h.vdp_lost.then(|| "vdplost".to_string()),
            Breakpoint::Mapper(want) => {
                let n = h.mapper?;
                want.is_none_or(|w| w == n).then(|| match n {
                    0 => "mapper: the control register ($FFFC) written".to_string(),
                    n => format!("mapper: slot {} written (${:04X})", n - 1, 0xFFFC + n as u16),
                })
            }
            Breakpoint::FmKey(None) => {
                let keys = h.fm_keys;
                (keys != 0).then(|| format!("fmkey ({})", Self::fmkey_name(keys.trailing_zeros() as u8)))
            }
            Breakpoint::FmKey(Some(b)) => (h.fm_keys >> b & 1 != 0).then(|| Self::fmkey_name(b)),
            Breakpoint::Unmapped => h.unmapped.as_ref().map(|why| format!("unmapped: {why}")),
            Breakpoint::Return(sp) => {
                let pc = h.pc?;
                (m.cpu.sp > sp && is_return(m, pc)).then(|| format!("returned at ${pc:04X}"))
            }
            Breakpoint::Step => h.pc.map(|pc| format!("step: ${pc:04X} retired")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::{Model, Options};
    use crate::{Machine, Stop, Trace};

    #[test]
    fn parses_every_form() {
        use Breakpoint::*;
        for (s, b) in [
            ("pc:0038", Pc(0x38)),
            ("pc:C0a0", Pc(0xC0A0)),
            ("pc:$0038", Pc(0x38)),
            ("pc:00000123", Pc(0x123)),
            ("rom:01A2C0", Rom(0x1_A2C0)),
            ("read:C000-C0FF", Read(0xC000, 0xC0FF)),
            ("read:C010", Read(0xC010, 0xC010)),
            ("write:DFF0-FFFF", Write(0xDFF0, 0xFFFF)),
            ("in:BE", In(0xBE, 0xBE)),
            ("in:7E-7F", In(0x7E, 0x7F)),
            ("out:BF", Out(0xBF, 0xBF)),
            ("out:F0-F2", Out(0xF0, 0xF2)),
            ("int", Int),
            ("nmi", Nmi),
            ("vdpint:frame", FrameInt),
            ("vdpint:line", LineInt),
            ("vdpreg:01", VdpReg(1)),
            ("vdpreg:0a", VdpReg(10)),
            ("vdplost", VdpLost),
            ("mapper", Mapper(None)),
            ("mapper:ctl", Mapper(Some(0))),
            ("mapper:0", Mapper(Some(1))),
            ("mapper:2", Mapper(Some(3))),
            ("fmkey", FmKey(None)),
            ("fmkey:1", FmKey(Some(0))),
            ("fmkey:9", FmKey(Some(8))),
            ("fmkey:BD", FmKey(Some(9))),
            ("fmkey:hh", FmKey(Some(13))),
            ("unmapped", Unmapped),
            ("return:DFEE", Return(0xDFEE)),
            ("return:0000DFEE", Return(0xDFEE)),
            ("step", Step),
        ] {
            assert_eq!(Breakpoint::parse(s), Ok(b), "{s}");
        }
        assert_eq!(Breakpoint::fmkey_name(2), "fmkey:3");
        assert_eq!(Breakpoint::fmkey_name(11), "fmkey:TOM");
    }

    #[test]
    fn errors_name_the_string_and_what_was_expected() {
        for (s, want) in [
            ("pc:10000", "0000-FFFF"),
            ("pc:", "not a hex number"),
            ("pc:zz", "not a hex number"),
            ("read:C0FF-C000", "ends before it starts"),
            ("write:10000", "0000-FFFF"),
            ("in:100", "00-FF"),
            ("out:BF-BE", "ends before it starts"),
            ("vdpint:other", "vdpint:frame or vdpint:line"),
            ("vdpreg:0B", "00-0A"),
            ("mapper:3", "0-2, or ctl"),
            ("fmkey:0", "1-9, BD"),
            ("fmkey:10", "1-9, BD"),
            ("return:zz", "not a hex number"),
            ("return:10000", "stack pointer"),
            ("int:1", "expected pc:ADDR"),
            ("step:1", "expected pc:ADDR"),
            ("z80pc:0038", "expected pc:ADDR"),
        ] {
            let e = Breakpoint::parse(s).unwrap_err();
            assert!(e.contains(&format!("'{s}'")) && e.contains(want), "{s}: {e}");
        }
    }

    /// A ROM with `code` at $0000, and more at `at`.
    fn rom(code: &[u8], more: &[(usize, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[..code.len()].copy_from_slice(code);
        for (at, bytes) in more {
            rom[*at..*at + bytes.len()].copy_from_slice(bytes);
        }
        rom
    }

    /// Runs `m` with `bps` to its next stop: the stop's text and the instruction that retired.
    fn stop(m: &mut Sms, bps: &[&str]) -> (String, Option<u32>) {
        m.breakpoints = bps.iter().map(|s| Breakpoint::parse(s).unwrap()).collect();
        let mut t = Trace::default();
        let start = m.cycle();
        loop {
            m.tick(&mut t);
            if let Some(Stop::Breakpoint(why)) = m.take_stop() {
                return (why, m.retired());
            }
            assert!(m.cycle() - start < 100_000, "no stop for {bps:?}");
        }
    }

    /// LD A,($C010); LD ($C011),A; IN A,($DC); OUT ($BF),A; LD ($FFFE),A; CALL $0020; JR $;
    /// at $0020: CALL $0030; RET; at $0030: RET.
    fn program() -> Vec<u8> {
        rom(
            &[
                0x3A, 0x10, 0xC0, 0x32, 0x11, 0xC0, 0xDB, 0xDC, 0xD3, 0xBF, 0x32, 0xFE, 0xFF, 0xCD, 0x20, 0x00, 0x18,
                0xFE,
            ],
            &[(0x20, &[0xCD, 0x30, 0x00, 0xC9]), (0x30, &[0xC9])],
        )
    }

    #[test]
    fn each_breakpoint_stops_where_it_should() {
        let mut m = Sms::new(&program(), Options::default()).unwrap();
        assert_eq!(stop(&mut m, &["read:C010-C01F"]).0, "read $C010");
        assert_eq!(stop(&mut m, &["write:C011"]).0, "write $C011");
        assert_eq!(stop(&mut m, &["in:DC"]).0, "in $DC");
        assert_eq!(stop(&mut m, &["out:BE-BF"]).0, "out $BF");
        assert_eq!(stop(&mut m, &["mapper:2", "mapper:ctl", "mapper:1"]).0, "mapper: slot 1 written ($FFFE)");
        let mut m = Sms::new(&program(), Options::default()).unwrap();
        assert_eq!(stop(&mut m, &["mapper"]).0, "mapper: slot 1 written ($FFFE)");
        let mut m = Sms::new(&program(), Options::default()).unwrap();
        assert_eq!(stop(&mut m, &["pc:0008"]), ("pc:0008".into(), Some(8)));
        // CALL $0020 retired: in the function at $0020, SP $DFEE
        assert_eq!(stop(&mut m, &["rom:00000D"]), ("rom:00000D".into(), Some(0x0D)));
        assert_eq!(m.cpu.sp, 0xDFEE);
        // its inner call's RET leaves SP at $DFEE, not above: its own RET is the one
        assert_eq!(stop(&mut m, &["return:DFEE"]), ("returned at $0023".into(), Some(0x23)));
        assert_eq!(m.cpu.sp, 0xDFF0);
        assert_eq!(stop(&mut m, &["step"]), ("step: $0010 retired".into(), Some(0x10)));
        assert!(m.breakpoints.is_empty(), "step is one-shot");
    }

    #[test]
    fn rom_tells_the_banks_apart_where_pc_does_not() {
        // a 64 KB ROM: JP $8000 in bank 2 (slot 2's start), then bank 3 paged in and JP $8000
        let mut r = vec![0u8; 0x10000];
        r[..8].copy_from_slice(&[0xC3, 0x00, 0x80, 0, 0, 0, 0, 0]);
        r[0x10..0x18].copy_from_slice(&[0x3E, 0x03, 0x32, 0xFF, 0xFF, 0xC3, 0x00, 0x80]);
        r[0x8000..0x8003].copy_from_slice(&[0xC3, 0x10, 0x00]); // bank 2: JP $0010
        r[0xC000..0xC002].copy_from_slice(&[0x18, 0xFE]); // bank 3: JR $
        let mut m = Sms::new(&r, Options::default()).unwrap();
        assert_eq!(stop(&mut m, &["rom:00C000"]), ("rom:00C000".into(), Some(0x8000)));
        let mut m = Sms::new(&r, Options::default()).unwrap();
        assert_eq!(stop(&mut m, &["pc:8000"]).0, "pc:8000", "bank 2's first");
        assert_eq!(m.retired_source(), Some(Source::Rom(0x8000)));
    }

    #[test]
    fn interrupts_and_nmi() {
        // IM 1; EI; HALT; JR -3; at $0038 EI; RET; at $0066 RETN
        let r = rom(&[0xED, 0x56, 0xFB, 0x76, 0x18, 0xFD], &[(0x38, &[0xFB, 0xC9]), (0x66, &[0xED, 0x45])]);
        let mut m = Sms::new(&r, Options::default()).unwrap();
        m.input(2, 1);
        assert_eq!(stop(&mut m, &["int", "nmi"]).0, "nmi");
        assert_eq!(m.cpu.pc, 0x66);
        let mut m = Sms::new(&r, Options::default()).unwrap();
        m.sys.vdp.regs[1] = 0xA0; // the frame interrupt on
        assert_eq!(stop(&mut m, &["nmi", "int"]).0, "int");
        assert_eq!(m.cpu.pc, 0x38);
    }

    #[test]
    fn unmapped_and_vdplost_are_on_from_the_start() {
        let m = Sms::new(&program(), Options::default()).unwrap();
        assert_eq!(m.breakpoints, [Breakpoint::Unmapped, Breakpoint::VdpLost]);
        // IN A,($00) on a Master System: nothing there
        let mut m = Sms::new(&rom(&[0xDB, 0x00, 0x18, 0xFE], &[]), Options::default()).unwrap();
        let mut t = Trace::default();
        let why = loop {
            m.tick(&mut t);
            if let Some(Stop::Breakpoint(why)) = m.take_stop() {
                break why;
            }
            assert!(m.cycle() < 100);
        };
        assert_eq!(why, "unmapped: in $00: nothing: ports $00-$3F are written only");
        let gg = Options { model: Model::Gg, ..Options::default() };
        assert!(Sms::new(&program(), gg).unwrap().breakpoints.contains(&Breakpoint::VdpLost));
    }
}
