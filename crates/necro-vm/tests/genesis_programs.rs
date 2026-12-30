//! The Mega Drive test programs in tests/vm/genesis: each ends with $600D at $FF0000.

mod common;

use common::{assemble_for, PASS};
use necro_vm::genesis::Genesis;
use necro_vm::mem::be16;
use necro_vm::{Machine, Trace};

/// Runs `path` for `frames` frames (or until a stop), after `setup` has had the machine, and
/// returns the machine.
fn run(path: &str, frames: u64, setup: impl FnOnce(&mut Genesis)) -> Genesis {
    let mut g = Genesis::new(&assemble_for("genesis", path)).unwrap();
    setup(&mut g);
    let mut t = Trace::default();
    let cycles = frames * necro_vm::genesis::timing::CPU_PER_FRAME;
    while g.cycle() < cycles && g.halted().is_none() {
        g.tick(&mut t);
        if let Some(s) = g.take_stop() {
            panic!("{path} stopped: {s:?}");
        }
    }
    g
}

/// Runs `path` for `frames` frames (or until a stop) and returns the result word.
fn result_of(path: &str, frames: u64) -> u16 {
    be16(&run(path, frames, |_| {}).sys.ram, 0)
}

#[test]
fn cpu() {
    assert_eq!(result_of("tests/vm/genesis/cpu.s", 2) as u32, PASS);
}

#[test]
fn pad() {
    // Up, B and Start pressed, before the first clock
    let g = run("tests/vm/genesis/pad.s", 2, |g| g.input(0, 0b1001_0001));
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    assert_eq!(be16(&g.sys.ram, 2), 0x2E12, "TH high: C B Right Left Down Up; TH low: Start A 0 0 Down Up");
    assert_eq!(g.sys.ram.read8(4), 0x3F, "port 2: nothing plugged in");
}

#[test]
fn z80_bus() {
    let g = run("tests/vm/genesis/z80_bus.s", 2, |_| {});
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    assert!(!g.sys.z80.reset && !g.sys.z80.busreq, "released from reset, the bus given back");
    assert_eq!(g.sys.z80.bank, 0x1F8);
    assert_eq!(g.sys.z80.ram.read8(5), 0x11 + 5 * 7);
    assert_eq!(
        (g.sys.sound.ym.regs[0][0x28], g.sys.sound.ym.regs[1][0xB4], g.sys.sound.ym.regs[0][0x44]),
        (0xF0, 0xC0, 0x20)
    );
    assert_eq!(g.sys.sound.psg[0], 0x1AC);
    assert_eq!(g.sys.sound.psg[4..6], [15, 15]);
}

#[test]
fn vdp_ports() {
    let g = run("tests/vm/genesis/vdp_ports.s", 4, |_| {});
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    assert_eq!(be16(&g.sys.ram, 0x10), 1, "one VINT taken");
    assert!(be16(&g.sys.ram, 0x12) >= 1, "a HINT taken");
    let v = &g.sys.vdp;
    // check 7's data write went to 0000h, the address of the pending first word
    assert_eq!(v.vram.bytes()[0..4], [0x00, 0x00, 0x56, 0x78]);
    assert_eq!(v.vram.bytes()[0x10..0x12], [0xDD, 0xCC]);
    assert_eq!(v.cram.bytes()[0..4], [0x0E, 0x24, 0x0E, 0xEE]);
    assert_eq!(v.vsram.bytes()[0..4], [0x01, 0x23, 0x02, 0xF0]);
    assert_eq!((v.regs[0], v.regs[1], v.regs[12], v.regs[15]), (0x04, 0x44, 0x81, 0x02));
}

#[test]
fn vdp_fifo() {
    let g = run("tests/vm/genesis/vdp_fifo.s", 4, |_| {});
    let w = |a: usize| be16(&g.sys.ram, a);
    assert_eq!(
        w(0) as u32,
        PASS,
        "measurements at FF0010h: {:04X?}",
        (0x10..0x20).step_by(2).map(w).collect::<Vec<_>>()
    );
    let (active, blank) = (w(0x18), w(0x1A));
    assert!(active > blank, "active {active:#X}, blank {blank:#X}");
    // this machine's HV counter before and after each burst. Compared with BlastEm 1.0 by
    // tools/vm/compare.py (2026-12-08): its traced bursts take 193 clocks (active) and 104 (vblank)
    // to 185 and 106 here, from starts 5 H counter steps apart (111Ah to 111Fh, E116h to E11Fh)
    let hv: Vec<u16> = (0x10..0x18).step_by(2).map(w).collect();
    assert_eq!(hv, [0x111F, 0x1170, 0xE11F, 0xE14E], "{hv:04X?}");
    let v = &g.sys.vdp;
    assert_eq!(v.vram.bytes()[0..4], [0, 1, 0, 2]);
    assert_eq!(v.vram.bytes()[0x1E..0x20], [0, 8]);
}

