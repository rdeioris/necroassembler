//! The Master System's and the Game Gear's clocks. One timeline cycle (a tick) is one Z80 T-state:
//! the master clock / 15. Every value names its source; a value no document settles is marked
//! ESTIMATE with the reason.

use super::options::Video;

/// Master clocks a second, NTSC: the 315-5124's crystal, 53.693175 MHz (15 × the NTSC colour
/// subcarrier, 3.579545 MHz; SMS Power's development notes, Charles MacDonald's msvdp.txt).
pub const MASTER_HZ_NTSC: u64 = 53_693_175;
/// Master clocks a second, PAL: 53.203424 MHz (12 × the PAL colour subcarrier, 4.43361875 MHz;
/// the same sources).
pub const MASTER_HZ_PAL: u64 = 53_203_424;
/// Master clocks per tick: the Z80 runs at master / 15, 3.579545 MHz NTSC, 3.546894 MHz PAL
/// (SMS Power).
pub const MCLK_PER_TICK: u32 = 15;
/// Master clocks per pixel: the VDP's pixel clock is master / 10 (msvdp.txt: 342 pixels in a line
/// of 3420 master clocks).
pub const MCLK_PER_PIXEL: u32 = 10;
/// Pixels per line, borders and blanking included (msvdp.txt).
pub const PIXELS_PER_LINE: u32 = 342;
/// Ticks per line: 342 × 10 / 15.
pub const TICKS_PER_LINE: u32 = PIXELS_PER_LINE * MCLK_PER_PIXEL / MCLK_PER_TICK;
/// Lines per frame, NTSC and PAL (msvdp.txt). The Game Gear is NTSC everywhere.
pub const LINES_NTSC: u32 = 262;
pub const LINES_PAL: u32 = 313;
/// Ticks per frame: 228 × 262 and 228 × 313.
pub const TICKS_PER_FRAME_NTSC: u64 = TICKS_PER_LINE as u64 * LINES_NTSC as u64;
pub const TICKS_PER_FRAME_PAL: u64 = TICKS_PER_LINE as u64 * LINES_PAL as u64;
/// Ticks per audio sample: the YM2413 takes the Z80's clock and makes a sample every 72 cycles
/// (Yamaha's YM2413 application manual: the sampling frequency is the clock / 72, 49.7 kHz from
/// 3.58 MHz). The PSG is mixed in at the same rate.
pub const SAMPLE_TICKS: u32 = 72;
/// Ticks per PSG step: the SN76489 divides its clock (the Z80's) by 16 (SMS Power's SN76489
/// notes).
pub const PSG_DIVIDER: u32 = 16;

// ---------------------------------------------------------------- the beam
//
// `pixel` counts the 342 pixels of a pass of the VDP's 9-bit pixel counter from the one where the
// H counter reads $00, the first pixel of the active display (msvdp.txt: "active display" is H
// counter $00-$7F), so pixels 0-255 are the active display's. The pixel counter (whose top 8 bits
// are the H counter) counts $000-$127, then jumps to $1D2 and counts to $1FF (msvdp.txt's H counter
// ranges, $00-$93 then $E9-$FF). msvdp.txt's horizontal segments, in pixels, from pixel 0:

/// The active display: H counter $00-$7F.
pub const ACTIVE_PIXELS: u16 = 256;
/// The right border, $80-$87 (15 pixels), the right blanking, $87-$8B (8), the horizontal sync,
/// $8B-$ED (26), the left blanking, $ED-$EE (2), the colour burst, $EE-$F5 (14), the left
/// blanking again, $F5-$F9 (8), and the left border, $F9-$FF (13).
pub const RIGHT_BORDER_PIXELS: u16 = 15;
pub const RIGHT_BLANK_PIXELS: u16 = 8;
pub const HSYNC_PIXELS: u16 = 26;
pub const LEFT_BLANK_PIXELS: u16 = 2 + 14 + 8;
pub const LEFT_BORDER_PIXELS: u16 = 13;
/// Where the pixel counter jumps: after $127 (H counter $93) comes $1D2 (H counter $E9).
pub const PIXEL_COUNTER_LAST: u16 = 0x127;
pub const PIXEL_COUNTER_JUMP: u16 = 0x1D2;
/// The pixel the line starts at: the line number (and the V counter) steps here, so a line is its
/// left border, its active display, its right border and the horizontal blanking and sync.
/// ESTIMATE: msvdp.txt says the V counter increments "at the end of each scanline" but has no
/// information on where events happen within one; the left border's first pixel (H counter $F9)
/// keeps a line's visible pixels together, as the Mega Drive's VDP does here (genesis/timing.rs's
/// LINE_START_PIXEL). Task 26: BlastEm 1.0's H counter, latched before and after its V counter steps
/// (tests/vm/sms/vdp_counters.s's samples), puts the step between H $F0 and $FB, which $F9 is in;
/// MAME 0.276 latches no H counter (it reads $00), so the pixel stays an ESTIMATE.
pub const LINE_START_PIXEL: u16 = PIXELS_PER_LINE as u16 - LEFT_BORDER_PIXELS;

