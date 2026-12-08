//! ps1-tests' spu/memory-transfer on necro-vm: its 7 cases rewritten against the machine (the
//! test program is not run; see tests/data/spu/README.md). Each case is the one the log passes.

mod common;

use common::assemble;
use necro_vm::psx::bus::Owner;
use necro_vm::psx::Psx;
use necro_vm::{Machine, Trace};

const SPU: u32 = 0x1F80_1C00;
const DMA4: u32 = 0x1F80_10C0;
const MASK: u32 = 0xFFFF_FFFF;

fn machine() -> (Psx, Trace) {
    (Psx::new(&assemble("tests/vm/psx/hang.s"), None).unwrap(), Trace::default())
}
fn w16(p: &mut Psx, t: &mut Trace, a: u32, v: u16) {
    p.sys.write(a, 2, v as u32, MASK, t);
}
fn w32(p: &mut Psx, t: &mut Trace, a: u32, v: u32) {
    p.sys.write(a, 4, v, MASK, t);
}
fn r16(p: &mut Psx, t: &mut Trace, a: u32) -> u16 {
    p.sys.read(a, 2, t).0 as u16
}
fn run(p: &mut Psx, t: &mut Trace, n: u64) {
    for _ in 0..n {
        p.tick(t);
    }
}
fn set_mode(p: &mut Psx, t: &mut Trace, mode: u16) {
    let cnt = r16(p, t, SPU + 0x1AA) & !0x30;
    w16(p, t, SPU + 0x1AA, cnt | mode << 4);
}

#[test]
fn the_log_is_all_passes() {
    let log = std::fs::read_to_string(common::repo("crates/necro-vm/tests/data/spu/psx.log")).unwrap();
    assert_eq!(log.matches("pass - ").count(), 7, "{log}");
}

#[test]
fn transfer_control_reads_back() {
    let (mut p, mut t) = machine();
    for v in [0x0000, 0xFFFF, 0x0000, 0x5555, 0x0000, 0xAAAA] {
        w16(&mut p, &mut t, SPU + 0x1AC, v);
        assert_eq!(r16(&mut p, &mut t, SPU + 0x1AC), v);
    }
}

#[test]
fn control_bits_are_copied_to_status() {
    let (mut p, mut t) = machine();
    for v in [0x3F, 0x00, 0x15, 0x2A] {
        w16(&mut p, &mut t, SPU + 0x1AA, v);
        assert_eq!(r16(&mut p, &mut t, SPU + 0x1AE) & 0x3F, v);
    }
}

#[test]
fn a_manual_write_reaches_sound_ram_and_busy_clears() {
    let (mut p, mut t) = machine();
    set_mode(&mut p, &mut t, 0);
    w16(&mut p, &mut t, SPU + 0x1A6, 0x1000 / 8);
    let text = b"Hello SPU RAM!..";
    for k in (0..16).step_by(2) {
        w16(&mut p, &mut t, SPU + 0x1A8, text[k] as u16 | (text[k + 1] as u16) << 8);
    }
    set_mode(&mut p, &mut t, 1);
    assert_ne!(r16(&mut p, &mut t, SPU + 0x1AE) & 0x400, 0, "busy while the FIFO empties");
    run(&mut p, &mut t, 16 * 8 + 16);
    assert_eq!(r16(&mut p, &mut t, SPU + 0x1AE) & 0x400, 0);
    assert_eq!(&p.sys.spu.ram.bytes()[0x1000..0x1010], text);
}

/// DMA4 in mode 1 (blocks of 16 words) moving `bytes` between RAM 80100000h and sound RAM
/// 1000h; returns the cycles it took and whether the CPU had cycles between blocks.
fn dma(p: &mut Psx, t: &mut Trace, write: bool, bytes: u32) -> (u64, bool) {
    set_mode(p, t, 0);
    w16(p, t, SPU + 0x1A6, 0x1000 / 8);
    set_mode(p, t, if write { 2 } else { 3 });
    w32(p, t, 0x1F80_10F0, 0x0765_4321 | 8 << 16); // DPCR: DMA4 enabled
    w32(p, t, DMA4, 0x0010_0000);
    w32(p, t, DMA4 + 4, (bytes / 64) << 16 | 16);
    w32(p, t, DMA4 + 8, 0x0100_0200 | write as u32);
    let start = p.cycle();
    let mut cpu_cycles = false;
    while p.sys.read(DMA4 + 8, 4, t).0 & 0x0100_0000 != 0 {
        p.tick(t);
        cpu_cycles |= matches!(p.sys.owner, Owner::Cpu | Owner::Idle);
        assert!(p.cycle() - start < 200_000, "DMA never finished");
    }
    (p.cycle() - start, cpu_cycles)
}

#[test]
fn dma_write_and_read_round_trip() {
    let (mut p, mut t) = machine();
    let text: Vec<u8> = (0..64u8).collect();
    p.sys.ram.write_slice(0x10_0000, &text);
    dma(&mut p, &mut t, true, 64);
    run(&mut p, &mut t, 32 * 16 + 16);
    assert_eq!(&p.sys.spu.ram.bytes()[0x1000..0x1040], &text[..]);
    p.sys.ram.write_slice(0x10_0000, &[0; 64]);
    dma(&mut p, &mut t, false, 64);
    assert_eq!(&p.sys.ram.bytes()[0x10_0000..0x10_0040], &text[..]);
}

#[test]
fn a_1024_byte_dma_write_reaches_sound_ram_intact() {
    let (mut p, mut t) = machine();
    let data: Vec<u8> = (0..1024u32).map(|k| (k * 7 + k / 256) as u8).collect();
    p.sys.ram.write_slice(0x10_0000, &data);
    dma(&mut p, &mut t, true, 1024);
    run(&mut p, &mut t, 32 * 16 + 16);
    let ram = &p.sys.spu.ram.bytes()[0x1000..0x1400];
    if let Some(k) = (0..1024).find(|&k| ram[k] != data[k]) {
        panic!("byte {k}: {:02X} instead of {:02X}", ram[k], data[k]);
    }
}

#[test]
fn dma_timing_is_inside_the_hardware_window() {
    for write in [true, false] {
        let (mut p, mut t) = machine();
        let (cycles, cpu) = dma(&mut p, &mut t, write, 1024);
        eprintln!("DMA {} of 1024 bytes: {cycles} cycles", if write { "write" } else { "read" });
        assert!(cpu, "mode 1 lets the CPU run between blocks");
        assert!(cycles as f64 > 1024.0 * 16.0 * 0.1 && (cycles as f64) < 1024.0 * 16.0 * 1.1, "{write}: {cycles}");
    }
}