#[test]
fn refresh() {
    let g = run("tests/vm/genesis/refresh.s", 8, |_| {});
    let w = |a: usize| be16(&g.sys.ram, a);
    assert_eq!(w(0) as u32, PASS);
    // the HV counter before and after each loop. Measured against BlastEm 1.0 with
    // tools/vm/compare.py --target genesis, 2026-12-08: from the first instruction after the
    // V counter moved on to the `bsr stamp` after the loop, BlastEm's trace takes 44720 (ROM),
    // 36594 (RAM reads), 44756 (run from RAM; 44758 here, the refresh's phase) and 69102 clocks
    // (few accesses), and necro-vm's the same; the HV values differ from BlastEm's only by where
    // its sync loop caught the line (its beam is a few clocks off ours after the TMSS stand-in)
    let times: Vec<u16> = (0x10..0x20).step_by(2).map(w).collect();
    assert_eq!(times, [0x1003, 0x6B82, 0x1004, 0x5BFC, 0x1005, 0x6B95, 0x1000, 0x9D6C], "{times:04X?}");
    // the sweeps: wherever V moves on, the read before shows an H counter below A5h (H40) or 85h
    // (H32) and the read with the new V one at or past it. In BlastEm 1.0's sweeps the last read
    // with the old V shows A2h or A3h and the first with the new V A8h or A9h in H40, 83h and 87h
    // in H32
    for (at, step) in [(0x100, 0xA5), (0x200, 0x85)] {
        let reads: Vec<u16> = (0..128).map(|k| w(at + 2 * k)).collect();
        let mut steps = 0;
        for pair in reads.windows(2) {
            if pair[0] >> 8 != pair[1] >> 8 {
                steps += 1;
                assert!((pair[0] & 0xFF) < step && (pair[1] & 0xFF) >= step, "{:04X} {:04X}", pair[0], pair[1]);
            }
        }
        assert!(steps >= 2, "the sweep at {at:X}h crossed {steps} lines");
    }
}

#[test]
fn vdp_dma() {
    let g = run("tests/vm/genesis/vdp_dma.s", 2, |_| {});
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    let v = &g.sys.vdp;
    assert!(v.dma.is_none());
    assert_eq!(v.vram.bytes()[0x1000..0x1004], [0x10, 0x20, 0x1B, 0x67]);
    assert_eq!(v.vram.bytes()[0x2000..0x2013], [[0xAB, 0x55].as_slice(), &[0xAB; 14], &[0, 0xAB, 0]].concat()[..]);
    assert_eq!(v.vram.bytes()[0x3000..0x3010], v.vram.bytes()[0x1000..0x1010]);
    // the copy left its source in registers 21-22, the length 0
    assert_eq!(v.regs[19..23], [0, 0, 0x10, 0x10]);
}

/// FNV-1a, 64 bits.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01B3))
}

/// The frame buffer's hash after 2 frames of vdp_render.s. How it was checked: the
/// picture (dumped with `NECRO_DUMP_FB`) was looked at by eye: the window's top row and right 16
/// pixels, plane B's tiles scrolled 4 right and 2 up, plane A's band with its high row of balls
/// over sprite 6, sprite 0 over sprite 1, the four flips of the F, sprites 8 and 9 hidden on the
/// mask's lines 100-107, sprite 10 cut at the right edge, lines 224-239 black. It was then
/// compared with MAME 0.276's snapshot (`mame genesis`, frame 30): the 30 colours map one to one
/// and every pixel agrees except the 154 of the masked band (x 200-272, lines 100-107), where
/// MAME draws sprites 8 and 9. The masking there follows genvdp and Plutiedev (a sprite at X = 0
/// after one at another X on the line). Against BlastEm 1.0 (2026-12-08) the trace and the four
/// memories agree, but its debugger gives no picture, so the masking stays UNVERIFIED (render.rs).
const VDP_RENDER_HASH: u64 = 10889919765990397049;

