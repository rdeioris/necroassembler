//! Amiga programs run through the stand-in Kickstart, checked against what MAME sees.

#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;
use necro_vm::amiga::hunks::Hunks;
use necro_vm::amiga::Amiga;
use necro_vm::mem::be16;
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
        // `offset` is where the statement's bytes start in the file, inside its hunk's body
        let Some(body) = bodies[e.section].body else { continue }; // bss: the program writes there
        let rel = e.offset - body;
        let at = hunks.runtime(e.section, e.address as u32).expect("inside the hunk");
        for i in 0..e.len {
            let patched = bodies[e.section].relocs.iter().any(|&r| (r as usize..r as usize + 4).contains(&(rel + i)));
            if !patched {
                assert_eq!(m.sys.chip.read8(at as usize + i), exe[e.offset + i], "hunk {} +{:#X}", e.section, rel + i);
            }
        }
        checked += 1;
    }
    assert!(checked > 20, "{checked} statements");
}

#[test]
fn each_plane_count_from_4_slows_the_68000_more_than_the_last() {
    let m = run_frames("tests/vm/amiga/cpu_contention.s", 10);
    let word = |at: usize| be16(&m.sys.chip, 0x10000 + at);
    let ccks: Vec<u16> = (1..5).map(|i| word(2 * i)).collect();
    println!("64 chip reads, in colour clocks, with 0, 4, 5 and 6 low-res planes: {ccks:?}");
    assert_eq!(word(0), 0x600D, "check {} failed; colour clocks {ccks:?}", word(0));
    // vAmiga v6.0b2 and FS-UAE 3.1.66 both give $024C $027D $02D4 $0365: the VM is a CCK off at 0
    // planes and 2 at 6 (each run starts after an interrupt whose acknowledge syncs to the E clock)
    assert_eq!(ccks, [0x024D, 0x027D, 0x02D4, 0x0367]);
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
    let word = |at: usize| be16(&tl.m.sys.chip, 0x10000 + at);
    let vhpos: Vec<u16> = (0..3).map(|i| word(14 + 2 * i)).collect();
    println!("VHPOSR as the COPER handler starts, three frames: {vhpos:04X?}");
    // where the handler starts depends on the interrupt's delay to IPL, the E clock's phase for
    // the acknowledge and the 68000's alignment with the CCKs. vAmiga v6.0b2 gives $8058 three
    // times (FS-UAE 3.1.66 $8056 $8055 $8055, MAME 0.276 $80A8 $80A5 $80A6): the VM agrees on the
    // first; the second and third are its interrupt acknowledge's E-clock sync (timing::IPL_DELAY)
    assert_eq!(vhpos, [0x8058, 0x8057, 0x8056]);
    let counts: Vec<u16> = (0..7).map(|i| word(2 + 2 * i)).collect();
    assert_eq!(word(0), 0x600D, "check {} failed; frames, COPERs, at each VBL: {counts:?}", word(0));
}

#[test]
fn the_blitter_copies_cuts_shifts_and_descends_and_shares_the_bus_by_bltpri() {
    let m = run_frames("tests/vm/amiga/blitter.s", 10);
    let word = |at: usize| be16(&m.sys.chip, 0x10000 + at);
    let (polls, nasty, copy) = (word(2), word(4), word(6));
    println!("DMACONR polls until BBUSY cleared (64 x 32 words):");
    println!("  clear {polls}, clear with BLTPRI {nasty}, copy with BLTPRI {copy}");
    assert_eq!(word(0), 0x600D, "check {} failed; polls {polls}, {nasty}, {copy}", word(0));
    // vAmiga v6.0b2: 259, 258, 1 (FS-UAE 3.1.66 258, 258, 1); the VM's first is one poll short
    assert_eq!((polls, nasty, copy), (258, 258, 1));
}

#[test]
fn the_blitter_fills_outlines_inclusively_and_exclusively() {
    let m = run_frames("tests/vm/amiga/blitter_fill.s", 10);
    let status = be16(&m.sys.chip, 0x10000);
    assert_eq!(status, 0x600D, "check {status} failed");
}

