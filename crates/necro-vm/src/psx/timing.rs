//! How long things take, in CPU cycles. Values psx-spx pins down are plain; the others are
//! marked ESTIMATE, and the debugger's stall texts say so. tools/vm/compare.py reports how far
//! the totals drift from MAME's.

/// A word read from main RAM by the CPU (MEM stage, or the first word of a cache line fill).
pub const RAM_READ: u32 = 5; // ESTIMATE
/// A write-buffer entry drained into main RAM.
pub const RAM_WRITE: u32 = 1; // ESTIMATE
/// Each further word of an instruction cache line fill.
pub const LINE_FILL_NEXT: u32 = 1; // ESTIMATE
/// A register of the devices inside the CPU's I/O area (interrupts, DMA, timers, GPU, MDEC).
pub const IO_ACCESS: u32 = 2; // ESTIMATE
/// One word moved by DMA.
pub const DMA_WORD: u32 = 1; // ESTIMATE
/// DIV and DIVU, whatever the operands (psx-spx).
pub const DIVIDE: u32 = 36;
/// The CD-ROM controller's first response to a command, and the second after it.
pub const CD_FIRST: u64 = 25_000; // ESTIMATE
pub const CD_SECOND: u64 = 50_000; // ESTIMATE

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

/// An access of `size` bytes to a device on the external bus (BIOS ROM, expansion areas, SPU,
/// CD-ROM), from its memory-control delay register: bit 12 selects a 16-bit bus (else 8-bit),
/// bits 4-7 are the access delay; each bus unit takes delay + 2 cycles. ESTIMATE: psx-spx's full
/// formula also counts the common delays (COM_DELAY), left out here.
pub fn device_access(delay: u32, size: u32) -> u32 {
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
    fn device_access_counts_bus_units() {
        // the BIOS ROM as the BIOS sets it (13243Fh): 8-bit bus, access delay 3
        assert_eq!(device_access(0x0013_243F, 4), 4 * 5);
        assert_eq!(device_access(0x0013_243F | (1 << 12), 4), 2 * 5);
    }
}