#[test]
fn vdp_render() {
    let g = run("tests/vm/genesis/vdp_render.s", 2, |_| {});
    assert_eq!(be16(&g.sys.ram, 0), 0x600D);
    assert_eq!(g.sys.vdp.status & 0x60, 0x20, "sprites 0 and 1 collide; no line overflows");
    let fb = g.sys.vdp.frame_buffer.bytes();
    // NECRO_DUMP_FB=path writes the picture as a PPM, to look at it
    if let Ok(path) = std::env::var("NECRO_DUMP_FB") {
        let mut ppm = b"P6 320 240 255
"
        .to_vec();
        for w in fb.chunks(2) {
            let p = u16::from_be_bytes([w[0], w[1]]);
            ppm.extend([(p & 7) as u8 * 36, (p >> 3 & 7) as u8 * 36, (p >> 6 & 7) as u8 * 36]);
        }
        std::fs::write(path, ppm).unwrap();
    }
    assert_eq!(fnv1a(fb), VDP_RENDER_HASH);
}

#[test]
fn exceptions() {
    let g = run("tests/vm/genesis/exceptions.s", 3, |_| {});
    let w = |a: usize| be16(&g.sys.ram, a);
    assert_eq!(
        w(0) as u32,
        PASS,
        "vector {}, SR {:04X}, PC {:04X}{:04X}, frame {:04X?}",
        w(0x10),
        w(0x12),
        w(0x14),
        w(0x16),
        (0x20..0x2E).step_by(2).map(w).collect::<Vec<_>>()
    );
    assert_eq!(w(0x44), 1, "one VINT taken");
    // the HV counter as the main loop last read it before the VINT, and as the handler's first
    // instruction read it. Compared with BlastEm 1.0 and MAME 0.276 (tools/vm/compare.py
    // --target genesis, 2026-12-08): BlastEm read E003h and E01Dh, MAME E015h and E06Fh. The loop
    // takes 38 clocks (about 17 H counter steps) and each machine's beam starts a little off the
    // others', so the three agree to within a loop; these are this machine's values
    assert_eq!((w(0x40), w(0x42)), (0xE0F5, 0xE01E), "HV {:04X} {:04X}", w(0x40), w(0x42));
    // the PC a division by zero stacks, as bytes past the DIVU: the next instruction's, as the
    // MC68000 manual has it and BlastEm 1.0 and MAME 0.276 do (the vectors' one zero divisor
    // disagrees, an exception in m68k_vectors.rs)
    assert_eq!(w(0x4A), 2, "division by zero");
    // an address error's: the MOVE's own address, as SingleStepTests' vectors have it for MOVE.w
    // (A0),D0 (and for 1071 of their 1341 MOVE.w address errors from (An), (An)+, -(An) and
    // (d16,An), the rest +2 by their modes). BlastEm 1.0 and MAME 0.276
    // stack +2; the manual says only that the PC is advanced 2 to 10 bytes from the instruction's
    // first word, which settles nothing, so the vectors are kept (a KNOWN difference in
    // tools/vm/compare.py)
    assert_eq!(w(0x4C), 0, "address error");
}

#[test]
fn tas() {
    let mut t = Trace::on();
    let mut g = Genesis::new(&assemble_for("genesis", "tests/vm/genesis/tas.s")).unwrap();
    while g.cycle() < 2 * necro_vm::genesis::timing::CPU_PER_FRAME && g.halted().is_none() {
        g.tick(&mut t);
        if let Some(s) = g.take_stop() {
            panic!("tas.s stopped: {s:?}");
        }
    }
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    assert_eq!(g.sys.ram.bytes()[0x10..0x14], [0x00, 0x41, 0x80, 0x00], "every TAS write to work RAM was lost");
    let lost = t.points.iter().filter(|p| p.text == "TAS write lost, as on the Mega Drive").count();
    assert_eq!(lost, 4, "a point for each TAS on work RAM");
}

/// DAA as Sean Young's "The Undocumented Z80 Documented" gives it: the correction from A, C and
/// H, added or subtracted by N; C and H after it; S, Z, Y, X and parity from the result.
fn daa(a: u8, f: u8) -> (u8, u8) {
    let (n, h, c) = (f & 0x02 != 0, f & 0x10 != 0, f & 0x01 != 0);
    let mut diff = 0u8;
    if h || a & 0x0F > 9 {
        diff |= 0x06;
    }
    let carry = c || a > 0x99;
    if carry {
        diff |= 0x60;
    }
    let half = if n { h && a & 0x0F < 6 } else { a & 0x0F > 9 };
    let r = if n { a.wrapping_sub(diff) } else { a.wrapping_add(diff) };
    let parity = r.count_ones().is_multiple_of(2);
    let f = r & 0xA8 | ((r == 0) as u8) << 6 | (half as u8) << 4 | (parity as u8) << 2 | f & 0x02 | carry as u8;
    (r, f)
}