#[test]
fn the_blitter_draws_a_star_in_every_octant_as_the_68000_does() {
    let m = run_frames("tests/vm/amiga/blitter_line.s", 10);
    let word = |at: usize| be16(&m.sys.chip, 0x10000 + at);
    let long = |at: usize| (word(at) as u32) << 16 | word(at + 2) as u32;
    // the beam before the first line and after the last: V8 in VPOSR bit 0, V7-V0 and H in VHPOSR
    let beam = |vpos: u16, vhpos: u16| ((vpos as u32 & 1) << 8 | (vhpos >> 8) as u32) * 227 + (vhpos & 0xFF) as u32;
    let (from, to) = (beam(word(10), word(12)), beam(word(14), word(16)));
    println!("the 16-line star took {} CCKs, from the first VHPOSR read to the last line's end", to - from);
    assert_eq!(word(0), 0x600D, "check {} failed; checksums {:08X} {:08X}", word(0), long(2), long(6));
    // as long as in vAmiga v6.0b2, which reads $8000 $E35F before and $8001 $003A after: the VM
    // starts 5 CCKs earlier (timing::CPU_START)
    assert_eq!(to - from, 6546);
    assert_eq!([word(10), word(12), word(14), word(16)], [0x8000, 0xE35A, 0x8001, 0x0035]);
}

/// Every program in tests/vm/amiga, together: each runs until it reports $600D without halting or
/// touching anything unmapped, and the timing it measures is printed in one table (the tests above
/// pin each figure; this is the list to compare with a reference, and the guard that no program in
/// the directory is left without a run).
#[test]
fn every_test_program_finishes_cleanly_and_their_timings_together() {
    use necro_vm::amiga::timing::TICKS_PER_FRAME;
    let dir = repo("tests/vm/amiga");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".s"))
        .collect();
    names.sort();
    let mut table = vec![];
    for name in &names {
        let path = format!("tests/vm/amiga/{name}");
        let mut m = Amiga::new(&boot_rom(&assemble_amiga(&path))).unwrap();
        let mut t = Trace::default();
        let word = |m: &Amiga, at: usize| be16(&m.sys.chip, 0x10000 + at);
        let mut ticks = 0;
        while word(&m, 0) != 0x600D {
            assert!(ticks < 60 * TICKS_PER_FRAME, "{name} did not finish: status {:04X}", word(&m, 0));
            m.tick(&mut t);
            ticks += 1;
            assert_eq!(m.halted(), None, "{name}");
            if let Some(what) = &m.sys.happened.unmapped {
                panic!("{name} at cycle {}, PC {:06X}: {what}", m.cycle(), m.cpu.instr_pc() & 0xFF_FFFF);
            }
        }
        let w = |at: usize| word(&m, at);
        let beam = |vpos: u16, vhpos: u16| ((vpos as u32 & 1) << 8 | (vhpos >> 8) as u32) * 227 + (vhpos & 0xFF) as u32;
        let measured = match name.as_str() {
            "audio.s" => format!("AUD0 blocks {} in {} frames", w(2), w(4)),
            "blitter.s" => {
                format!("DMACONR polls until BBUSY clears: {}, with BLTPRI {}, copy with BLTPRI {}", w(2), w(4), w(6))
            }
            "blitter_line.s" => format!("16-line star: {} CCKs", beam(w(14), w(16)) - beam(w(10), w(12))),
            "copper.s" => format!("VHPOSR as the COPER handler starts: {:04X?}", [w(14), w(16), w(18)]),
            "cpu_contention.s" => format!("64 chip reads, CCKs with 0/4/5/6 planes: {:?}", [w(2), w(4), w(6), w(8)]),
            "sprites.s" => format!("CLXDAT: {:04X?}", [w(2), w(4), w(6)]),
            _ => "-".to_string(),
        };
        table.push(format!("{name:18} {:>6.2} frames  {measured}", ticks as f64 / TICKS_PER_FRAME as f64));
    }
    println!(
        "{}",
        table.join(
            "
"
        )
    );
    assert!(names.len() >= 9, "{names:?}");
}

/// FNV-1a, 64 bits: a stable hash of the frame buffer's bytes.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01B3))
}

