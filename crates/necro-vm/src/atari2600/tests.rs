//! The machine's tests: the TIA's positions, HMOVE, collisions and WSYNC, on the TIA alone or
//! through programs.

use super::input::Input;
use super::tia::{reg, Tia};
use super::timing::*;
use super::*;

/// A TIA stepped one CPU cycle at a time, as the bus does.
struct Beam {
    tia: Tia,
    input: Input,
}

impl Beam {
    fn new() -> Beam {
        Beam { tia: Tia::new(), input: Input::default() }
    }

    /// A CPU cycle with no write.
    fn step(&mut self) {
        self.tia.step(&self.input);
    }

    /// A CPU cycle writing `v` to `a`.
    fn write(&mut self, a: u8, v: u8) {
        self.tia.write(a, v);
        self.step();
    }

    /// Steps until CPU cycle `k` of a line is next (the next line's if the beam is past it).
    fn run_to_cycle(&mut self, k: u8) {
        self.step();
        while self.tia.hclock != 3 * k {
            self.step();
        }
    }

    /// Steps to the start of the next line.
    fn next_line(&mut self) {
        self.run_to_cycle(0);
    }

    /// Frame row `row`'s pixels with colour `c`.
    fn pixels(&self, row: u16, c: u8) -> Vec<usize> {
        (0..WIDTH).filter(|&x| self.tia.frame.read8(row as usize * WIDTH + x) == c).collect()
    }
}

/// Where player 0 (8 pixels wide, all set) is drawn on the line after a RESP0 written in CPU
/// cycle `k` of a line: its first pixel.
fn resp0_at(k: u8) -> usize {
    let mut b = Beam::new();
    b.write(reg::COLUP0, 0x1E);
    b.write(reg::GRP0, 0xFF);
    b.run_to_cycle(k);
    b.write(reg::RESP0, 0);
    let line = b.tia.line;
    b.next_line();
    b.next_line();
    let px = b.pixels(line + 1, 0x1E);
    assert_eq!(px.len(), 8, "{px:?}");
    px[0]
}

#[test]
fn resp0_puts_the_player_5_pixels_after_the_beam() {
    // Towers' table: a STA RESP0 ending on CPU cycle N (written in cycle N - 1) is CLK 3N, pixel
    // 3N - 68, and the player starts 5 pixels on
    for n in [23u8, 24, 25, 26, 40, 60, 70] {
        let want = 3 * n as usize - 68 + 5;
        assert_eq!(resp0_at(n - 1), want % WIDTH, "STA RESP0 ending at cycle {n}");
    }
    // during HBLANK: pixel 3 (ESTIMATE: timing::HBLANK_RESET_LEAD)
    for n in [3u8, 10, 22] {
        assert_eq!(resp0_at(n - 1), 3, "STA RESP0 ending at cycle {n}");
    }
}

/// Player 0 reset at pixel 52 + 5 = 57 (STA RESP0 ending on cycle 40, see `resp0_at`), then
/// HMP0 = `hm` and an HMOVE written in cycle `k` of a later line: player 0's first pixel on the
/// line after the HMOVE's, and whether the comb (pixels 0-7 black over a white background) is on
/// the HMOVE's line.
fn hmove(hm: u8, k: u8) -> (usize, bool) {
    let mut b = Beam::new();
    b.write(reg::COLUBK, 0x0E);
    b.write(reg::COLUP0, 0x1E);
    b.write(reg::GRP0, 0xFF);
    b.write(reg::HMP0, hm);
    b.run_to_cycle(39);
    b.write(reg::RESP0, 0);
    b.run_to_cycle(k);
    b.write(reg::HMOVE, 0);
    let line = b.tia.line;
    for _ in 0..3 {
        b.next_line();
    }
    // a late HMOVE moves the player in the next line's HBLANK
    let px = b.pixels(line + 1, 0x1E);
    assert_eq!(px.len(), 8, "{px:?}");
    let comb = b.pixels(line, 0x00) == (0..8).collect::<Vec<_>>();
    (px[0], comb)
}