// The vertical layout, from msvdp.txt's table: the active display, the bottom border, the bottom
// blanking (3 lines), the vertical sync (3), the top blanking (13) and the top border, in lines.

/// NTSC: 192 lines (24 + 3 + 3 + 13 + 27), 224 (8 + 3 + 3 + 13 + 11). 240 lines don't work on an
/// NTSC console (msvdp.txt: the picture rolls; it gives no border or blanking): ESTIMATE 0 + 3 + 3 +
/// 13 + 3, the blanking and sync kept and the top border what's left of 262.
pub const LAYOUT_NTSC: [[u16; 6]; 3] = [[192, 24, 3, 3, 13, 27], [224, 8, 3, 3, 13, 11], [240, 0, 3, 3, 13, 3]];
/// PAL: 192 lines (48 + 3 + 3 + 13 + 54), 224 (32 + 3 + 3 + 13 + 38), 240 (24 + 3 + 3 + 13 + 30).
pub const LAYOUT_PAL: [[u16; 6]; 3] = [[192, 48, 3, 3, 13, 54], [224, 32, 3, 3, 13, 38], [240, 24, 3, 3, 13, 30]];

/// The V counter's sequences (msvdp.txt), as the value the count runs to from $00 (past $FF it
/// wraps to $00 in 8 bits) and the value it jumps to after it, for 192, 224 and 240 lines.
/// NTSC: $00-$DA then $D5-$FF; $00-$EA then $E5-$FF; $00-$FF then $00-$05 (msvdp.txt writes $06,
/// one line more than the 262: the count of lines wins).
pub const VCOUNT_NTSC: [(u16, u16); 3] = [(0xDA, 0xD5), (0xEA, 0xE5), (0x105, 0x106)];
/// PAL: $00-$F2 then $BA-$FF; $00-$FF, $00-$02 then $CA-$FF; $00-$FF, $00-$0A then $D2-$FF.
pub const VCOUNT_PAL: [(u16, u16); 3] = [(0xF2, 0xBA), (0x102, 0xCA), (0x10A, 0xD2)];

// ---------------------------------------------------------------- interrupts

/// The frame interrupt is raised on the line this many after the active display's last: $C1 in
/// 192 lines, $E1 in 224, $F1 in 240 (msvdp.txt: "the VDP will attempt to generate a frame
/// interrupt" on those lines; the spec's "the line after the active display" is the line after
/// the one the line counter last counts, 192 in 192 lines).
pub const FRAME_INT_LINES_AFTER: u16 = 1;
/// The pixel the frame interrupt is raised at: as the line starts (`LINE_START_PIXEL`), when the
/// V counter steps onto $C1. ESTIMATE: msvdp.txt has no information on where in a line events
/// happen, and the references disagree (Task 26, a program polling the V counter with the frame
/// interrupt on, timed in both traces): MAME 0.276 takes it 0-9 T-states after the step, as here,
/// BlastEm 1.0 18-29 (about 26 pixels later; its H counter latched in tests/vm/sms/vdp_int.s's frame
/// interrupt handler reads $47-$48 to necro-vm's $3A-$3C). Where MAME and BlastEm disagree on the
/// VDP the spec follows BlastEm, but the line interrupt, where they agree, is raised at the step
/// too: kept until a capture decides.
pub const FRAME_INT_PIXEL: u16 = LINE_START_PIXEL;
/// The pixel the line counter counts at (reloaded from register 10 outside the active display
/// and the line after it, decremented on those, raising the line interrupt as it underflows,
/// msvdp.txt): as the line starts, with the V counter's step, so register 10 = N raises it as
/// line N starts and a handler reads the V counter as N. msvdp.txt doesn't say where in a line;
/// MAME 0.276 and BlastEm 1.0 agree (Task 26): a program polling the V counter with line
/// interrupts on every line, timed in both traces, has MAME take the interrupt 0-9 T-states after
/// the step and BlastEm 4, as the interrupt waits for the polling loop's instruction to end; in
/// tests/vm/sms/vdp_int.s's handler both read the V counter as N, and BlastEm's H counter latch,
/// $39-$3C, is necro-vm's since. It was the end of the line's active display (H $80), 180
/// T-states later. (MAME draws a line whole, so a colour its handler changes shows from the next
/// line, where necro-vm's shows from the pixel the write lands on: examples/sms/interrupts.s's
/// split, report only.)
pub const LINE_COUNTER_PIXEL: u16 = LINE_START_PIXEL;