#[test]
fn denise_draws_bars_ehb_ham_dual_playfield_and_a_copper_split_into_the_frame_buffer() {
    use necro_vm::amiga::timing::{FRAME_W, FRAME_X0, FRAME_Y0, TICKS_PER_FRAME};
    let path = "tests/vm/amiga/denise.s";
    let mut m = Amiga::new(&boot_rom(&assemble_amiga(path))).unwrap();
    let mut t = Trace::default();
    // each scene's frame buffer, taken as its frame ends (the program says which scene the
    // running frame shows at res_shown, as the frame starts)
    let mut scenes: Vec<Option<Vec<u8>>> = vec![None; 5];
    let mut last_v = 0;
    for _ in 0..TICKS_PER_FRAME * 40 {
        m.tick(&mut t);
        assert_eq!(m.halted(), None);
        let v = m.sys.agnus.v;
        if v == 0 && last_v != 0 {
            let shown = be16(&m.sys.chip, 0x10002) as usize;
            if (1..=5).contains(&shown) && scenes[shown - 1].is_none() {
                scenes[shown - 1] = Some(m.sys.denise.frame.bytes().to_vec());
            }
        }
        last_v = v;
        if scenes.iter().all(|s| s.is_some()) {
            break;
        }
    }
    assert_eq!(be16(&m.sys.chip, 0x10000), 0x600D, "the program did not finish");
    let scenes: Vec<Vec<u8>> = scenes.into_iter().map(|s| s.expect("a scene never shown")).collect();
    // the colour of low-res pixel x (DIW units) on line v, from its first high-res column
    let px = |s: usize, x: u16, v: u16| {
        let at = (((v - FRAME_Y0) as usize * 2) * FRAME_W + (x - FRAME_X0) as usize * 2) * 2;
        u16::from_le_bytes([scenes[s][at], scenes[s][at + 1]])
    };
    // the window: pixels $81-$1C0, lines $2C-$12B
    let (x0, v0) = (0x81u16, 0x2Cu16);
    // 1: bar n at word 2 + n, 16 x (n + 1) lines tall, standing on the last line
    let bar = |n: u16| x0 + 16 * (2 + n);
    assert_eq!(px(0, x0 - 1, v0 + 100), 0x112, "bars: the border");
    assert_eq!(px(0, bar(15), v0), 0x444, "bars: bar 15's top");
    assert_eq!(px(0, bar(15) + 11, v0 + 255), 0x444, "bars: bar 15's last pixel");
    assert_eq!(px(0, bar(15) + 12, v0 + 255), 0x112, "bars: the gap after bar 15");
    assert_eq!(px(0, bar(1), v0 + 224), 0xF00, "bars: bar 1's top");
    assert_eq!(px(0, bar(1), v0 + 223), 0x112, "bars: above bar 1");
    assert_eq!(px(0, bar(7), v0 + 128), 0xF80, "bars: bar 7's top");
    assert_eq!(px(0, bar(7), v0 + 127), 0x112, "bars: above bar 7");
    // 2: index x / 5; colours 32-63 are 0-31 halved
    let ehb = |i: u16| x0 + 5 * i;
    assert_eq!(px(1, ehb(2), v0 + 10), 0x110);
    assert_eq!(px(1, ehb(31), v0 + 10), 0xFFF);
    assert_eq!(px(1, ehb(33), v0 + 200), 0x007, "EHB: COLOR01 ($00F) halved");
    assert_eq!(px(1, ehb(63) + 4, v0 + 255), 0x777, "EHB: COLOR31 ($FFF) halved");
    // 3: the HAM ramp's ends and corners
    let ham = |step: u16| x0 + 5 * step + 4;
    assert_eq!(px(2, x0 - 1, v0 + 50), 0x024, "HAM: the border");
    assert_eq!(px(2, x0, v0 + 50), 0x000, "HAM: COLOR01 at the left end");
    assert_eq!(px(2, ham(15), v0 + 50), 0xF00, "HAM: red up");
    assert_eq!(px(2, ham(31), v0 + 50), 0xFF0, "HAM: green up");
    assert_eq!(px(2, ham(47), v0 + 50), 0xFFF, "HAM: blue up");
    assert_eq!(px(2, x0 + 319, v0 + 50), 0x0FF, "HAM: red down, at the right end");
    // 4: PF1 words 2-11, lines 32-159; PF2 words 8-17, lines 96-223; PF2PRI from line 128
    let word = |w: u16| x0 + 16 * w;
    assert_eq!(px(3, word(3), v0 + 40), 0xF80, "dual: PF1 alone");
    assert_eq!(px(3, word(15), v0 + 200), 0x08F, "dual: PF2 alone");
    assert_eq!(px(3, word(15), v0 + 40), 0x222, "dual: neither");
    assert_eq!(px(3, word(9), v0 + 100), 0xF80, "dual: both, PF1 in front");
    assert_eq!(px(3, word(9), v0 + 140), 0x08F, "dual: both, PF2 in front");
    // 5: the copper's MOVE lands 2 CCKs after the WAIT's h $80 (fetched at $80 and $82, as in
    // vAmiga v6.0b2): pixel $104 on line $80
    assert_eq!(px(4, 0x103, 0x80), 0x00F, "split: before the write");
    assert_eq!(px(4, 0x104, 0x80), 0xF00, "split: from the write");
    assert_eq!(px(4, 0x50, 0x7F), 0x00F, "split: the line above");
    assert_eq!(px(4, 0x50, 0x81), 0xF00, "split: the line below");
    let hashes: Vec<u64> = scenes.iter().map(|s| fnv1a(s)).collect();
    println!("frame buffer hashes (bars, EHB, HAM, dual playfield, split): {hashes:016X?}");
    // the samples above say where a changed hash went wrong
    assert_eq!(
        hashes,
        [0x3628C0C4D623E0C5, 0x905FBD9CAC916F25, 0x2EE246079CCDB825, 0xDBBA8AD721D533A5, 0x8176BE78A5C08CE5]
    );
}

