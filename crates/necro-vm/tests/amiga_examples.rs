//! Every Amiga example, run in the machine: no halt, nothing unmapped, and the picture (and, where
//! there is music, the sound) each makes in its first frames, by hash. Each picture was checked by eye
//! against its header comment before its hash went in the table: `NECRO_DUMP_FRAMES=1` writes them
//! as `target/amiga-frames/<name>.ppm`. Also: a snapshot taken in the middle of a blit and of a CIA
//! access restores into a fresh machine that runs on to the same state.

#[path = "common/amiga.rs"]
mod amiga_common;
use amiga_common::*;
use necro_vm::amiga::timing::{FRAME_H, FRAME_W, TICKS_PER_FRAME};
use necro_vm::amiga::Amiga;
use necro_vm::m68k::causes::E_CLOCK;
use necro_vm::{fnv64, Machine, Reader, Trace, Writer, FNV_START};

/// Each example, the frames it runs, its frame buffer's hash then and its samples' hash where it
/// plays. Five frames, or about five after its display comes on for the examples that first build
/// their picture (and sound) with the 68000 alone.
#[rustfmt::skip]
const EXAMPLES: &[(&str, u64, u64, Option<u64>)] = &[
    ("audio",      5,  0x20691019823AD6A5, Some(0x7EEBCDF273EEB78E)),
    ("blitter",    10, 0x74C3B1CB071A79AD, None), // the display comes on in frame 6
    ("bounce",     5,  0x1531FB99BD935DE5, None),
    ("copper",     14, 0x51610FD24C617375, Some(0x2939DD9AC4D62596)), // in frame 10: the drums are made first
    ("copperlist", 5,  0xB7D8AF281B873CFD, None),
    ("dma",        5,  0xD56F99D70A368275, None),
    ("input",      5,  0xA4339341528FB53D, None),
    ("interrupts", 5,  0xE089DDF5D435BA75, None),
    ("scroll",     21, 0xA0B22AB7201889C5, None), // in frame 16: two 640 x 512 planes are drawn first
    ("sprites",    5,  0x34332FF26E2EB235, None),
    ("video",      10, 0x596F01557C2E127D, None), // in frame 6
];

/// What an example left after `frames` frames: the machine and the samples it made (left, right).
fn run_example(name: &str, frames: u64) -> (Amiga, Vec<i16>) {
    let path = format!("examples/amiga/{name}.s");
    let mut m = Amiga::new(&boot_rom(&assemble_amiga(&path))).unwrap();
    let mut t = Trace::default();
    let mut samples = vec![];
    for _ in 0..frames * TICKS_PER_FRAME {
        m.tick(&mut t);
        if let Some(h) = m.halted() {
            panic!("{name} halted at cycle {}: {h}", m.cycle());
        }
        if let Some(what) = &m.sys.happened.unmapped {
            panic!("{name} at cycle {}, PC {:06X}: {what}", m.cycle(), m.cpu.instr_pc() & 0xFF_FFFF);
        }
        if let Some((l, r)) = m.take_sample() {
            samples.extend([l, r]);
        }
    }
    (m, samples)
}

/// Writes the frame buffer as a binary PPM, each 4-bit component scaled to 8 bits.
fn dump_ppm(name: &str, frame: &[u8]) {
    let dir = repo("target/amiga-frames");
    std::fs::create_dir_all(&dir).unwrap();
    let mut out = format!("P6\n{FRAME_W} {FRAME_H}\n255\n").into_bytes();
    for px in frame.chunks(2) {
        let c = u16::from_le_bytes([px[0], px[1]]);
        out.extend([(c >> 8 & 15) as u8 * 17, (c >> 4 & 15) as u8 * 17, (c & 15) as u8 * 17]);
    }
    std::fs::write(dir.join(format!("{name}.ppm")), out).unwrap();
}