/// The H counter's value before TH first rises (the port reads the latch only, msvdp.txt).
/// ESTIMATE: nothing documents it; 0.
pub const H_LATCH_START: u8 = 0;

/// The status register's bits 4-0 until a legacy mode's sprites set them (the fifth sprite's
/// number). ESTIMATE: msvdp.txt says the Master System's VDPs leave them as garbage; $1F (the last
/// sprite number, what a TMS9918 leaves after a line without a fifth sprite) is a choice. Task 26:
/// the references disagree, MAME 0.276 reads $1F or $00 here (tests/vm/sms/vdp_int.s,
/// vdp_render.s), BlastEm 1.0 $08 (and the Game Gear's MAME $04).
pub const STATUS_LOW_START: u8 = 0x1F;

// ---------------------------------------------------------------- access slots
//
// A line has 171 slots, one every two pixels: slot `s` starts at pixel 2s (`pixel` counts from the
// active display's first). What each slot does in mode 4 comes from the one published slot-level
// capture, Mask of Destiny's (BlastEm's author) logic analyser trace of mode 4 on a Mega Drive's
// VDP (SMS Power forums, "Genesis Mode 4 VRAM Timing", topic 16485, 2017), which lists a line as:
// two sprite blocks (X and pattern number, then the pattern row, of the next line's sprites 0-3),
// 2 CPU slots, HSYNC falling, 3 CPU slots, two sprite blocks (sprites 4-7; HSYNC rises before
// sprite 7's pattern), 2 CPU slots, 8 slots reading the Y of sprites 0-15 two at a time, 8
// background blocks of 16 slots (four columns, each a name table word and two pattern slots; the
// second slot of each block free for the CPU, the Y of six more sprites after the second, third and
// fourth name), and 4 CPU slots: 171 slots, 19 for the CPU, no refresh (`slots.rs` builds it). The
// Master System's own VDPs were not captured: their CPU accesses are taken to be timed the same,
// as the 26 T-states below agree.

/// The pixel the capture's first slot (sprite 0's X) starts at. ESTIMATE: the capture places
/// HSYNC's fall between its slots 13 and 14 and its rise 13 slots (26 pixels) later, msvdp.txt's
/// 26-pixel sync from pixel 279 (H counter $8B); slot 14 at pixel 278, the nearest slot edge, puts
/// the capture's first slot at pixel 250 (our slot 125). It also leaves each column's pattern row
/// fetched 6 pixels before its first pixel is shown (unscrolled), as a shifter needs.
pub const SLOT_CAPTURE_START: usize = 125;

/// The slots of a line outside the active display, or with the display off: refresh and the CPU
/// alternating, slot 0 a refresh, so 85 CPU slots a line. From Maxim's figure (SMS Power forums,
/// "VDP Timing Constraints", topic 16298): outside the active display the VDP takes a byte every
/// 2.68 T-states (228 / 85 = 2.68). ESTIMATE: which of a pair is the refresh; TmEE's inspection of
/// a Master System II in topic 16485 (64 slots in the first 256 pixels) agrees with one in two.
pub const BLANK_CPU_EVERY: usize = 2;