#[test]
fn hmove_moves_by_hmp0_with_the_comb() {
    // an HMOVE right after WSYNC (cycle 0): HMP0's value to the left, and the 8 black pixels
    let x = 57;
    for (hm, dx) in [(0x00u8, 0i32), (0x10, 1), (0x70, 7), (0x80, -8), (0xF0, -1), (0x30, 3)] {
        let (at, comb) = hmove(hm, 0);
        assert_eq!(at as i32, x - dx, "HMP0 = {hm:02X}");
        assert!(comb);
    }
    // the usual STA WSYNC / STA HMOVE, written in cycle 2: all of +7 and -8 still
    assert_eq!(hmove(0x70, 2), (50, true));
    assert_eq!(hmove(0x80, 2), (65, true));
    // one written in cycle 19 (clock 60) still extends HBLANK, but its compares start on clock 70:
    // two extra clocks in HBLANK (70 and 74), the rest lost, so 8 pixels to the right and 2 back;
    // one written in cycle 20 (clock 63) is too late for both, as in MAME
    assert_eq!(hmove(0x30, 19), (63, true));
    assert_eq!(hmove(0x30, 20), (57, false));
}

#[test]
fn an_hmclr_mid_hmove_leaves_the_latch_set_and_the_player_drifting() {
    // P0 at 57, HMP0 = $70 (7 left), HMOVE in cycle 0; then HMCLR in cycle 15 (clock 48): the
    // counter has passed 8 (HMCLR's 0) on clock 41, so P0's latch never matches again
    let mut b = Beam::new();
    b.write(reg::COLUP0, 0x1E);
    b.write(reg::GRP0, 0xFF);
    b.write(reg::HMP0, 0x70);
    b.run_to_cycle(39);
    b.write(reg::RESP0, 0);
    b.run_to_cycle(0);
    b.write(reg::HMOVE, 0);
    let line = b.tia.line;
    b.run_to_cycle(15);
    b.write(reg::HMCLR, 0);
    for _ in 0..5 {
        b.next_line();
    }
    let at = |b: &Beam, l: u16| b.pixels(l, 0x1E)[0];
    // the HMOVE's line: 16 extra clocks (clocks 13 to 73) before HBLANK ends on clock 76 (and the
    // comb's 8 right)
    assert_eq!(at(&b, line), 57 + 8 - 16);
    // then 17 a line, every 4 clocks of HBLANK, until the next HMOVE
    for l in line + 1..line + 3 {
        assert_eq!(at(&b, l), (at(&b, l - 1) + WIDTH - 17) % WIDTH, "line {l}");
    }
    assert!(b.tia.objects[0].moving && !b.tia.objects[1].moving);
    // an HMOVE with HMP0 = 0 matches on clock 41 and stops it
    b.run_to_cycle(0);
    b.write(reg::HMOVE, 0);
    let line = b.tia.line;
    b.next_line();
    b.next_line();
    b.next_line();
    assert_eq!(at(&b, line + 1), at(&b, line));
    assert_eq!(at(&b, line + 2), at(&b, line));
    assert!(!b.tia.objects[0].moving && b.tia.hmove_clock.is_none());
}

#[test]
fn a_late_hmove_on_cycle_73_moves_8_more_without_the_comb() {
    // Towers: an HMOVE at cycle 74 (written in cycle 73) moves 8 + value pixels left, no comb
    for (hm, dx) in [(0x00u8, 8i32), (0x30, 11), (0x80, 0), (0x70, 15)] {
        let (at, comb) = hmove(hm, 73);
        assert_eq!(at as i32, 57 - dx, "HMP0 = {hm:02X}");
        assert!(!comb);
    }
}

#[test]
fn players_and_the_playfield_collide_until_cxclr() {
    let mut b = Beam::new();
    b.write(reg::GRP0, 0x80);
    b.run_to_cycle(30); // pixel 3 × 31 - 68 + 5 = 30
    b.write(reg::RESP0, 0);
    b.next_line();
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0, "no playfield yet");
    b.write(reg::PF1, 0x08); // playfield bit 8: pixels 32-35
    b.next_line();
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0, "the player is at 30");
    b.write(reg::PF1, 0x10); // bit 7: pixels 28-31
    b.next_line();
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0x80, "CXP0FB: P0 and PF");
    b.write(reg::PF1, 0);
    b.write(reg::CXCLR, 0);
    b.next_line();
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0);
    // the ball on the player: CXP0FB bit 6; and the player over the ball's colour
    b.write(reg::ENABL, 2);
    b.run_to_cycle(29); // the ball at pixel 3 × 30 - 68 + 4 = 26, 8 wide
    b.write(reg::CTRLPF, 0x30);
    b.run_to_cycle(29);
    b.write(reg::RESBL, 0);
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0x40);
    assert_eq!(b.tia.read(0x06, &b.input), 0);
}

