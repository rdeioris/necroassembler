//! The GTE against ps1-tests' hardware cases (tests/data/gte-test-all.bin, made by
//! tools/vm/import-gte-tests.py): each case writes 0 and then its inputs to the 64 registers in
//! order, runs its command (if any) and reads the 64 registers back, FLAG included.

use necro_vm::psx::cpu::gte::{describe, Gte, NAMES};

const NONE: u32 = 0xFFFF_FFFF;

/// The cases: (command, inputs, outputs).
fn cases() -> Vec<(u32, Vec<u32>, Vec<u32>)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/gte-test-all.bin");
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(&bytes[..4], b"GTE1", "not a GTE cases file");
    let words: Vec<u32> = bytes[4..].chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    let count = words[0] as usize;
    assert_eq!(words.len(), 1 + count * 129, "the file's length");
    words[1..].chunks_exact(129).map(|c| (c[0], c[1..65].to_vec(), c[65..].to_vec())).collect()
}

#[test]
fn every_hardware_case_matches() {
    let cases = cases();
    assert_eq!(cases.len(), 1150);
    let mut failures = vec![];
    for (k, (op, inputs, outputs)) in cases.iter().enumerate() {
        let mut g = Gte::default();
        for reg in 0..64 {
            g.write(reg, 0);
        }
        for (reg, &v) in inputs.iter().enumerate() {
            g.write(reg as u32, v);
        }
        if *op != NONE {
            g.command(*op);
        }
        let what = if *op == NONE { "no command".to_string() } else { describe(*op) };
        for (reg, &want) in outputs.iter().enumerate() {
            let got = g.read(reg as u32);
            if got != want {
                failures.push(format!("test {} ({what}): {} is {got:08X}, not {want:08X}", k + 1, NAMES[reg]));
            }
        }
    }
    let shown: Vec<_> = failures.iter().take(20).cloned().collect();
    assert!(failures.is_empty(), "{} registers differ; the first:\n{}", failures.len(), shown.join("\n"));
}
