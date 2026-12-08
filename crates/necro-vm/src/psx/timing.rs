//! How long things take, in CPU cycles. Values psx-spx pins down are plain; the others are
//! marked ESTIMATE, and the debugger's stall texts say so. tools/vm/compare.py reports how far
//! the totals drift from MAME's.

/// A word read from main RAM by the CPU (MEM stage, or the first word of a cache line fill).
pub const RAM_READ: u32 = 5; // ESTIMATE
/// A write-buffer entry drained into main RAM.
pub const RAM_WRITE: u32 = 1; // ESTIMATE
/// Each further word of an instruction cache line fill.
pub const LINE_FILL_NEXT: u32 = 1; // ESTIMATE
/// A load from a register of the devices inside the CPU's I/O area (memory control, pads,
/// interrupts, DMA, timers, GPU, MDEC): 3 cycles on a console (ps1-tests cpu/access-time).
pub const IO_READ: u32 = 3;
/// A store to one of them.
pub const IO_WRITE: u32 = 2; // ESTIMATE
/// One word moved by DMA.
pub const DMA_WORD: u32 = 1; // ESTIMATE
/// DIV and DIVU, whatever the operands (psx-spx).
pub const DIVIDE: u32 = 36;
/// The CD-ROM controller's first response to a command, and the second after it.
pub const CD_FIRST: u64 = 25_000; // ESTIMATE
pub const CD_SECOND: u64 = 50_000; // ESTIMATE
/// A pad pulls /ACK this long after a byte it answered has arrived, and holds it low this long.
pub const PAD_ACK_DELAY: u64 = 170; // ESTIMATE
pub const PAD_ACK_LEN: u64 = 100; // ESTIMATE

/// MULT and MULTU: 6, 9 or 13 cycles by the size of rs (psx-spx). ESTIMATE: which operand
/// counts is checked against MAME by compare.py.
pub fn mult(rs: u32, signed: bool) -> u32 {
    let m = if signed && (rs as i32) < 0 { !rs } else { rs };
    if m < 0x800 {
        6
    } else if m < 0x10_0000 {
        9
    } else {
        13
    }
}

/// A load of `size` bytes from a device on the external bus (BIOS ROM, expansion areas, SPU,
/// CD-ROM), from its memory-control delay register and COM_DELAY, `io` for the SPU and the CD-ROM
/// (inside the I/O area). psx-spx's formula: a first access and, when the bus (8 or 16 bits, bit
/// 12) is narrower than the load, sequential ones; bits 4-7 are the access time, bits 8, 10 and
/// 11 add COM0, COM2 and COM3. Two changes fit it to the console's times (ps1-tests
/// cpu/access-time, crates/necro-vm/tests/access_time.rs): COM0, the recovery period, comes
/// between the accesses of one load and not before the first (psx-spx adds COM0-1 to both), and
/// the SPU and CD-ROM take a cycle more on the first access, as the I/O area's registers do.
pub fn device_read(delay: u32, com: u32, size: u32, io: bool) -> u32 {
    let com = |n: u32| (com >> (4 * n)) & 0xF;
    let time = (delay >> 4) & 0xF;
    let (mut first, mut seq, mut min) = (0, 0, 0);
    if delay & (1 << 8) != 0 {
        seq += com(0);
    }
    if delay & (1 << 10) != 0 {
        first += com(2);
        seq += com(2);
    }
    if delay & (1 << 11) != 0 {
        min = com(3);
    }
    if first < 6 {
        first += 1;
    }
    first = (first + time + 2).max(min + 6) + io as u32;
    seq = (seq + time + 2).max(min + 2);
    let unit = if delay & (1 << 12) != 0 { 2 } else { 1 };
    first + (size.div_ceil(unit) - 1) * seq
}

/// A store of `size` bytes to a device on the external bus: each bus unit takes the access time
/// (delay register bits 4-7) + 2 cycles. ESTIMATE: no reference times stores.
pub fn device_write(delay: u32, size: u32) -> u32 {
    let unit = if delay & (1 << 12) != 0 { 2 } else { 1 };
    size.div_ceil(unit) * (((delay >> 4) & 0xF) + 2)
}

/// GPU costs, in GPU cycles (the video clock, 11/7 of the CPU clock). A command draws all its
/// pixels when it starts and then keeps the GPU busy for its cost. ESTIMATE, all of them: they
/// follow the descriptions of ps1-tests' gpustat, bandwidth and benchmark tests, and compare.py
/// reports how far the totals drift from MAME's.
/// E1h..E6h, nop, clear cache, interrupt request.
pub const GPU_COMMAND: u32 = 2; // ESTIMATE
/// A triangle (a quad pays it twice), and the extra for Gouraud shading and for texturing.
pub const GPU_POLY_SETUP: u32 = 46; // ESTIMATE
pub const GPU_GOURAUD_SETUP: u32 = 32; // ESTIMATE
pub const GPU_TEXTURE_SETUP: u32 = 32; // ESTIMATE
/// A line segment, a rectangle.
pub const GPU_LINE_SETUP: u32 = 16; // ESTIMATE
pub const GPU_RECT_SETUP: u32 = 16; // ESTIMATE
/// Each line of a primitive, fill or copy.
pub const GPU_PER_LINE: u32 = 2; // ESTIMATE
/// Each pixel drawn: plain, textured, and the extra for a semi-transparent one (reads VRAM).
pub const GPU_PIXEL: u32 = 1; // ESTIMATE
pub const GPU_PIXEL_TEXTURED: u32 = 2; // ESTIMATE
pub const GPU_PIXEL_BLEND: u32 = 1; // ESTIMATE
/// Fill (02h) and VRAM copy (80h): setup, and per pixel for a copy (a read and a write).
pub const GPU_FILL_SETUP: u32 = 46; // ESTIMATE
pub const GPU_COPY_SETUP: u32 = 46; // ESTIMATE
pub const GPU_COPY_PIXEL: u32 = 2; // ESTIMATE
/// Each data word of a CPU-to-VRAM transfer (two pixels).
pub const GPU_UPLOAD_WORD: u32 = 2; // ESTIMATE
/// From GP0(C0h) to GPUSTAT bit 27 (ready to send).
pub const GPU_DOWNLOAD_SETUP: u32 = 16; // ESTIMATE