#[test]
fn vblank_latches_no_collisions() {
    // ESTIMATE (MAME 0.276): P0 over the playfield with VBLANK on latches nothing
    let mut b = Beam::new();
    b.write(reg::GRP0, 0xFF);
    b.write(reg::PF1, 0xFF);
    b.run_to_cycle(30);
    b.write(reg::RESP0, 0);
    b.write(reg::VBLANK, 2);
    b.write(reg::CXCLR, 0);
    b.next_line();
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0);
    b.write(reg::VBLANK, 0);
    b.next_line();
    b.next_line();
    assert_eq!(b.tia.read(0x02, &b.input), 0x80);
}

#[test]
fn a_player_under_the_comb_latches_its_collision() {
    // ESTIMATE (MAME 0.276; tests/vm/atari2600/collisions.s, k = 2): P0 one pixel at pixel 3 over
    // PF0 (pixels 0-15), on the line of an HMOVE (HMP0 = 0) after WSYNC: black, but P0-PF latches
    let mut b = Beam::new();
    b.write(reg::COLUBK, 0x0E);
    b.write(reg::COLUP0, 0x1E);
    b.write(reg::COLUPF, 0x2E);
    b.run_to_cycle(9);
    b.write(reg::RESP0, 0);
    b.write(reg::PF0, 0xF0);
    b.next_line();
    b.write(reg::HMOVE, 0);
    let line = b.tia.line;
    b.write(reg::GRP0, 0x80);
    b.write(reg::CXCLR, 0);
    b.next_line();
    b.write(reg::GRP0, 0);
    assert_eq!(b.pixels(line, 0x00), (0..8).collect::<Vec<_>>(), "the comb");
    assert!(b.pixels(line, 0x1E).is_empty());
    assert_eq!(b.tia.read(0x02, &b.input), 0x80, "CXP0FB: P0 and PF under the comb");
    // without the HMOVE: drawn at pixel 3, and the same latch
    b.write(reg::GRP0, 0x80);
    b.write(reg::CXCLR, 0);
    let line = b.tia.line;
    b.next_line();
    b.write(reg::GRP0, 0);
    assert_eq!(b.pixels(line, 0x1E), [3]);
    assert_eq!(b.tia.read(0x02, &b.input), 0x80);
}

/// A 4 KB cartridge with `code` at $F000 and the vectors pointing there.
pub(crate) fn rom(code: &[u8]) -> Vec<u8> {
    let mut r = vec![0xEA; 0x1000];
    r[..code.len()].copy_from_slice(code);
    r[0xFFC] = 0x00;
    r[0xFFD] = 0xF0;
    r
}

fn run(m: &mut Atari2600, cycles: u64) {
    let mut t = Trace::default();
    for _ in 0..cycles {
        m.tick(&mut t);
    }
}

#[test]
fn wsync_holds_the_cpu_to_the_end_of_the_line() {
    // STA WSYNC; NOPs × n; STA WSYNC; JMP *
    for n in [0usize, 5, 20] {
        let mut code = vec![0x85, 0x02];
        code.extend(std::iter::repeat_n(0xEA, n));
        code.extend([0x85, 0x02, 0x4C]);
        let at = 0xF000 + code.len() as u16 - 1;
        code.extend([at as u8, (at >> 8) as u8]);
        let mut m = Atari2600::new(&rom(&code)).unwrap();
        let mut t = Trace::default();
        let mut stalls = vec![];
        let mut run = 0;
        let mut first_after = vec![];
        for _ in 0..400 {
            m.tick(&mut t);
            if matches!(m.last_tick, Tick::Stalled { .. }) {
                run += 1;
            } else if run > 0 {
                stalls.push(run);
                // the first cycle after the stall is the line's first: clocks 0-2
                first_after.push(m.bus.tia.hclock);
                run = 0;
            }
        }
        // the first STA WSYNC: RESET's 7 cycles, then its 3; its write in cycle 9 of the line
        // holds cycles 10-75: 66 cycles
        assert_eq!(stalls[0], 66);
        // the second: written in cycle 2 + 2n of its line, held to cycle 75
        assert_eq!(stalls[1], 75 - (2 + 2 * n as u64));
        assert!(first_after.iter().all(|&c| c == 3), "{first_after:?}");
    }
}

