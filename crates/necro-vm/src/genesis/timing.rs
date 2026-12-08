//! The Mega Drive's clocks (NTSC). One timeline cycle is one 68000 clock: 7 master clocks.

use super::vdp::slots::Slot::{self, External as E, HScroll as H, Name as N, Pattern as P, Refresh as R, Sprite as S};

/// Master clocks a second.
pub const MASTER_HZ: u64 = 53_693_175;
/// Master clocks per 68000 clock.
pub const MCLK_PER_CPU: u32 = 7;
/// Master clocks per line.
pub const MCLK_PER_LINE: u32 = 3420;
/// Lines per frame (NTSC).
pub const LINES: u32 = 262;
/// Clocks of a bus cycle with no wait.
pub const BUS_CYCLE: u8 = 4;
/// The clock of a bus cycle on which DTACK is sampled (0-based).
pub const DTACK_CLOCK: u8 = 2;
/// Idle clocks before reset reads its vectors. ESTIMATE: settled against BlastEm in Task 26.
pub const RESET_IDLE: u8 = 0;
/// Clocks the RESET instruction holds the RESET line asserted (MC68000 user's manual). The Mega
/// Drive wires the line to nothing the CPU sees, so they are idle clocks.
pub const RESET_LINE: u8 = 124;
/// Clocks of an autovectored interrupt's processing, from the instruction's end to the handler's
/// first opcode latched with its queue full, the IACK cycle taking four (MC68000 user's manual).
pub const INTERRUPT_CLOCKS: u8 = 44;
/// The wait clocks the Mega Drive's IACK cycle adds to those four: the VDP answers it with VPA, a
/// synchronous 6800-style cycle whose length depends on the E clock's phase. The bus gives them as
/// `Reply::Wait`; the Mega Drive's bus (Task 16) applies them, not the 68000. ESTIMATE: the shortest E-synchronised cycle; settled against BlastEm in Task 26.
pub const IACK_VPA_WAIT: u8 = 6;
/// 68000 clocks in a frame, rounded down (262 × 3420 / 7 = 128,005.7); only for sizing test runs:
/// the VDP counts the real frames.
pub const CPU_PER_FRAME: u64 = 128_005;
/// DRAM refresh: every `REFRESH_EVERY` 68000 clocks, an access to ROM or work RAM waits
/// `REFRESH_CLOCKS` more. ESTIMATE: Sega's documents don't give the figures; they follow BlastEm's
/// model once Task 26 measures them. Both 0 for now: no refresh.
pub const REFRESH_EVERY: u32 = 0;
pub const REFRESH_CLOCKS: u8 = 0;
/// 68000 clocks between a write of 1 to $A11100 bit 8 and the Z80 granting its bus. ESTIMATE: no
/// public document gives it (the Z80 finishes its current machine cycle first, a few Z80 clocks at
/// most; BlastEm grants after the Z80's current instruction). 0 for now: granted at once.
pub const BUSREQ_GRANT_CLOCKS: u32 = 0;

// The VDP's beam. Index 0 of each pair is H32, index 1 H40. A pixel index counts from the pixel
// where the H counter reads 00h; the counter jumps (H32: 127h to 1D2h, H40: 16Ch to 1C9h, 9 bits,
// the HV counter shows bits 8-1) partway through the line, so a line has 342 pixels in H32 and 420
// in H40 (genvdp, Plutiedev).

