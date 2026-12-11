//! Breakpoints, checked after every tick. For now `pc:0038` (the Z80 instruction at that address
//! retired, any bank) and `unmapped` (a read of something not there: a device port $3E disabled, an
//! unused port). The spec's other forms come with Task 20.

use super::Sms;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Pc(u16),
    Unmapped,
}

impl Breakpoint {
    /// A breakpoint from its string form.
    pub fn parse(s: &str) -> Result<Breakpoint, String> {
        let bad = || format!("unknown breakpoint '{s}'");
        if s == "unmapped" {
            return Ok(Breakpoint::Unmapped);
        }
        match s.split_once(':') {
            Some(("pc", a)) => u16::from_str_radix(a, 16).map(Breakpoint::Pc).map_err(|_| bad()),
            _ => Err(bad()),
        }
    }

    /// Why the last tick hit this breakpoint, if it did.
    pub fn hit(&self, m: &Sms) -> Option<String> {
        match *self {
            Breakpoint::Pc(a) if m.sys.happened.pc == Some(a) => Some(format!("pc:{a:04X}")),
            Breakpoint::Pc(_) => None,
            Breakpoint::Unmapped => m.sys.happened.unmapped.as_ref().map(|_| "unmapped".to_string()),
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
        assert!(Breakpoint::parse("int").unwrap_err().contains("'int'"));
        assert_eq!(Breakpoint::parse("unmapped"), Ok(Breakpoint::Unmapped));
    }
}
