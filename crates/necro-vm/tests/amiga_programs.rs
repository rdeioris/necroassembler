//! Amiga programs run through the stand-in Kickstart, checked against what MAME sees.

#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;
use necro_vm::amiga::hunks::Hunks;
use necro_vm::amiga::Amiga;
use necro_vm::{Machine, Trace};

#[test]
fn cpu_test_relocates_and_writes_what_mame_sees() {
    let m = run_frames("tests/emulator/amiga/cpu_test.s", 30);
    let got: Vec<u8> = (0..16).map(|i| m.sys.chip.read8(0x10000 + i)).collect();
    assert_eq!(got, [0x9A, 0xBC, 0x41, 0x4D, 0x49, 0x47, 0x41, 0x00, 0x12, 0x34, 0x42, 0x01, 0x00, 0x2D, 0x00, 0x06]);
    assert_eq!(m.sys.custom[0x180 / 2], 0x00F0, "COLOR00: green");
}

#[test]
fn the_program_starts_in_user_mode_on_its_own_stack() {
    let mut m = Amiga::new(&boot_rom(&assemble_amiga("tests/emulator/amiga/cpu_test.s"))).unwrap();
    let mut t = Trace::default();
    // the ROM loads the first hunk at $20000 and calls it
    for _ in 0..necro_vm::amiga::timing::TICKS_PER_FRAME * 10 {
        m.tick(&mut t);
        assert_eq!(m.halted(), None);
        // its first instruction (lea RESULT,a5) has started, not the jsr that calls it
        if m.cpu.ird_pc == 0x20000 && m.cpu.opcode().is_some_and(|op| op != 0x4E91) {
            assert_eq!(m.cpu.sr & 0x2000, 0, "user mode");
            assert_eq!(m.cpu.a[7], 0x7EFFC, "USP = $7F000, less jsr's return address");
            return;
        }
    }
    panic!("the program never started");
}

/// One hunk of an executable: where its body starts in the file (None for bss) and the offsets RELOC32 patches.
struct HunkBody {
    body: Option<usize>,
    relocs: Vec<u32>,
}

/// Walks the hunks after a HUNK_HEADER (the ROM's own loop, in Rust).
fn hunk_bodies(exe: &[u8]) -> Vec<HunkBody> {
    let long = |at: usize| u32::from_be_bytes(exe[at..at + 4].try_into().unwrap()) as usize;
    let count = long(8);
    let mut at = 20 + count * 4;
    let mut out = Vec::new();
    for _ in 0..count {
        let (kind, longs) = (long(at), long(at + 4));
        at += 8;
        let body = (kind != 0x3EB).then_some(at);
        if body.is_some() {
            at += longs * 4;
        }
        let mut relocs = Vec::new();
        loop {
            let tag = long(at);
            at += 4;
            if tag == 0x3F2 {
                break;
            }
            assert_eq!(tag, 0x3EC, "HUNK_RELOC32 or HUNK_END");
            loop {
                let n = long(at);
                at += 4;
                if n == 0 {
                    break;
                }
                for i in 0..n {
                    relocs.push(long(at + 4 + i * 4) as u32);
                }
                at += 4 + n * 4;
            }
        }
        out.push(HunkBody { body, relocs });
    }
    out
}

#[test]
fn listing_addresses_map_to_the_loaded_hunks() {
    let path = "tests/emulator/amiga/sections_test.s";
    let (exe, listing) = assemble_amiga_listing(path);
    let hunks = Hunks::parse(&exe).unwrap();
    let bodies = hunk_bodies(&exe);
    let m = run_frames(path, 30);
    let mut checked = 0;
    for e in listing.iter().filter(|e| e.len > 0) {
        // `offset` is where the statement's bytes start in its hunk's body
        let Some(body) = bodies[e.section].body else { continue }; // bss: the program writes there
        let at = hunks.runtime(e.section, e.address as u32).expect("inside the hunk");
        for i in 0..e.len {
            let patched =
                bodies[e.section].relocs.iter().any(|&r| (r as usize..r as usize + 4).contains(&(e.offset + i)));
            if !patched {
                assert_eq!(
                    m.sys.chip.read8(at as usize + i),
                    exe[body + e.offset + i],
                    "hunk {} +{:#X}",
                    e.section,
                    e.offset + i
                );
            }
        }
        checked += 1;
    }
    assert!(checked > 20, "{checked} statements");
}

#[test]
fn bitplanes_5_and_6_slow_the_68000_and_1_to_4_do_not() {
    let m = run_frames("tests/vm/amiga/cpu_contention.s", 10);
    let word = |at: usize| necro_vm::amiga::be16(&m.sys.chip, 0x10000 + at);
    let ccks: Vec<u16> = (1..5).map(|i| word(2 * i)).collect();
    println!("64 chip reads, in colour clocks, with 0, 4, 5 and 6 low-res planes: {ccks:?}");
    assert_eq!(word(0), 0x600D, "check {} failed; colour clocks {ccks:?}", word(0));
}