/// GTE commands' times by function number (bits 0-5 of the command word), from psx-spx; 0 marks a function that is
/// not a command. 00h and 1Ah are aliases of RTPS and DCPL. A command keeps the GTE busy for this many cycles after
/// the one in which it leaves the ALU stage. ESTIMATE: whether psx-spx's counts include the issue cycle is unresolved.
/// A dependent instruction reaches ALU N+1 cycles after the command, and the comparison with MAME cannot settle
/// this: necro-vm's overall cycle gap to MAME comes from load timing.
pub const GTE_CYCLES: [u32; 64] = {
    let mut t = [0; 64];
    t[0x00] = 15; // RTPS's alias. ESTIMATE: psx-spx gives no count, DuckStation's table reportedly says 16
    t[0x1A] = 8; // DCPL's alias. ESTIMATE: as above, DuckStation's table reportedly says 0
    t[0x01] = 15; // RTPS
    t[0x06] = 8; // NCLIP
    t[0x0C] = 6; // OP
    t[0x10] = 8; // DPCS
    t[0x11] = 8; // INTPL
    t[0x12] = 8; // MVMVA
    t[0x13] = 19; // NCDS
    t[0x14] = 13; // CDP
    t[0x16] = 44; // NCDT
    t[0x1B] = 17; // NCCS
    t[0x1C] = 11; // CC
    t[0x1E] = 14; // NCS
    t[0x20] = 30; // NCT
    t[0x28] = 5; // SQR
    t[0x29] = 8; // DCPL
    t[0x2A] = 17; // DPCT
    t[0x2D] = 5; // AVSZ3
    t[0x2E] = 6; // AVSZ4
    t[0x30] = 23; // RTPT
    t[0x3D] = 5; // GPF
    t[0x3E] = 5; // GPL
    t[0x3F] = 39; // NCCT
    t
};
/// A function number that is no command (not 00h or 1Ah, which run RTPS and DCPL): it only clears
/// FLAG. ESTIMATE (programs don't use them).
pub const GTE_UNKNOWN: u32 = 1; // ESTIMATE
/// Whether mtc2, ctc2 and lwc2 wait for a busy GTE, as commands, mfc2, cfc2 and swc2 do. psx-spx
/// doesn't say. ESTIMATE.
pub const GTE_TRANSFERS_WAIT: bool = false; // ESTIMATE

/// How long GTE function `function` keeps the GTE busy.
pub fn gte_cycles(function: u32) -> u32 {
    match GTE_CYCLES[(function & 63) as usize] {
        0 => GTE_UNKNOWN,
        n => n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiply_time_grows_with_the_operand() {
        assert_eq!(mult(100, true), 6);
        assert_eq!(mult(-100i32 as u32, true), 6);
        assert_eq!(mult(0x10_0000, true), 13);
        assert_eq!(mult(0x1000, false), 9);
    }

    #[test]
    fn device_reads_take_the_consoles_times() {
        // the delays as the BIOS leaves them, COM_DELAY 31125h; the console's times for
        // 8/16/32-bit loads, from ps1-tests cpu/access-time
        let cases = [
            ("BIOS", 0x0013_243F, false, [7, 13, 25]),
            ("expansion 3", 0x0000_3022, false, [6, 6, 10]),
            ("SPU", 0x2009_31E1, true, [18, 18, 39]),
            ("CD-ROM", 0x0002_0843, true, [8, 14, 26]),
            ("expansion 2", 0x0007_0777, false, [11, 26, 56]),
        ];
        for (name, delay, io, want) in cases {
            let got = [1, 2, 4].map(|size| device_read(delay, 0x0003_1125, size, io));
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn device_writes_count_bus_units() {
        assert_eq!(device_write(0x0013_243F, 4), 4 * 5);
        assert_eq!(device_write(0x0013_243F | (1 << 12), 4), 2 * 5);
    }

    #[test]
    fn gte_commands_take_psx_spx_cycles() {
        assert_eq!(gte_cycles(0x01), 15, "RTPS");
        assert_eq!(gte_cycles(0x30), 23, "RTPT");
        assert_eq!(gte_cycles(0x16), 44, "NCDT");
        assert_eq!(gte_cycles(0x00), 15, "RTPS's alias");
        assert_eq!(gte_cycles(0x1A), 8, "DCPL's alias");
        assert_eq!(gte_cycles(0x02), GTE_UNKNOWN, "not a command");
        assert_eq!(GTE_CYCLES.iter().filter(|&&n| n > 0).count(), 24);
    }
}