#[test]
fn sprites_show_in_a_row_attached_reused_and_behind_the_playfield_and_collide() {
    use necro_vm::amiga::timing::{FRAME_W, FRAME_X0, FRAME_Y0, SPRITE_TO_PIXEL};
    let m = run_frames("tests/vm/amiga/sprites.s", 10);
    let word = |at: usize| be16(&m.sys.chip, 0x10000 + at);
    let clx: Vec<u16> = (1..4).map(|i| word(2 * i)).collect();
    println!("CLXDAT with CLXCON $00C3, with CLXCON 0, read again: {clx:04X?}");
    assert_eq!(word(0), 0x600D, "the program did not finish");
    // bit 15 reads 1. $00C3: sprites 0 and 2 overlap (bit 9); sprite 0 and sprite 2 over plane 1
    // do not count, as the even planes (ENBP2, MVBP2: plane 2 set) never match. 0: every group in
    // the window with both playfields (bits 0-8), and bit 9. vAmiga v6.0b2's values (MAME 0.276
    // gives $8206 $83FF $8000, its playfields apart; FS-UAE 3.1.66 $8200 $83FE $8000)
    assert_eq!(clx, [0x8200, 0x83FF, 0x8000]);
    let frame = m.sys.denise.frame.bytes();
    // the colour of low-res pixel x (DIW units) on line v, from its first high-res column
    let px = |x: u16, v: u16| {
        let at = (((v - FRAME_Y0) as usize * 2) * FRAME_W + (x - FRAME_X0) as usize * 2) * 2;
        u16::from_le_bytes([frame[at], frame[at + 1]])
    };
    let first = |hstart: u16| hstart + SPRITE_TO_PIXEL;
    // the row: sprite n at $A0 + 24n in its pair's colour 1 (17, 21, 25, 29)
    let row: Vec<u16> = (0..8).map(|n| px(first(0xA0 + 24 * n), 0x40)).collect();
    assert_eq!(row, [0xF00, 0xF00, 0xFF0, 0xFF0, 0xF80, 0xF80, 0xFFF, 0xFFF]);
    assert_eq!(px(first(0xA0) - 1, 0x40), 0x112, "the border colour before sprite 0");
    assert_eq!(px(first(0xA0) + 15, 0x40), 0xF00, "sprite 0's 16th pixel");
    assert_eq!(px(first(0xA0) + 16, 0x40), 0x112, "and no 17th");
    assert_eq!(px(first(0xA0) + 1, 0x47), 0x112, "a transparent pixel");
    assert_eq!(px(first(0xA0 + 24) + 4, 0x42), 0x0F0, "sprite 1's colour 2");
    assert_eq!(px(first(0xA0 + 72) + 4, 0x44), 0xF0F, "sprite 3's colour 3");
    assert_eq!(px(first(0xA0), 0x48), 0x112, "the row ends at VSTOP");
    // sprite 0 again, in front of the rectangle, and of sprite 2
    assert_eq!(px(0xE1, 0x80), 0xF00, "sprite 0 over the playfield");
    assert_eq!(px(0xE9, 0x80), 0x468, "the playfield past sprite 0");
    assert_eq!(px(0xDA, 0x7F), 0x112, "above sprite 0's second use");
    assert_eq!(px(0xDA, 0x88), 0xF00, "sprite 0 over sprite 2");
    assert_eq!(px(0xD5, 0x88), 0x0FF, "sprite 2 beside sprite 0");
    // sprite 2 behind the playfield: BPLCON2's PF2P = 1
    assert_eq!(px(0xE0, 0x90), 0x0FF, "sprite 2");
    assert_eq!(px(0xE1, 0x90), 0x468, "the playfield in front of sprite 2");
    // the attached pair: column c in colour 16 + c
    let pair: Vec<u16> = (0..16).map(|c| px(first(0x140) + c, 0xB0)).collect();
    let mut want = vec![0x112];
    want.extend([
        0xF00, 0x0F0, 0x00F, 0x0C0, 0xFF0, 0x0FF, 0xF0F, 0x00C, 0xF80, 0x8F0, 0x08F, 0xCC0, 0xFFF, 0x888, 0x444,
    ]);
    assert_eq!(pair, want);
    let hash = fnv1a(frame);
    println!("frame buffer hash: {hash:016X}");
    assert_eq!(hash, 0x977721423DB6A085, "the samples above say where a changed hash went wrong");
}