#[test]
fn the_copper_writes_colour_0_at_its_waits_and_interrupts_once_a_frame() {
    use necro_vm::amiga::timing::TICKS_PER_FRAME;
    use necro_vm::amiga::Breakpoint;
    use necro_vm::{Stop, Timeline};
    let path = "tests/vm/amiga/copper.s";
    let mut tl = Timeline::new(Amiga::new(&boot_rom(&assemble_amiga(path))).unwrap());
    tl.m.breakpoints = vec![Breakpoint::Custom(0x180)];
    // the list's four COLOR00 writes, each after its WAIT (h $06, $50 and $D0, + the wake-up)
    let mut writes = vec![];
    for _ in 0..4 {
        let Some(Stop::Breakpoint(why)) = tl.run(TICKS_PER_FRAME * 8) else { panic!("no COLOR00 write") };
        assert!(why.contains("COLOR00"), "{why}");
        writes.push((tl.m.sys.custom[0x180 / 2], tl.m.sys.agnus.v, tl.m.sys.agnus.h));
    }
    println!("COLOR00 writes (value, line, h): {writes:X?}");
    let values: Vec<u16> = writes.iter().map(|w| w.0).collect();
    assert_eq!(values, [0x0F00, 0x00F0, 0x000F, 0x0FFF]);
    assert!(writes[0].1 <= 1, "the first as the copper starts, just after the vertical blank");
    // the WAIT matches at h, the copper wakes COPPER_WAKE CCKs on, and its MOVE's two fetches
    // take two more even CCKs: the write lands on the second
    let wake = necro_vm::amiga::timing::COPPER_WAKE as u16;
    for (w, (v, h)) in writes[1..].iter().zip([(0x40, 0x06), (0x60, 0x50), (0xA0, 0xD0)]) {
        assert_eq!((w.1, w.2), (v, h + 2 + wake), "{w:X?}");
    }
    tl.m.breakpoints.clear();
    assert_eq!(tl.run(TICKS_PER_FRAME * 4), None);
    let word = |at: usize| necro_vm::amiga::be16(&tl.m.sys.chip, 0x10000 + at);
    let vhpos: Vec<u16> = (0..3).map(|i| word(14 + 2 * i)).collect();
    println!("VHPOSR as the COPER handler starts, three frames: {vhpos:04X?}");
    // ESTIMATE: vAmiga (Task 24): where the handler starts depends on the interrupt's delay to
    // IPL, the E clock's phase for the acknowledge and the 68000's alignment with the CCKs
    assert_eq!(vhpos, [0x805A, 0x805A, 0x8058]);
    let counts: Vec<u16> = (0..7).map(|i| word(2 + 2 * i)).collect();
    assert_eq!(word(0), 0x600D, "check {} failed; frames, COPERs, at each VBL: {counts:?}", word(0));
}

#[test]
fn the_blitter_copies_cuts_shifts_and_descends_and_shares_the_bus_by_bltpri() {
    let m = run_frames("tests/vm/amiga/blitter.s", 10);
    let word = |at: usize| necro_vm::amiga::be16(&m.sys.chip, 0x10000 + at);
    let (polls, nasty, copy) = (word(2), word(4), word(6));
    println!("DMACONR polls until BBUSY cleared (64 x 32 words):");
    println!("  clear {polls}, clear with BLTPRI {nasty}, copy with BLTPRI {copy}");
    assert_eq!(word(0), 0x600D, "check {} failed; polls {polls}, {nasty}, {copy}", word(0));
}

#[test]
fn the_blitter_fills_outlines_inclusively_and_exclusively() {
    let m = run_frames("tests/vm/amiga/blitter_fill.s", 10);
    let status = necro_vm::amiga::be16(&m.sys.chip, 0x10000);
    assert_eq!(status, 0x600D, "check {status} failed");
}

#[test]
fn the_blitter_draws_a_star_in_every_octant_as_the_68000_does() {
    let m = run_frames("tests/vm/amiga/blitter_line.s", 10);
    let word = |at: usize| necro_vm::amiga::be16(&m.sys.chip, 0x10000 + at);
    let long = |at: usize| (word(at) as u32) << 16 | word(at + 2) as u32;
    // the beam before the first line and after the last: V8 in VPOSR bit 0, V7-V0 and H in VHPOSR
    let beam = |vpos: u16, vhpos: u16| ((vpos as u32 & 1) << 8 | (vhpos >> 8) as u32) * 227 + (vhpos & 0xFF) as u32;
    let (from, to) = (beam(word(10), word(12)), beam(word(14), word(16)));
    println!("the 16-line star took {} CCKs, from the first VHPOSR read to the last line's end", to - from);
    assert_eq!(word(0), 0x600D, "check {} failed; checksums {:08X} {:08X}", word(0), long(2), long(6));
}