/// A data port access is served by the first CPU slot that starts at least this many pixels after
/// the access reaches the VDP (it waits in the meantime; a second arriving while it waits is
/// lost: a write doesn't reach VRAM or CRAM, a read's refill doesn't happen, and the address
/// doesn't step). ESTIMATE, chosen to give the documented spacing: Maxim's test on a Master System
/// II (SMS Power forums, "VRAM access speed during display period", topic 2126) found writes 24 and
/// 25 T-states apart in the active display corrupted and 26 or more safe, and sverx's 2014 test
/// (topic 16298) that anything faster than 26 corrupts; the official figures are 29 (the Mark III
/// manual) and 28 (the Game Gear's). The capture's largest gap between CPU slots is 16 slots (32
/// pixels, 21.3 T-states); with 7 pixels of setup a second write 26 T-states (39 pixels) after the
/// first always finds it served, and one 25 T-states after it does not in 3 of a line's 228
/// places. `slots.rs`'s tests and `vdp_access.s` pin it. Task 26 can't settle it: neither reference
/// loses a write (MAME 0.276 times no slots; BlastEm 1.0's sms1, sms2 and gg VDPs land every
/// second write of vdp_access.s at every spacing).
pub const ACCESS_SETUP_PIXELS: u8 = 7;

/// Text's first column: column k's name is fetched at slot `TEXT_FIRST_SLOT + 3k` (mod 171), its
/// pattern row in the next slot and the CPU's after it, so column k's row is ready 8 pixels before
/// its first, `TEXT_LEFT + 6k`. ESTIMATE: no capture of the Master System's VDPs in the TMS9918
/// modes was published; the TMS9918A data manual gives only the access windows (2 µs in Text),
/// which this layout keeps (`slots.rs`'s `TEXT`).
pub const TEXT_FIRST_SLOT: usize = PIXELS_PER_LINE as usize / 2 - 2;

// ---------------------------------------------------------------- the picture

/// Text's first pixel in the 256-pixel active display: its forty 6-pixel columns are 240 pixels,
/// with 8 of backdrop at each side. ESTIMATE: the TMS9918A data manual draws Text's 240 pixels
/// centred and gives no pixel count for the sides (`legacy.rs`).
pub const TEXT_LEFT: usize = 8;
/// The TMS9918 sprites' early clock bit moves a sprite this many pixels left (the TMS9918A data
/// manual: 32 pixels); register 0 bit 3 a further 8 (msvdp.txt), as in mode 4.
pub const EARLY_CLOCK_SHIFT: isize = 32;
/// The Game Gear's window: the active display's pixels and lines its LCD shows, 160 × 144 centred
/// in the 256 × 192 (SMS Power's Game Gear notes; msvdp.txt section 14). ESTIMATE in the 224-line
/// mode, where it stays at lines 24-167: msvdp.txt says the GG's resolution "is fixed and does not
/// change", not where the window sits (`render.rs`).
pub const GG_WINDOW_X: std::ops::Range<u16> = 48..208;
pub const GG_WINDOW_Y: std::ops::Range<u16> = 24..168;

// ---------------------------------------------------------------- sound

/// The PSG's level in the mix, in sixteenths of its centred output (±4096 a channel at volume 0),
/// so ±1280 a channel. ESTIMATE: the Mega Drive's value (`genesis::timing::PSG_LEVEL`, between
/// MAME's and BlastEm's there) (`sound.rs`). Task 26 measured the references' levels (RMS against
/// necro-vm's mix, examples/sms/fm.s on the PSG without the FM unit): BlastEm 1.0 0.99, MAME 0.276
/// 3.76; they disagree, and neither is a measurement of the console's output.
pub const PSG_LEVEL: i32 = 5;
/// The YM2413's sum of 9-bit levels to the 16-bit sample: 7 puts its loudest output (±4608, every
/// slot at full scale) just inside 16 bits, a melodic channel at full volume at ±1785, a little
/// above a PSG channel. ESTIMATE, as `PSG_LEVEL`. Task 26: MAME 0.276's `smsj`, playing necro-vm's
/// own instrument table, is 2.1 times as loud on examples/sms/fm.s's FM tune (3.6 on
/// tests/vm/sms/fm.s), against 3.76 for the PSG: its FM is about 0.56 of necro-vm's against the
/// PSG. BlastEm 1.0 has no FM unit in Master System mode, so there is nothing to settle it with.
pub const FM_GAIN: i32 = 7;
/// Ticks per pulse of the C-Sync counter port $F2's bits 7-5 read (`sound.rs`): a pulse a line,
/// counted from 0 at power on. ESTIMATE: the vertical sync's equalising and serration pulses,
/// which C-Sync also carries, are not counted, and nothing documents the counter's power-on value.
/// No program relies on it, and neither reference shows the counter: Task 26's fm.s detects the
/// FM unit through $F2 as MAME 0.276's `smsj` does.
pub const CSYNC_PULSE_TICKS: u32 = TICKS_PER_LINE;