#[test]
fn z80_cpu() {
    let g = run("tests/vm/genesis/z80_cpu.s", 6, |_| {});
    let r = &g.sys.ram;
    assert_eq!(be16(r, 0) as u32, PASS);
    // F then A after each test, in z80_cpu.s's order. Compared with MAME 0.276 and BlastEm 1.0
    // (tools/vm/compare.py --target genesis, 2026-12-10): MAME agrees on every word but the
    // first (AF as reset left it: 0040h there, 0000h in BlastEm; FFFFh here, as Young documents);
    // BlastEm on none of the words that show MEMPTR or Q, nor on LD A,I and LD A,R's X and Y
    // (KNOWN differences in tools/vm/compare.py). These are SingleStepTests' and the MEMPTR
    // notes' values, which the core passes
    let saves: Vec<u16> = (0..43).map(|k| be16(r, 0x0E00 + 2 * k)).collect();
    #[rustfmt::skip]
    let want: [u16; 43] = [
        0xFFFF, // AF after reset
        0x7C00, 0x5C00, 0x743A, // LD A,(nn): MEMPTR 2828h, 0800h, 2020h
        0x7C28, 0x5400, // LD (nn),A: 2801h (A = 28h), 0001h (A = 0)
        0x7C00, 0x5C00, 0x7420, // LD A,(BC) 2800h, LD A,(DE) 0800h, LD (BC),A 2000h
        0x7C20, 0x5C20, // LD DE,(nn) 2800h, LD (nn),DE 0800h
        0x7420, 0x7C20, 0x5C20, // ADD HL,BC 2020h, ADC HL,BC 2800h, SBC HL,BC 0800h
        0x5C20, 0x7C20, 0x5420, // JP 0820h, CALL 2830h, RET (to 00xxh)
        0x7C20, // EX (SP),HL: 2800h
        0x7C10, 0x0010, 0x5C12, 0x0412, // RLD: MEMPTR 2800h, flags; RRD: 0800h, flags
        0x7C12, 0x5C12, // BIT 0,(IX+10h) 2800h, BIT 7,(IX-10h) 0800h
        0x7C12, 0x3E12, // CPI: MEMPTR 2800h; flags, X and Y from A-(HL)-H = 0Ah
        0x7407, 0x4207, // CPD: MEMPTR 27FFh; flags
        0x4C01, 0x681B, // LDI, LDD: X and Y from A+(HL)
        0x2900, 0x2900, // SCF after POP AF, and after a NOP: Q = 0, X and Y from F
        0x8100, 0xA900, // SCF after CP 28h (Q = F: X and Y from A), and after a NOP
        0x9000, 0xB800, // CCF the same
        0x2D28, // CCF after AND A
        0x9580, 0x3F7F, 0x8780, // INC A to 80h, DEC A to 7Fh, NEG of 80h: overflow
        0x3928, // BIT 3,A: X and Y from A
        0x4100, // LD A,I: P/V = IFF2 = 0
        0x0949, // LD A,R: the instructions (and prefixes) run since reset
    ];
    assert_eq!(saves, want, "{saves:04X?}");
    assert_eq!(r.read8(0x0F00), 0xA5);
    // DAA: AF pushed down from 1FFFh, F at the even address, for F = 00h, 01h, 10h, 11h, 02h,
    // 03h, 12h, 13h in turn and A from 00h to FFh under each. Both references agree here
    for (k, f) in [0x00, 0x01, 0x10, 0x11, 0x02, 0x03, 0x12, 0x13].into_iter().enumerate() {
        for a in 0..=255u8 {
            let at = 0x1FFE - 2 * (k * 256 + a as usize);
            let got = (r.read8(at + 1), r.read8(at));
            assert_eq!(got, daa(a, f), "DAA A={a:02X} F={f:02X}");
        }
    }
}

