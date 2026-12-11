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
    assert_eq!((g.sys.sound.ym[0][0x28], g.sys.sound.ym[1][0xB4], g.sys.sound.ym[0][0x44]), (0xF0, 0xC0, 0x20));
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
