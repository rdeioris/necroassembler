//! Function names for code without source lines (OpenBIOS), from `nm` output: `address type
//! name` (only code symbols, types T/t/W/w, get named) or `address name`. Addresses are compared
//! physically, so a name is found whichever segment (KUSEG, KSEG0, KSEG1) the code runs from.

#[derive(Default, Clone)]
pub struct Symbols {
    list: Vec<(u32, String, bool)>,
}

fn physical(a: u32) -> u32 {
    a & 0x1FFF_FFFF
}

impl Symbols {
    pub fn parse(text: &str) -> Symbols {
        let mut list = vec![];
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 2 {
                continue;
            }
            let Ok(a) = u32::from_str_radix(f[0], 16) else { continue };
            // data symbols stay in the list as boundaries, so code after them isn't named by
            // the function before them
            let code = f.len() < 3 || matches!(f[1], "T" | "t" | "W" | "w");
            list.push((physical(a), f[f.len() - 1].to_string(), code));
        }
        list.sort();
        Symbols { list }
    }

    pub fn is_empty(&self) -> bool {
        !self.list.iter().any(|s| s.2)
    }

    /// `name` or `name+0x1C`, for addresses up to 64 KB after a symbol.
    pub fn name_of(&self, addr: u32) -> Option<String> {
        let a = physical(addr);
        let i = self.list.partition_point(|s| s.0 <= a);
        let (base, name, code) = self.list.get(i.checked_sub(1)?)?;
        let off = a - base;
        if !code || off > 0x1_0000 {
            return None;
        }
        Some(if off == 0 { name.clone() } else { format!("{name}+0x{off:X}") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_offsets_in_any_segment() {
        let s = Symbols::parse("bfc00000 T _reset\n00000500 t handler\n0000a000 D data\nnot a line\n");
        assert_eq!(s.name_of(0xBFC0_0000).as_deref(), Some("_reset"));
        assert_eq!(s.name_of(0xBFC0_001C).as_deref(), Some("_reset+0x1C"));
        assert_eq!(s.name_of(0x8000_0504).as_deref(), Some("handler+0x4"));
        assert_eq!(s.name_of(0x0000_A000), None, "data symbols are skipped");
        assert_eq!(s.name_of(0x10), None);
    }
}
