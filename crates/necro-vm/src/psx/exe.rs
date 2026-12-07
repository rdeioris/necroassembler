//! PS-X EXE: a 2048-byte header, then the code. The header gives the entry point (10h), $gp
//! (14h), where the code goes (18h) and its size (1Ch), and the stack: base (30h) + size (34h),
//! 0 to keep the loader's.

#[derive(Debug)]
pub struct Exe {
    pub pc: u32,
    pub gp: u32,
    pub load: u32,
    /// Initial $sp and $fp; 0 when the header leaves them to the loader.
    pub sp: u32,
    pub text: Vec<u8>,
}

pub fn parse_exe(b: &[u8]) -> Result<Exe, String> {
    if b.len() < 0x800 || &b[..8] != b"PS-X EXE" {
        return Err("not a PS-X EXE: it doesn't start with \"PS-X EXE\"".into());
    }
    let w = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let end = (0x800 + w(0x1C) as usize).min(b.len());
    let sp = if w(0x30) != 0 { w(0x30).wrapping_add(w(0x34)) } else { 0 };
    Ok(Exe { pc: w(0x10), gp: w(0x14), load: w(0x18), sp, text: b[0x800..end].to_vec() })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A PS-X EXE with the given entry point, load address and code (also used by later tests).
    pub fn exe_bytes(pc: u32, load: u32, text: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x800];
        b[..8].copy_from_slice(b"PS-X EXE");
        let mut put = |o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(0x10, pc);
        put(0x14, 0x8001_8000);
        put(0x18, load);
        put(0x1C, text.len() as u32);
        put(0x30, 0x801F_FF00);
        put(0x34, 0xF0);
        b.extend_from_slice(text);
        b
    }

    #[test]
    fn reads_the_header() {
        let e = parse_exe(&exe_bytes(0x8001_0000, 0x8001_0000, &[1, 2, 3, 4])).unwrap();
        assert_eq!((e.pc, e.gp, e.load, e.sp), (0x8001_0000, 0x8001_8000, 0x8001_0000, 0x801F_FFF0));
        assert_eq!(e.text, vec![1, 2, 3, 4]);
    }

    #[test]
    fn refuses_other_files() {
        assert!(parse_exe(&[0u8; 0x900]).unwrap_err().contains("PS-X EXE"));
    }
}
