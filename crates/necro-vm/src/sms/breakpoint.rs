//! Breakpoints, checked after every tick. For now `pc:0038` (the Z80 instruction at that address
//! retired, any bank), `unmapped` (a read of something not there: a device port $3E disabled, an
//! unused port), `int` (the Z80 took INT: its processing ended, at the handler), `vdpint:frame` and
//! `vdpint:line` (the VDP raised that interrupt, enabled or not) and `vdpreg:01` (VDP register 1
//! written, the number in hex) and `vdplost` (a VDP data port access was lost: it came while the
//! one before waited for its slot), `fmkey` (the YM2413 keyed a channel or a rhythm sound on: seen
//! at the end of the sample it happened in), `fmkey:3` (channel 3, 1-9) and `fmkey:BD` (the bass
//! drum; `SD`, `TOM`, `TCY`, `HH` the others). The spec's other forms come with Task 20.

use super::Sms;
use crate::chips::ym2413::RHYTHM_NAMES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u16),
    Unmapped,
    Int,
    FrameInt,
    LineInt,
    VdpReg(u8),
    VdpLost,
    /// Any key on (`None`), or the one of `Happened::fm_keys`'s bit.
    FmKey(Option<u8>),
}

impl Breakpoint {
    /// A breakpoint from its string form.
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let bad = || format!("unknown breakpoint '{s}'");
        match s {
            "unmapped" => return Ok(Breakpoint::Unmapped),
            "int" => return Ok(Breakpoint::Int),
            "vdpint:frame" => return Ok(Breakpoint::FrameInt),
            "vdpint:line" => return Ok(Breakpoint::LineInt),
            "vdplost" => return Ok(Breakpoint::VdpLost),
            "fmkey" => return Ok(Breakpoint::FmKey(None)),
            _ => {}
        }
        match s.split_once(':') {
            Some(("pc", a)) => u16::from_str_radix(a, 16).map(Breakpoint::Pc).map_err(|_| bad()),
            Some(("vdpreg", n)) => match u8::from_str_radix(n, 16) {
                Ok(n) if (n as usize) < super::vdp::REGS => Ok(Breakpoint::VdpReg(n)),
                _ => Err(format!("unknown breakpoint '{s}': VDP registers are 00-0A")),
            },
            Some(("fmkey", k)) => {
                match (k.parse::<u8>(), RHYTHM_NAMES.iter().position(|n| n.eq_ignore_ascii_case(k))) {
                    (Ok(n @ 1..=9), _) => Ok(Breakpoint::FmKey(Some(n - 1))),
                    (_, Some(i)) => Ok(Breakpoint::FmKey(Some(9 + i as u8))),
                    _ => Err(format!("unknown breakpoint '{s}': FM keys are 1-9, BD, SD, TOM, TCY and HH")),
                }
            }
            _ => Err(bad()),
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
        match *self {
            Breakpoint::Pc(a) if m.sys.happened.pc == Some(a) => Some(format!("pc:{a:04X}")),
            Breakpoint::Pc(_) => None,
            Breakpoint::Unmapped => m.sys.happened.unmapped.as_ref().map(|_| "unmapped".to_string()),
            Breakpoint::Int => m.sys.happened.int_taken.then(|| "int".to_string()),
            Breakpoint::FrameInt => m.sys.happened.frame_int.then(|| "vdpint:frame".to_string()),
            Breakpoint::LineInt => m.sys.happened.line_int.then(|| "vdpint:line".to_string()),
            Breakpoint::VdpReg(n) if m.sys.happened.vdp_reg == Some(n) => Some(format!("vdpreg:{n:02X}")),
            Breakpoint::VdpReg(_) => None,
            Breakpoint::VdpLost => m.sys.happened.vdp_lost.then(|| "vdplost".to_string()),
            Breakpoint::FmKey(None) => {
                let keys = m.sys.happened.fm_keys;
                (keys != 0).then(|| format!("fmkey ({})", Self::fmkey_name(keys.trailing_zeros() as u8)))
            }
            Breakpoint::FmKey(Some(b)) => (m.sys.happened.fm_keys >> b & 1 != 0).then(|| Self::fmkey_name(b)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        assert_eq!(Breakpoint::parse("pc:0038"), Ok(Breakpoint::Pc(0x38)));
        assert_eq!(Breakpoint::parse("pc:C0a0"), Ok(Breakpoint::Pc(0xC0A0)));
        assert!(Breakpoint::parse("pc:10000").is_err());
        assert!(Breakpoint::parse("pc:").is_err());
        assert!(Breakpoint::parse("nmi").unwrap_err().contains("'nmi'"));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
        assert_eq!(Breakpoint::parse("int"), Ok(Breakpoint::Int));
        assert_eq!(Breakpoint::parse("vdpint:frame"), Ok(Breakpoint::FrameInt));
        assert_eq!(Breakpoint::parse("vdpint:line"), Ok(Breakpoint::LineInt));
        assert!(Breakpoint::parse("vdpint:other").is_err());
        assert_eq!(Breakpoint::parse("vdpreg:01"), Ok(Breakpoint::VdpReg(1)));
        assert_eq!(Breakpoint::parse("vdpreg:0a"), Ok(Breakpoint::VdpReg(10)));
        assert!(Breakpoint::parse("vdpreg:0B").unwrap_err().contains("00-0A"));
        assert_eq!(Breakpoint::parse("vdplost"), Ok(Breakpoint::VdpLost));
        assert_eq!(Breakpoint::parse("fmkey"), Ok(Breakpoint::FmKey(None)));
        assert_eq!(Breakpoint::parse("fmkey:1"), Ok(Breakpoint::FmKey(Some(0))));
        assert_eq!(Breakpoint::parse("fmkey:9"), Ok(Breakpoint::FmKey(Some(8))));
        assert_eq!(Breakpoint::parse("fmkey:BD"), Ok(Breakpoint::FmKey(Some(9))));
        assert_eq!(Breakpoint::parse("fmkey:hh"), Ok(Breakpoint::FmKey(Some(13))));
        assert!(Breakpoint::parse("fmkey:0").unwrap_err().contains("1-9, BD"));
        assert!(Breakpoint::parse("fmkey:10").is_err());
        assert_eq!(Breakpoint::fmkey_name(2), "fmkey:3");
        assert_eq!(Breakpoint::fmkey_name(11), "fmkey:TOM");
    }
}
