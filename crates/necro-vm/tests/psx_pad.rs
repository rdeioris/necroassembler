//! The digital pad on a real program: examples/psx/input.s reads the buttons pressed through the
//! timeline's input, and going back and forth over the press replays it.

mod common;

use common::assemble;
use necro_vm::psx::Psx;
use necro_vm::{Machine, Timeline};

/// One NTSC frame, about.
const FRAME: u64 = 564_480;
const LEFT: u32 = 1 << 7;
const CROSS: u32 = 1 << 14;
const S1: usize = 17; // input.s: the buttons, 1 = pressed
const S2: usize = 18; // input.s: the diamond's x

#[test]
fn the_program_sees_the_buttons_pressed_and_a_replay_sees_them_again() {
    let exe = assemble("examples/psx/input.s");
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    assert_eq!(t.run(4 * FRAME), None);
    assert_eq!(t.m.cpu.regs[S1], 0, "nothing pressed");
    assert_eq!(t.m.cpu.regs[S2], 160, "the diamond hasn't moved");

    let pressed = t.cycle();
    t.set_input(0, LEFT | CROSS);
    assert_eq!(t.run(4 * FRAME), None);
    assert_eq!(t.m.cpu.regs[S1], LEFT | CROSS);
    let x = t.m.cpu.regs[S2];
    assert!(x < 160, "Left moved the diamond left: x {x}");
    let end = t.cycle();
    let hash = t.m.state_hash();

    t.seek(pressed - FRAME);
    assert_eq!(t.m.cpu.regs[S1], 0, "before the press");
    t.seek(end);
    assert_eq!(t.m.state_hash(), hash, "the press replayed the same");

    // pressing nothing from the start of the press on changes that future
    t.seek(pressed);
    t.set_input(0, 0);
    assert_eq!(t.frontier(), pressed, "the old future is gone");
    t.run(end - pressed);
    assert_eq!((t.m.cpu.regs[S1], t.m.cpu.regs[S2]), (0, 160));
}

#[test]
fn the_d_pad_steers_the_ball_in_steer_s() {
    const UP: u32 = 1 << 4;
    let exe = assemble("examples/psx/steer.s");
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    assert_eq!(t.run(4 * FRAME), None);
    let (across, down) = (19, 20); // $s3, $s4
    assert_eq!((t.m.cpu.regs[across], t.m.cpu.regs[down]), (2, 2), "right and down, untouched");
    t.set_input(0, LEFT | UP);
    assert_eq!(t.run(4 * FRAME), None);
    assert_eq!((t.m.cpu.regs[across] as i32, t.m.cpu.regs[down] as i32), (-2, -2), "turned left and up");
}
