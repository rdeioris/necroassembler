//! examples/psx/synth.s: the arpeggio plays by itself, a button plays the lead on voice 3, and
//! the scope reads both voices back from the SPU's capture buffers.

mod common;

use common::assemble;
use necro_vm::psx::Psx;
use necro_vm::Timeline;

/// One NTSC frame, about.
const FRAME: u64 = 564_480;
const CROSS: u32 = 1 << 14;
const SCOPE1: usize = 0x10_0000; // synth.s: the samples read back, 256 halfwords each
const SCOPE3: usize = 0x10_0200;

/// The largest sample in the 256 at `at` in RAM.
fn loudest(p: &Psx, at: usize) -> i32 {
    (0..256).map(|k| (p.sys.ram.read16(at + 2 * k) as i16 as i32).abs()).max().unwrap()
}

#[test]
fn the_scope_shows_the_arpeggio_and_the_lead_once_a_button_is_held() {
    let exe = assemble("examples/psx/synth.s");
    let mut t = Timeline::new(Psx::new(&exe, None).unwrap());
    assert_eq!(t.run(6 * FRAME), None);
    assert!(loudest(&t.m, SCOPE1) > 1000, "voice 1's arpeggio is on the scope: {}", loudest(&t.m, SCOPE1));
    assert_eq!(loudest(&t.m, SCOPE3), 0, "no lead yet");

    t.set_input(0, CROSS);
    assert_eq!(t.run(6 * FRAME), None);
    assert_eq!(t.m.cpu.regs[22], 69, "$s6: the lead plays A4");
    assert!(loudest(&t.m, SCOPE3) > 1000, "voice 3 on the scope: {}", loudest(&t.m, SCOPE3));

    t.set_input(0, 0);
    assert_eq!(t.run(60 * FRAME), None);
    assert_eq!(t.m.cpu.regs[22], 0, "let go");
    assert!(loudest(&t.m, SCOPE3) < 100, "the release has faded out: {}", loudest(&t.m, SCOPE3));
}