/// Pixels in a line.
pub const PIXELS: [u16; 2] = [342, 420];
/// The last pixel before the H counter's jump, and where the counter goes after it (9 bits).
pub const H_JUMP: [(u16, u16); 2] = [(0x127, 0x1D2), (0x16C, 0x1C9)];
/// Active (drawn) pixels in a line, from the pixel where the H counter reads 00h.
pub const ACTIVE_PIXELS: [u16; 2] = [256, 320];
/// Master clocks a pixel: 10 in H32; 8 in H40, except the `H40_SLOW_PIXELS`.
pub const MCLK_PER_PIXEL: [u8; 2] = [10, 8];
/// The H40 pixels (from, to exclusive) that last 10 master clocks, so that 390 × 8 + 30 × 10 =
/// 3420 and a line stays 3420 master clocks in both modes. ESTIMATE: in H40 the pixel clock slows
/// during horizontal sync; which 30 pixels is not in Sega's documents. These are the first 30
/// after the H counter's jump; settled against BlastEm in Task 26.
pub const H40_SLOW_PIXELS: (u16, u16) = (365, 395);
/// The pixel where a line starts: `Vdp::line` increments there, and the `line` lane's spans begin.
/// ESTIMATE: the left border's first pixel, 13 pixels before the H counter's 00h; settled against
/// BlastEm in Task 26.
pub const LINE_START_PIXEL: [u16; 2] = [329, 407];
/// The pixel of line 224 (V28) or 240 (V30) where VINT is raised. ESTIMATE: H counter 01h (H32)
/// and 02h (H40), the figures commonly given for the vertical interrupt; settled against BlastEm
/// in Task 26.
pub const VINT_PIXEL: [u16; 2] = [2, 4];
/// The pixel where the HINT counter counts each line. ESTIMATE: H counter 85h (H32) and A5h
/// (H40), near the end of the active display; settled against BlastEm in Task 26.
pub const HINT_PIXEL: [u16; 2] = [0x10A, 0x14A];
/// The line VINT is raised on, V28 and V30.
pub const VINT_LINE: [u16; 2] = [224, 240];
// The V counter steps as the H counter passes 00h (pixel 0), a few pixels after `LINE_START_PIXEL`:
// until then the HV counter still shows the previous line. ESTIMATE: public timing notes put the
// V counter's step elsewhere in the line (near H counter A5h in H40); settled against BlastEm in
// Task 26 along with `LINE_START_PIXEL`.

// The VDP's access slots. A slot is 2 pixels, so a line has 171 in H32 and 210 in H40; slot `n`
// starts at pixel `2n` (`Vdp::pixel`, counted from H counter 00h). In each slot the VDP does one
// memory access: a name, pattern, sprite or H-scroll fetch for drawing, a DRAM refresh, or an
// external access, the only slots in which the FIFO is drained and the read-ahead reads.
//
// The counts per line are documented: the external slots are the bytes a line of 68000-to-VRAM
// DMA moves in Sega Retro's DMA table (H32 16 active / 167 blank, H40 18 active / 205 blank), and
// the fetches follow from what a line draws (the planes' 2-cell columns, one more for the fine
// scroll, each a name and two pattern slots per plane; one H-scroll fetch; a sprite attribute
// slot per sprite and a pattern slot per 8 sprite pixels, at 20 sprites / 320 pixels in H40 and
// 16 / 256 in H32), which leaves 5 (H40) and 4 (H32) refresh slots. The column layout "A name,
// X, A pattern, A pattern, B name, X, B pattern, B pattern", with the sprite attribute,
// refresh and external slots in the X places, and the sprite patterns in horizontal blanking, is
// the one the public analyses of the VDP give (Nemesis' slot maps, Plutiedev).
//
// ESTIMATE: where exactly each X slot, the refresh slots and the blanking's external slots fall
// is not in a public document this table can name to the slot: refresh here is every fourth
// column's second X slot, and the blanking's external slots sit before the H-scroll fetch. Task
// 26 compares the FIFO's timing with BlastEm (tests/vm/genesis/vdp_fifo.s measures it).
//
// With the display off, or in vertical blanking, every slot is external except the refresh
// ones, which stay where they are in the active tables (`vdp::slots::table`). ESTIMATE: the same
// positions; Sega Retro gives only the counts.
//
// The FIFO takes two external slots for a VRAM word (a byte each) and one for a CRAM or VSRAM
// word (Sega's manual, genvdp). ESTIMATE: the read-ahead takes one external slot to read a word
// from any of the three memories; BlastEm's figure is compared in Task 26.