#[test]
fn paula_plays_four_channels_by_dma_and_requests_aud0_at_each_block() {
    use necro_vm::amiga::timing::{SAMPLE_TICKS, TICKS_PER_FRAME};
    let path = "tests/vm/amiga/audio.s";
    let mut m = Amiga::new(&boot_rom(&assemble_amiga(path))).unwrap();
    let mut t = Trace::default();
    let mut samples = vec![];
    for _ in 0..TICKS_PER_FRAME * 10 {
        m.tick(&mut t);
        if let Some((l, r)) = m.take_sample() {
            samples.extend([l, r]);
        }
    }
    let word = |at: usize| be16(&m.sys.chip, 0x10000 + at);
    let (blocks, frames) = (word(2), word(4));
    assert_eq!(word(0), 0x600D, "check {} failed; {blocks} blocks in {frames} frames", word(0));
    assert_eq!(samples.len() / 2, m.samples_before(m.cycle()));
    assert_eq!(m.cycle() / SAMPLE_TICKS, (TICKS_PER_FRAME * 10) / SAMPLE_TICKS);
    // one block is 32 bytes at period 214: 6848 CCKs; five frames are 355,255
    println!("{blocks} blocks of channel 0 in {frames} frames");
    assert_eq!(blocks, 52);
    // the loudest a side can be: channels 0 and 3 at 64 and 16, 1 and 2 at 48 and 32, on 127 or -128
    let (left, right): (Vec<i16>, Vec<i16>) = samples.chunks(2).map(|s| (s[0], s[1])).unzip();
    let range = |v: &[i16]| (*v.iter().min().unwrap(), *v.iter().max().unwrap());
    println!("left {:?}, right {:?}", range(&left), range(&right));
    assert!(range(&left).0 >= -2 * 128 * 80 && range(&left).1 <= 2 * 127 * 80);
    assert!(range(&right).0 >= -2 * 128 * 80 && range(&right).1 <= 2 * 127 * 80);
    let loud = samples.iter().filter(|&&s| s != 0).count();
    assert!(loud > samples.len() / 3, "{loud} of {} sample values are not 0", samples.len());
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let hash = fnv1a(&bytes);
    println!("{} samples, hash {hash:016X}", samples.len() / 2);
    assert_eq!(hash, 0x8DBE8998258DE392, "the samples' hash");
}