#[test]
fn z80_bank() {
    let g = run("tests/vm/genesis/z80_bank.s", 4, |_| {});
    let r = &g.sys.ram;
    assert_eq!(be16(r, 0) as u32, PASS);
    // each check's counts over 48 lines: the Z80's loop (47 T-states and an access), the
    // 68000's (busy 22 clocks, quiet 60). Compared with BlastEm 1.0 and MAME 0.276
    // (tools/vm/compare.py --target genesis, 2026-12-10; the table in timing.rs): MAME charges no
    // access anything, BlastEm about 3.3 T-states the Z80 and 8 clocks the 68000, which
    // timing::Z80_BANK_WAIT and M68K_BANK_STALL are fitted to. Check 7 shows the Z80's VDP ports
    // taking the 68000's bus as the window does (BlastEm: 218/969, as its window accesses)
    let counts: Vec<(u16, u16)> = (0..8).map(|k| (be16(r, 0x10 + 4 * k), be16(r, 0x12 + 4 * k))).collect();
    assert_eq!(
        counts,
        [(231, 1044), (219, 979), (219, 979), (219, 979), (231, 383), (219, 375), (219, 979), (219, 979)],
        "{counts:?}"
    );
    assert_eq!(r.read8(0xF002), 0x5A, "check 4's write through the window");
}

#[test]
fn z80_int() {
    let g = run("tests/vm/genesis/z80_int.s", 8, |_| {});
    let r = &g.sys.ram;
    assert_eq!(be16(r, 0) as u32, PASS);
    // the interrupts taken while INT is held, check by check. BlastEm 1.0 counts exactly these
    // (tools/vm/compare.py --target genesis, 2026-12-10), which timing::Z80_INT_MCLK is set from;
    // MAME 0.276 takes one each time (a KNOWN difference)
    assert_eq!(r.bytes()[0x10..0x17], [5, 3, 3, 1, 4, 1, 2]);
}

#[test]
fn ym_timers() {
    let g = run("tests/vm/genesis/ym_timers.s", 8, |_| {});
    let r = g.sys.ram.bytes();
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    let words = |at: usize, n: usize| (0..n).map(|k| be16(&g.sys.ram, at + 2 * k)).collect::<Vec<_>>();
    let busy = |at: usize| r[at..at + 32].iter().take_while(|&&b| b == 0x80).count();
    // the busy flag read every 12 clocks after a data write, with 0-3 NOPs first: 14 reads, 13
    // from the second NOP. MAME 0.276 has the same counts but 14 with two NOPs (it ends up to 4
    // clocks later), BlastEm 1.0 13 from one NOP (up to 4 clocks sooner): timing::YM_BUSY_TICKS
    assert_eq!([0x10, 0x30, 0x100, 0x120, 0x140].map(busy), [14, 14, 14, 13, 13]);
    assert!(r[0x10..0x50].iter().all(|&b| b & 0x7F == 0) && r[0x50..0x70].iter().all(|&b| b == 0), "address writes");
    // the status at $A04000-$A04003: busy, then both flags. BlastEm 1.0 agrees; MAME 0.276 reads 0
    // at the last three (a KNOWN difference in tools/vm/compare.py)
    assert_eq!(r[0x70..0x78], [0x80, 0x80, 0x80, 0x80, 3, 3, 3, 3]);
    // timer A from its load to its first overflow in loops of 26 clocks (a sample is 5.5), for
    // loads 1023, 1022, 1020, 1000 and 924, and from one overflow to the next at 1000
    assert_eq!(words(0x80, 5), [5, 10, 22, 130, 544]);
    assert_eq!(be16(&g.sys.ram, 0x90), 128);
    // timer B loaded 0, 4, 8 and 12 samples after an overflow, then at $FE: its divider runs on
    // (22 loops, 4 samples, less each time), as in both references
    assert_eq!(words(0xA0, 5), [76, 54, 32, 10, 163]);
    // the Z80: 5 busy reads 18 T-states apart, the status at $4000-$4003 busy and flagged, timer
    // A at 1000 in loops of 30 T-states (52.5 to its 24 samples), and its 37 T-state loop 43 times
    // writing RAM in those 24 samples, 42 writing the PSG (MAME 44 and 44, BlastEm 45 and 44)
    assert_eq!(busy(0xC0), 5);
    assert_eq!(r[0xD0..0xD4], [0x80; 4]);
    assert_eq!(u16::from_le_bytes([r[0xD4], r[0xD5]]), 52);
    assert_eq!(r[0xD6..0xDA], [1; 4]);
    assert_eq!(r[0xDA..0xDC], [43, 42]);
    assert_eq!(r[0xDF], 0xA5);
}