#[test]
fn the_timer_through_the_bus() {
    // LDA #3; STA TIM8T; LDX INTIM; STX $80; loop: LDA TIMINT; BPL loop; LDY INTIM; STY $81; JMP *
    let code = [
        0xA9, 0x03, 0x8D, 0x95, 0x02, 0xAE, 0x84, 0x02, 0x86, 0x80, 0xAD, 0x85, 0x02, 0x10, 0xFB, 0xAC, 0x84, 0x02,
        0x84, 0x81, 0x4C, 0x14, 0xF0,
    ];
    let mut m = Atari2600::new(&rom(&code)).unwrap();
    run(&mut m, 200);
    // the read of INTIM 4 cycles after the write: 3 - 1
    assert_eq!(m.bus.riot.ram.read8(0), 2);
    // a loop of 7 cycles sees the flag; INTIM then reads the count since the underflow, from $FF
    let after = m.bus.riot.ram.read8(1);
    assert!((0xF0..=0xFE).contains(&after), "{after:02X}");
    assert!(!m.bus.riot.flag, "INTIM's read cleared the flag");
}

#[test]
fn save_and_restore_continue_identically() {
    // INC $80; STA WSYNC; STA RESP0; LDA $80; STA COLUBK; STA GRP0; STA HMOVE; JMP $F000
    let code = [0xE6, 0x80, 0x85, 0x02, 0x85, 0x10, 0xA5, 0x80, 0x85, 0x09, 0x85, 0x1B, 0x85, 0x2A, 0x4C, 0x00, 0xF0];
    let r = rom(&code);
    let mut a = Atari2600::new(&r).unwrap();
    run(&mut a, 3_333);
    let mut w = Writer::new();
    a.save(&mut w);
    let mut b = Atari2600::new(&r).unwrap();
    let mut rd = Reader::new(&w.buf);
    b.restore(&mut rd);
    assert!(rd.done());
    for (mb, ma) in b.memories_mut().into_iter().zip(a.memories()) {
        mb.write_slice(0, ma.bytes());
    }
    assert_eq!(a.state_hash(), b.state_hash());
    run(&mut a, 50_000);
    run(&mut b, 50_000);
    assert_eq!(a.state_hash(), b.state_hash());
    assert_ne!(a.bus.riot.ram.read8(0), 0);
}

#[test]
fn a_jam_halts_the_machine_and_bad_sizes_are_refused() {
    let mut m = Atari2600::new(&rom(&[0xEA, 0x02])).unwrap();
    run(&mut m, 30);
    assert_eq!(m.halted().as_deref(), Some("JAM opcode 02 at F001"));
    assert!(matches!(m.take_stop(), Some(Stop::Error(_))));
    assert!(Atari2600::new(&[0; 3000]).is_err());
}

#[test]
fn the_fire_button_reads_in_inpt4_and_the_joystick_in_swcha() {
    // LDA INPT4; STA $80; LDA SWCHA; STA $81; JMP *
    let code = [0xA5, 0x0C, 0x85, 0x80, 0xAD, 0x80, 0x02, 0x85, 0x81, 0x4C, 0x09, 0xF0];
    let mut m = Atari2600::new(&rom(&code)).unwrap();
    m.input(0, (input::FIRE | input::UP) as u32);
    run(&mut m, 40);
    // INPT4 bit 7 = 0 pressed; bits 5-0 the open bus (the operand $0C)
    assert_eq!(m.bus.riot.ram.read8(0), 0x0C);
    assert_eq!(m.bus.riot.ram.read8(1), 0xEF);
}