#[test]
fn a_snapshot_taken_while_paula_plays_runs_on_to_the_same_samples() {
    use necro_vm::amiga::timing::TICKS_PER_FRAME;
    use necro_vm::{Reader, Writer};
    let rom = boot_rom(&assemble_amiga("tests/vm/amiga/audio.s"));
    let mut m = Amiga::new(&rom).unwrap();
    let mut t = Trace::default();
    // the boot takes about two frames: by four, every channel plays
    for _ in 0..TICKS_PER_FRAME * 4 + 1234 {
        m.tick(&mut t);
    }
    assert!(m.sys.paula.ch.iter().all(|c| c.state == 2 || c.state == 3), "playing");
    let mut w = Writer::new();
    m.save(&mut w);
    let mems: Vec<_> = m.memories().into_iter().cloned().collect();
    let mut run = |m: &mut Amiga| {
        let mut out = vec![];
        for _ in 0..TICKS_PER_FRAME {
            m.tick(&mut t);
            out.extend(m.take_sample());
        }
        (out, m.state_hash())
    };
    let first = run(&mut m);
    let mut n = Amiga::new(&rom).unwrap();
    n.restore(&mut Reader::new(&w.buf));
    for (dst, src) in n.memories_mut().into_iter().zip(mems) {
        *dst = src;
    }
    assert_eq!(run(&mut n), first);
}

#[test]
fn the_controllers_reach_the_68000_through_the_counters_cia_a_and_potgor() {
    use necro_vm::Lane;
    let rom = boot_rom(&assemble_amiga("tests/vm/amiga/input.s"));
    let mut m = Amiga::new(&rom).unwrap();
    let mut t = Trace::default();
    t.enabled = true;
    let frames = |m: &mut Amiga, t: &mut Trace, n: u16| {
        let word = |m: &Amiga, a: usize| (m.sys.chip.read8(a) as u16) << 8 | m.sys.chip.read8(a + 1) as u16;
        while word(m, 0x10002) < n {
            m.tick(t);
            assert_eq!(m.halted(), None);
        }
    };
    frames(&mut m, &mut t, 3);
    m.input(1, 0b10101); // up, left, fire
    m.input(0, 5 | 0xFE << 8 | 1 << 17); // +5, -2, right button
    frames(&mut m, &mut t, 4);
    m.input(1, 0);
    m.input(0, 3 | 1 << 16); // +3, 0, left button only
    frames(&mut m, &mut t, 5);
    frames(&mut m, &mut t, 16);
    let word = |i: usize| (m.sys.chip.read8(0x10004 + i * 2) as u16) << 8 | m.sys.chip.read8(0x10005 + i * 2) as u16;
    let entry = |k: usize| [word(k * 4), word(k * 4 + 1), word(k * 4 + 2), word(k * 4 + 3)];
    // entry k is read at the (k+1)th vertical blank after the program starts; find the one with the joystick
    let first = (0..16).find(|&k| entry(k)[0] != 0).expect("the joystick showed");
    // the input arrives once 3 entries are stored, so the 4th read is the first to see it
    assert_eq!(first, 3);
    let up_left = entry(first);
    assert_eq!(up_left[0], 0x0200, "up + left");
    assert_eq!(up_left[1], 0xFE05, "mouse counters");
    assert_eq!(up_left[2] & 0xC0, 0x40, "fire: PA7 low, no left button: PA6 high");
    assert_eq!(up_left[3] & 0x0400, 0, "right button low in POTGOR");
    let next = entry(first + 1);
    assert_eq!(next[0], 0);
    assert_eq!(next[1], 0xFE08);
    assert_eq!(next[2] & 0xC0, 0x80, "left button only: PA6 low");
    assert_eq!(next[3] & 0x0400, 0x0400);
    let before = entry(first - 1);
    assert_eq!((before[0], before[1]), (0, 0));
    // idle, in full: CIA-A's PRA reads $FE (vAmiga v6.0b2 agrees, MAME 0.276 reads $DA) and POTGOR
    // $5500, its pot pins' data bits reading the pulled-up pins as the HRM describes (vAmiga v6.0b2
    // reads $0000, FS-UAE 3.1.66 $0000 then $0500): tools/vm/compare.py's known lists argue these
    assert_eq!(before[2], 0x00FE, "CIA-A PRA with nothing pressed");
    assert_eq!(before[3], 0x5500, "POTGOR with nothing connected");
    let pad: Vec<&str> = t.points.iter().filter(|p| p.lane == Lane::Pad).map(|p| p.text.as_str()).collect();
    assert_eq!(pad, ["joystick up left fire", "mouse +5,-2 right", "joystick centred", "mouse +3,+0 left"]);
}

