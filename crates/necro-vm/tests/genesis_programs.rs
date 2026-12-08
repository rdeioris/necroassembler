//! The Mega Drive test programs in tests/vm/genesis: each ends with $600D at $FF0000.

mod common;

use common::{assemble_for, PASS};
use necro_vm::genesis::{be16, Genesis};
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
    let v = &g.sys.vdp;
    assert_eq!(v.vram.bytes()[0..4], [0, 1, 0, 2]);
    assert_eq!(v.vram.bytes()[0x1E..0x20], [0, 8]);
}

#[test]
fn vdp_dma() {
    let g = run("tests/vm/genesis/vdp_dma.s", 2, |_| {});
    assert_eq!(be16(&g.sys.ram, 0) as u32, PASS);
    let v = &g.sys.vdp;
    assert!(v.dma.is_none());
    assert_eq!(v.vram.bytes()[0x1000..0x1004], [0x10, 0x20, 0x1B, 0x67]);
    assert_eq!(v.vram.bytes()[0x2000..0x2013], [[0xAB, 0x55].as_slice(), &[0xAB; 16], &[0]].concat()[..]);
    assert_eq!(v.vram.bytes()[0x3000..0x3010], v.vram.bytes()[0x1000..0x1010]);
    // the copy left its source in registers 21-22, the length 0
    assert_eq!(v.regs[19..23], [0, 0, 0x10, 0x10]);
}

/// FNV-1a, 64 bits.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01B3))
}

/// The frame buffer's hash after 2 frames of vdp_render.s. How it was checked (Task 22): the
/// picture (dumped with `NECRO_DUMP_FB`) was looked at by eye: the window's top row and right 16
/// pixels, plane B's tiles scrolled 4 right and 2 up, plane A's band with its high row of balls
/// over sprite 6, sprite 0 over sprite 1, the four flips of the F, sprites 8 and 9 hidden on the
/// mask's lines 100-107, sprite 10 cut at the right edge, lines 224-239 black. It was then
/// compared with MAME 0.276's snapshot (`mame genesis`, frame 30): the 30 colours map one to one
/// and every pixel agrees except the 154 of the masked band (x 200-272, lines 100-107), where
/// MAME draws sprites 8 and 9. The masking there follows genvdp and Plutiedev (a sprite at X = 0
/// after one at another X on the line); Task 26 settles it against BlastEm.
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
    // instruction read it: stored, not checked (Task 26 compares them with BlastEm). A record of
    // 2026-12-08, not asserted: this machine read DFFBh and E01Fh, MAME 0.276 E027h and E078h
    eprintln!("exceptions.s: HV in the loop {:04X}, in the VINT handler {:04X}", w(0x40), w(0x42));
    // UNVERIFIED, both: the PC a division by zero and an address error stack, as bytes past the
    // instruction. The 68000 follows SingleStepTests (the DIVU's and the MOVE's own address);
    // MAME 0.276 stacks the next instruction (+2) for both. Task 26 settles them against BlastEm
    assert_eq!(w(0x4A), 0, "division by zero");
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