#[test]
fn every_example_runs_and_shows_its_picture() {
    let dump = std::env::var("NECRO_DUMP_FRAMES").is_ok_and(|v| v == "1");
    let mut wrong = vec![];
    for &(name, frames, want, want_sound) in EXAMPLES {
        let (m, samples) = run_example(name, frames);
        let frame = m.sys.denise.frame.bytes();
        if dump {
            dump_ppm(name, frame);
        }
        let hash = fnv64(FNV_START, frame);
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let sound = want_sound.map(|_| fnv64(FNV_START, &bytes));
        if sound.is_some() {
            assert!(samples.iter().any(|&s| s != 0), "{name} is silent");
        }
        println!("{name}: frame 0x{hash:016X}, samples {}", sound.map_or("-".into(), |s| format!("0x{s:016X}")));
        if (hash, sound) != (want, want_sound) {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "changed (look at the pictures with NECRO_DUMP_FRAMES=1): {wrong:?}");
}

/// Saves `m` (its state and a copy of its memories), runs it `ticks` on, then restores the copy into
/// a fresh machine with the same ROM and runs that as far: both must reach the same state and make
/// the same samples.
fn snapshot_runs_on(m: &mut Amiga, rom: &[u8], ticks: u64, what: &str) {
    let mut w = Writer::new();
    m.save(&mut w);
    let mems: Vec<_> = m.memories().into_iter().cloned().collect();
    let saved = m.state_hash();
    let run = |m: &mut Amiga| {
        let mut t = Trace::default();
        let mut samples = vec![];
        for _ in 0..ticks {
            m.tick(&mut t);
            samples.extend(m.take_sample());
        }
        (m.state_hash(), samples)
    };
    let first = run(m);
    let mut n = Amiga::new(rom).unwrap();
    let mut r = Reader::new(&w.buf);
    n.restore(&mut r);
    assert!(r.done(), "{what}: the snapshot was not read to its end");
    for (dst, src) in n.memories_mut().into_iter().zip(mems) {
        *dst = src;
    }
    assert_eq!(n.state_hash(), saved, "{what}: the restored machine is not the one saved");
    let second = run(&mut n);
    assert_eq!(second.0, first.0, "{what}: the restored machine went another way");
    assert_eq!(second.1, first.1, "{what}: the restored machine made other samples");
}

/// Ticks `m` until `at` holds, for at most `frames` frames.
fn run_until(m: &mut Amiga, frames: u64, what: &str, at: impl Fn(&Amiga) -> bool) {
    let mut t = Trace::default();
    for _ in 0..frames * TICKS_PER_FRAME {
        if at(m) {
            return;
        }
        m.tick(&mut t);
        assert_eq!(m.halted(), None);
    }
    panic!("never {what}");
}

#[test]
fn a_snapshot_in_a_cia_wait_or_a_blit_restores_exactly() {
    let e_clock = |m: &Amiga| m.cpu.waiting == Some(E_CLOCK);
    for name in ["copper", "blitter"] {
        let rom = boot_rom(&assemble_amiga(&format!("examples/amiga/{name}.s")));
        let mut m = Amiga::new(&rom).unwrap();
        // the ROM's first CIA access (it clears the overlay): two ticks into the E clock wait
        run_until(&mut m, 1, "in an E clock wait", e_clock);
        let two_on = m.cycle() + 2;
        run_until(&mut m, 1, "two ticks on", |m| m.cycle() == two_on);
        assert!(e_clock(&m), "{name}: still waiting for the E clock");
        snapshot_runs_on(&mut m, &rom, TICKS_PER_FRAME, &format!("{name}, in a CIA access"));
        if name == "blitter" {
            // a bob's blit in a running frame, 100 ticks in
            run_until(&mut m, 8, "blitting after frame 7", |m| {
                m.cycle() > 7 * TICKS_PER_FRAME && m.sys.agnus.blitter.busy
            });
            let later = m.cycle() + 100;
            run_until(&mut m, 1, "100 ticks on", |m| m.cycle() == later);
            assert!(m.sys.agnus.blitter.busy, "still blitting");
            snapshot_runs_on(&mut m, &rom, TICKS_PER_FRAME, "blitter.s, in a blit");
        } else {
            // the copper list and the music running: in the middle of a frame once the display is on
            run_until(&mut m, 12, "on line 150 of frame 11", |m| {
                m.cycle() > 10 * TICKS_PER_FRAME && m.sys.agnus.v == 150
            });
            snapshot_runs_on(&mut m, &rom, TICKS_PER_FRAME, "copper.s, in a frame");
        }
    }
}