/// Braces and brackets balance outside the strings, and no string is left open.
fn balanced(json: &str) -> bool {
    let (mut depth, mut in_str, mut escaped) = (vec![], false, false);
    for c in json.chars() {
        if in_str {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' | '[' => depth.push(c),
            '}' if depth.pop() != Some('{') => return false,
            ']' if depth.pop() != Some('[') => return false,
            _ => {}
        }
    }
    depth.is_empty() && !in_str
}

#[test]
fn the_state_json_describes_the_whole_machine() {
    let m = run_frames("examples/amiga/copperlist.s", 2);
    let s = m.state_json(&|_| Some(("main.s".to_string(), 7)));
    assert!(balanced(&s), "{s}");
    #[rustfmt::skip]
    let keys = [
        "machine", "frame", "scanline", "pixel", "cpu", "d", "a", "usp", "ssp", "sr", "flags", "pc", "ird", "irc",
        "instr", "next", "exception", "file", "line", "bus", "wait", "halted", "pad",
        "beam", "v", "h", "lof", "dmacon", "owner", "copper", "state", "waiting_for", "blitter", "busy", "zero", "x",
        "y", "channel", "denise", "bplcon0", "bplcon1", "bplcon2", "diw", "ddf", "colors", "sprites", "paula",
        "intena", "intreq", "channels", "cia_a", "cia_b", "tod", "icr", "mask", "overlay", "input",
    ];
    for k in keys {
        assert!(s.contains(&format!("\"{k}\":")), "no {k} in {s}");
    }
    assert!(s.starts_with(r#"{"machine":"amiga","#), "{s}");
    assert!(s.contains(r#""overlay":false"#), "{s}");
    let dmacon = &s[s.find(r#""dmacon":"#).unwrap()..];
    let dmacon = &dmacon[..dmacon.find('}').unwrap()];
    assert!(dmacon.contains(r#""COPEN""#), "{dmacon}");
    assert!(dmacon.contains(r#""BPLEN""#) && dmacon.contains(r#""DMAEN""#), "{dmacon}");
    assert!(s.contains(r#""line":7"#), "the source line of the instruction: {s}");
    // the program loops on `forever bra.s forever`
    assert!(s.contains(r#""instr":{"pc":"#) && s.contains(r#""text":"bra.s $"#), "{s}");
    assert!(s.contains(r#""bits":["VERTB"]"#), "VERTB pending, never cleared: {s}");
}

#[test]
fn breakpoints_stop_on_paula_sources_copper_fetches_blits_and_lines() {
    use necro_vm::amiga::timing::TICKS_PER_FRAME;
    use necro_vm::amiga::Breakpoint;
    use necro_vm::{Stop, Timeline};
    let mut tl = Timeline::new(run_frames("examples/amiga/copperlist.s", 2));
    // VERTB at the start of every frame, though nothing has cleared it since the last one
    assert_ne!(tl.m.sys.paula.intreq & 0x20, 0, "VERTB pending");
    tl.m.breakpoints = vec![Breakpoint::parse("int:VERTB").unwrap()];
    let Some(Stop::Breakpoint(why)) = tl.run(TICKS_PER_FRAME) else { panic!("no VERTB in a frame") };
    assert_eq!(why, "VERTB requested");
    assert_eq!(tl.m.sys.agnus.v, 0);
    // the copper restarts from COP1LC at every frame: its first fetch is there
    let lc1 = tl.m.sys.agnus.copper.lc1;
    assert_ne!(lc1, 0);
    tl.m.breakpoints = vec![Breakpoint::parse(&format!("copper:{lc1:06X}")).unwrap()];
    let Some(Stop::Breakpoint(why)) = tl.run(TICKS_PER_FRAME) else { panic!("no copper fetch at COP1LC") };
    assert_eq!(why, format!("copper instruction at {lc1:06X}"));
    assert_eq!(tl.m.sys.agnus.copper.pc, lc1 + 2, "it has read the first word");
    assert_eq!(tl.m.sys.agnus.v, 0);
    // a line
    tl.m.breakpoints = vec![Breakpoint::parse("line:100").unwrap()];
    let Some(Stop::Breakpoint(why)) = tl.run(TICKS_PER_FRAME) else { panic!("no line 100") };
    assert_eq!(why, "line 100");
    assert_eq!((tl.m.sys.agnus.v, tl.m.sys.agnus.h), (100, 0));
    // the first blit of blitter.s clears the screen: D only, 768 rows of 20 words
    let rom = boot_rom(&assemble_amiga("examples/amiga/blitter.s"));
    let mut tl = Timeline::new(Amiga::new(&rom).unwrap());
    tl.m.breakpoints = vec![Breakpoint::parse("blit").unwrap()];
    let Some(Stop::Breakpoint(why)) = tl.run(TICKS_PER_FRAME * 4) else { panic!("no blit") };
    assert_eq!(why, "blit started: BLTSIZE C014 (20 x 768 words)");
    assert_eq!(tl.m.sys.agnus.blitter.con0, 0x0100);
    assert!(tl.m.sys.agnus.blitter.busy);
    // once BBUSY reads set, the state shows the channel it runs next: D's cycle or the idle one
    tl.m.breakpoints.clear();
    tl.run(4);
    let s = tl.m.state_json(&|_| Some(("main.s".to_string(), 7)));
    assert!(s.contains(r#""busy":true"#) && s.contains(r#""use":"D""#), "{s}");
    assert!(s.contains(r#""channel":"D""#) || s.contains(r#""channel":"-""#), "{s}");
}

#[test]
fn the_lanes_show_the_copper_the_custom_registers_and_paula() {
    use necro_vm::amiga::timing::TICKS_PER_FRAME;
    use necro_vm::Lane;
    let mut m = run_frames("examples/amiga/copperlist.s", 2);
    let mut t = Trace::on();
    for _ in 0..TICKS_PER_FRAME {
        m.tick(&mut t);
    }
    let points = |t: &Trace, lane| t.points.iter().filter(|p| p.lane == lane).cloned().collect::<Vec<_>>();
    let copper = points(&t, Lane::Copper);
    assert!(copper.iter().any(|p| p.kind == "MOVE" && p.text.starts_with("MOVE COLOR00=")), "{copper:?}");
    assert!(copper.iter().any(|p| p.kind == "WAIT"), "{copper:?}");
    assert!(t.runs.iter().any(|r| r.lane == Lane::Copper && r.kind == "waiting"));
    let custom = points(&t, Lane::Custom);
    assert!(custom.iter().any(|p| p.text.starts_with("COLOR00 = ") && p.text.ends_with(" (copper)")), "{custom:?}");

    let mut m = Amiga::new(&boot_rom(&assemble_amiga("examples/amiga/audio.s"))).unwrap();
    let mut t = Trace::on();
    for _ in 0..3 * TICKS_PER_FRAME {
        m.tick(&mut t);
    }
    let paula = points(&t, Lane::Paula);
    assert!(paula.iter().any(|p| p.kind == "block" && p.text.starts_with("ch0 block ")), "{paula:?}");
    assert!(paula.iter().any(|p| p.kind == "on" && p.text == "ch0 on"), "{paula:?}");
    assert!(!t.points.iter().any(|p| p.lane == Lane::Audio) && !t.runs.iter().any(|r| r.lane == Lane::Audio));
}

#[test]
fn a_blit_is_one_run_on_the_blitter_lane_from_bltsize_to_its_last_d_write() {
    use necro_vm::Lane;
    let mut m = Amiga::new(&boot_rom(&assemble_amiga("examples/amiga/blitter.s"))).unwrap();
    let mut t = Trace::on();
    let (mut started, mut last_d) = (None, None);
    for _ in 0..necro_vm::amiga::timing::TICKS_PER_FRAME * 10 {
        let c = m.cycle();
        m.tick(&mut t);
        assert_eq!(m.halted(), None);
        if m.sys.happened.blit.is_some() {
            started = Some(c);
        }
        if m.sys.happened.dma_write.is_some() {
            last_d = Some(c);
        }
        if started.is_some() && !m.sys.agnus.blitter.busy {
            break;
        }
    }
    let blits: Vec<_> = t.runs.iter().filter(|r| r.lane == Lane::Blitter).collect();
    assert_eq!(blits.len(), 1, "{blits:?}");
    let b = blits[0];
    assert_eq!((b.kind, b.text.as_str()), ("blit", "D lf=00 20x768 asc"), "the clear");
    assert_eq!((Some(b.from), Some(b.to)), (started, last_d));
    let bltsize = t.points.iter().find(|p| p.lane == Lane::Custom && p.text.starts_with("BLTSIZE = ")).unwrap();
    assert_eq!(bltsize.cycle, b.from);
}
