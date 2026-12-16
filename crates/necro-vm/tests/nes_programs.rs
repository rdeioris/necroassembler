//! The NES timing programs in tests/vm/nes (compared with MAME by tools/vm/compare.py --target
//! nes): each runs to its end ($A5 at $07FF) and its measurements are what the NESdev wiki gives.
//! Most of them MAME 0.276 doesn't model (compare.py's KNOWN_NES_MAME_DIFFERENCES), so these are
//! the checks that hold them.
//!
//! A poll's results are the rounds X it took at offsets o = 0-8, its round k reading at
//! first + o + 9 (k - 1): every cycle is read at some offset, so the earliest read that saw the
//! flag is the first cycle a read sees it (`seen`).

mod common;

use common::assemble_for;
use necro_vm::nes::Nes;
use necro_vm::{Machine, Trace};

/// Runs `path` until it finishes (at most 1200 frames) and returns its RAM.
fn run(path: &str) -> Vec<u8> {
    let mut nes = Nes::new(&assemble_for("nes", path)).unwrap();
    let mut t = Trace::default();
    while nes.bus.ram.bytes()[0x7FF] != 0xA5 {
        assert!(nes.bus.ppu.frame_count < 1200, "{path} didn't finish");
        nes.tick(&mut t);
        assert!(nes.halted().is_none(), "{path} halted: {:?}", nes.halted());
    }
    nes.bus.ram.bytes().to_vec()
}

/// The first cycle (from the poll's first read at offset 0) a read saw the flag, from nine rounds.
fn seen(rounds: &[u8]) -> u32 {
    assert_eq!(rounds.len(), 9);
    rounds.iter().enumerate().map(|(o, &k)| o as u32 + 9 * (k as u32 - 1)).min().unwrap()
}

#[test]
fn power() {
    let ram = run("tests/vm/nes/power.s");
    assert_eq!(&ram[0x7F0..0x7F5], &[0, 0, 0, 0xFD, 0x34], "A, X, Y, S and P (I set) after RESET");
    assert_eq!(ram[0x7F5], 0xA0, "the vertical blank and overflow flags set at power-on");
    let first = u16::from_le_bytes([ram[0x7F7], ram[0x7F8]]) as u32;
    assert!((27_384 - 13..27_384 + 13).contains(&(first * 12 + 50)), "the first vertical blank about cycle 27,384");
    assert_eq!(ram[0x7FB] & 0x40, 0x40, "the frame IRQ flag, $4017 being $00 at power-on");
}

#[test]
fn race() {
    let ram = run("tests/vm/nes/race.s");
    for n in 0..3 {
        for j in 0..8 {
            let i = n * 8 + j;
            let dot = 3 * j as i32 - 14 + n as i32;
            let (first, second, nmis) = (ram[0x300 + i] & 0x80, ram[0x318 + i] & 0x80, ram[0x330 + i]);
            let want = match dot {
                ..=-2 => (0, 0x80, 1),  // before: the flag rises later, the NMI comes
                -1 => (0, 0, 0),        // the dot before: it never rises this frame
                0 | 1 => (0x80, 0, 0),  // its dot or the next: read set, the NMI doesn't come
                _ => (0x80, 0, 1),      // later: read set, the NMI came
            };
            assert_eq!((first, second, nmis), want, "a read {dot} dots from the flag rising");
        }
    }
}

#[test]
fn oam_dma_takes_513_cycles_or_514_with_the_alignment_cycle() {
    let ram = run("tests/vm/nes/oamdma.s");
    let none = seen(&ram[0x300..0x309]);
    assert_eq!(none - seen(&ram[0x309..0x312]), 513);
    assert_eq!(none - (seen(&ram[0x312..0x31B]) + 1), 514, "written a cycle later");
}

#[test]
fn dmc_dma_takes_3_cycles_a_load_and_4_a_reload() {
    let ram = run("tests/vm/nes/dmcdma.s");
    let none = seen(&ram[0x300..0x309]);
    assert_eq!(none - seen(&ram[0x309..0x312]), 3);
    assert_eq!(none - (seen(&ram[0x312..0x31B]) + 1), 3, "written a cycle later");
    assert_eq!(none - seen(&ram[0x31B..0x324]), 3 + 16 * 4);
}

#[test]
fn the_frame_irq_flag_is_read_set_29828_cycles_after_the_reset() {
    let ram = run("tests/vm/nes/frameirq.s");
    // reads from W + 29782: the sequence restarts on the first get cycle 3 or more cycles after the
    // write (4 after p = 0's, on a get cycle; 3 after p = 1's: the same cycle), and sets the flag on
    // its cycle 29828, which that cycle's read sees
    assert_eq!(29782 + seen(&ram[0x300..0x309]), 4 + 29828);
    assert_eq!(29782 + seen(&ram[0x309..0x312]), 3 + 29828);
}

#[test]
fn sprite_0_hit_on_dot_x_plus_2() {
    let ram = run("tests/vm/nes/sprite0.s");
    for (n, x) in [40u32, 41, 42].into_iter().enumerate() {
        // dots from T's (line 241 dot 1) to line 100 dot x + 2; the first read starting on or after it
        let dot = 7160 + 100 * 341 + x + 2;
        assert_eq!(13709 + seen(&ram[0x300 + 9 * n..0x309 + 9 * n]), dot.div_ceil(3), "X = {x}");
    }
}

#[test]
fn sprite_overflow_on_line_99_dot_130() {
    let ram = run("tests/vm/nes/overflow.s");
    // eight sprites copied from dot 65 (8 dots each), the ninth's Y read on dot 129
    assert_eq!(13621 + seen(&ram[0x300..0x309]), (7160 + 99 * 341 + 130u32).div_ceil(3));
}

#[test]
fn an_odd_frame_with_rendering_on_is_a_dot_short() {
    let ram = run("tests/vm/nes/oddframe.s");
    // rendering off: the second rise is 178684 dots on, a read in T + 59562 is the first to see
    // it, and the one in T + 59561 starts the dot before: the flag doesn't rise (the poll wraps)
    assert_eq!(ram[0x300], 9);
    assert!(ram[0x301] > 100, "the dot before: a frame more");
    assert_eq!(&ram[0x302..0x309], &[8; 7]);
    // rendering on: the pre-render line before it skipped a dot, T + 59561 starts on its dot
    assert_eq!(59497 + seen(&ram[0x309..0x312]), 59561);
}