// ---------------------------------------------------------------- estimates kept with their code
//
// Some ESTIMATEs are tables or rules rather than numbers, and stay where they are used; each is
// marked ESTIMATE there with its reason:
//
// - `vdp/slots.rs`: `LEGACY`, the TMS9918 modes' slots (mode 4's capture with the TMS9918's
//   fetches in its places: four sprites in the first sprite block, the second the CPU's, a sprite
//   a Y slot, each column's pattern then colour byte) and `TEXT` (`TEXT_FIRST_SLOT` above): no
//   capture of these modes was published.
// - `vdp/render.rs`: mode 4's sprite search skips the lines past the active display; the
//   315-5124's pattern mask lands on the number's bits 7 and 6; the collision flag is set under
//   the left column blank too; register 0 bit 3, the zoom and the size are taken when the line's
//   sprites are laid out; a fetch line that starts while not rendering searches no sprites (the
//   start's included: `Vdp::new`).
// - `vdp/legacy.rs`: which TMS9918 mode each undocumented M1-M3 mix is; the invalid text mode drawn
//   as Text in CRAM's colours; Graphic II's register 3 and 4 masks on every model; the fifth
//   sprite field's number without a fifth sprite (the last sprite checked); a collision whatever
//   the sprites' colours; the 315-5124's TMS9918 palette as the 315-5246's (`TMS_PALETTE`).
// - `mapper.rs`: the cartridge RAM over $C000 is its first 16 KB, whatever $FFFC bit 2 says.
// - `bus.rs`: the first Master System's open bus on ports $00-$3F reads $FF, as the Master
//   System II's.
// - `chips/ym2413/`: a write takes effect at once; a modulator's slot gives the DAC 0; the LFOs'
//   and the noise's power-on values; the rhythm sounds' phase details the die notes leave open;
//   when the test register's bits take hold; the order of the envelope's steps inside a sample
//   (mod.rs and slot.rs).

/// Lines per frame for `video`.
pub fn lines(video: Video) -> u32 {
    match video {
        Video::Ntsc => LINES_NTSC,
        Video::Pal => LINES_PAL,
    }
}

/// Ticks per frame for `video`.
pub fn ticks_per_frame(video: Video) -> u64 {
    match video {
        Video::Ntsc => TICKS_PER_FRAME_NTSC,
        Video::Pal => TICKS_PER_FRAME_PAL,
    }
}

/// The Z80's clock in Hz (the tick rate), rounded down.
pub fn cpu_hz(video: Video) -> u64 {
    match video {
        Video::Ntsc => MASTER_HZ_NTSC / MCLK_PER_TICK as u64,
        Video::Pal => MASTER_HZ_PAL / MCLK_PER_TICK as u64,
    }
}

/// The audio log's rate in Hz: the Z80's clock / 72, rounded to the nearest.
pub fn audio_rate(video: Video) -> u32 {
    let mclk = match video {
        Video::Ntsc => MASTER_HZ_NTSC,
        Video::Pal => MASTER_HZ_PAL,
    };
    let per = (MCLK_PER_TICK * SAMPLE_TICKS) as u64;
    ((mclk + per / 2) / per) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_228_t_states_and_a_frame_as_the_spec_says() {
        assert_eq!(TICKS_PER_LINE, 228);
        assert_eq!(PIXELS_PER_LINE * MCLK_PER_PIXEL, TICKS_PER_LINE * MCLK_PER_TICK, "a whole number of ticks");
        assert_eq!(ticks_per_frame(Video::Ntsc), 59_736);
        assert_eq!(ticks_per_frame(Video::Pal), 71_364);
        assert_eq!((lines(Video::Ntsc), lines(Video::Pal)), (262, 313));
    }

    #[test]
    fn the_clocks() {
        assert_eq!(cpu_hz(Video::Ntsc), 3_579_545);
        assert_eq!(cpu_hz(Video::Pal), 3_546_894);
        assert_eq!(audio_rate(Video::Ntsc), 49_716);
        assert_eq!(audio_rate(Video::Pal), 49_262);
        assert_eq!(SAMPLE_TICKS % PSG_DIVIDER, 8, "a PSG step doesn't divide a sample: the mix averages");
    }
}
