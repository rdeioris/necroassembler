//! The Mega Drive's clocks (NTSC). One timeline cycle is one 68000 clock: 7 master clocks.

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
// where the H counter reads 00h; the counter jumps (H32: 093h to 1D2h, H40: 16Ch to 1C9h, 9 bits,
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