// The VDP's DMA (`vdp::dma`). Sega's manual and genvdp give what each kind does and Sega Retro's
// table the bandwidth (the external slots: a VRAM byte, or a CRAM or VSRAM word, each); the
// timing around the words is not in a public document. ESTIMATE, all of it to be compared with
// BlastEm in Task 26:
// - Start: BR is asserted on the clock the second control word is written. The 68000 grants it
//   whenever no bus cycle of its own runs (the MC68000 manual's arbitration; `M68k::bus_granted`)
//   and its internal clocks go on meanwhile. No latency between BR and BG, and the first word is
//   read on the next clock with the bus granted: the chip's arbitration takes a clock or so that
//   no document here pins down for the Mega Drive.
// - Source reads: one word a 68000 clock at most, whenever the FIFO has room, so the external
//   slots alone set the rate (a slot comes every 2.3 clocks at best, in H40 blanking). A read
//   takes no bus cycle's 4 clocks, and no word is read ahead of the FIFO.
// - The first words: nothing special happens to them (no repeated or lost first word).
// - End: BR is released on the clock the last word enters the FIFO, and status bit 1 clears
//   when the FIFO has drained it.
// - Fill: its first byte is written in the first external slot after the FIFO has drained the
//   data port write; a fill and a copy hold status bit 1 from the command to their last byte.
// - Copy: two external slots a byte, the read and then the write.

/// H32, display on, an active line: 16 columns of 2 cells (slots 0-127, pixels 0-255), the sprite
/// patterns and the H-scroll fetch in horizontal blanking, then the column the fine scroll brings
/// in. ESTIMATE (positions), see above.
#[rustfmt::skip]
pub const H32_ACTIVE_SLOTS: [Slot; 171] = [
    N, S, P, P, N, E, P, P, // cells 0-1: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 2-3: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 4-5: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 6-7: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 8-9: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 10-11: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 12-13: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 14-15: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 16-17: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 18-19: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 20-21: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 22-23: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 24-25: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 26-27: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 28-29: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 30-31: A name, sprite attributes, A patterns, B name, refresh, B patterns
    S, S, S, S, S, S, S, S, // sprite patterns 0-7
    S, S, S, S, S, S, S, S, // sprite patterns 8-15
    S, S, S, S, S, S, S, S, // sprite patterns 16-23
    S, S, S, S, S, S, S, S, // sprite patterns 24-31
    E, H, E, // external, the H-scroll fetch, external
    N, E, P, P, N, E, P, P, // the column the fine scroll brings in, before H counter 00h: as above, two external
];

/// H40, display on, an active line: 20 columns of 2 cells (slots 0-159, pixels 0-319), then as in
/// H32. ESTIMATE (positions), see above.
#[rustfmt::skip]
pub const H40_ACTIVE_SLOTS: [Slot; 210] = [
    N, S, P, P, N, E, P, P, // cells 0-1: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 2-3: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 4-5: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 6-7: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 8-9: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 10-11: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 12-13: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 14-15: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 16-17: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 18-19: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 20-21: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 22-23: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 24-25: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 26-27: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 28-29: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 30-31: A name, sprite attributes, A patterns, B name, refresh, B patterns
    N, S, P, P, N, E, P, P, // cells 32-33: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 34-35: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, E, P, P, // cells 36-37: A name, sprite attributes, A patterns, B name, external, B patterns
    N, S, P, P, N, R, P, P, // cells 38-39: A name, sprite attributes, A patterns, B name, refresh, B patterns
    S, S, S, S, S, S, S, S, // sprite patterns 0-7
    S, S, S, S, S, S, S, S, // sprite patterns 8-15
    S, S, S, S, S, S, S, S, // sprite patterns 16-23
    S, S, S, S, S, S, S, S, // sprite patterns 24-31
    S, S, S, S, S, S, S, S, // sprite patterns 32-39
    E, H, // external, the H-scroll fetch
    N, E, P, P, N, E, P, P, // the column the fine scroll brings in, before H counter 00h: as above, two external
];
