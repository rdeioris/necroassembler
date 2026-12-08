# PlayStation SPU — design

Date: 2026-12-08. Builds on the PlayStation cycle debugger
(`2026-12-07-psx-cycle-debugger-design.md`) and sits beside the GPU and GTE designs
(`2026-12-07-psx-gpu-design.md`, `2026-12-07-psx-gte-design.md`).

## Goal

The debugger's SPU is a stub: it stores its 512 registers, traces key on and key off, and keeps
sound RAM written by manual transfers and DMA 4. No voice plays, ENDX and the envelope levels never
move, SPUSTAT only mirrors SPUCNT, and snapshots leave sound RAM out. This makes it a real SPU:
the 24 voices, the envelopes, the reverb and the capture buffers as psx-spx describes them, so
everything a program can read back behaves as on hardware; the output heard in the debugger; and
the SPU's state shown beside the GPU and GTE.

In:

- 24 voices: 4-bit ADPCM decoding with loops and ENDX, the 4.12 pitch counter, Gaussian
  interpolation, pitch modulation, noise, ADSR envelopes, volume sweeps.
- Main, reverb and CD volumes, with sweeps; the mix; the reverb unit at 22.05 kHz, working in sound
  RAM.
- The capture buffers (CD L/R, voice 1, voice 3) in the first 4 KiB of sound RAM.
- Transfers: the 32-halfword FIFO for manual writes, the transfer control register (1DACh),
  SPUSTAT's busy and request bits, DMA 4 with its timing.
- The SPU interrupt (IRQ 9) from the IRQ address, hit by voice fetches, transfers and capture
  writes.
- A sample every 768 CPU cycles (44.1 kHz), kept in an audio log; the debugger plays it.
- An SPU tab in the debugger, an Audio lane on the timeline, SPU breakpoints.

Out, documented in the code as known gaps:

- CD audio input: the CD-ROM has no disc, so the CD path (volumes, enables, capture) runs on
  silence until a disc is emulated.
- Timing inside a sample: the voices, the mix and the reverb all happen at once at the sample's
  cycle; a register read between samples sees the state of the last sample.
- Per-voice audio for soloing or muting voices on playback (it would cost 24 times the memory;
  easy to add over the audio log later).

## Legal ground rules

As for the GPU and GTE: behaviour comes from psx-spx and public descriptions, checked against MAME
as a black box and against ps1-tests' hardware log. No code is taken from other emulators. The
Gaussian table and the reverb algorithm are written from psx-spx's description. ps1-tests data is
imported under its MIT licence; its programs are not run.

## Structure

`psx/spu.rs` becomes `psx/spu/`, split as `gpu/` is:

- **`mod.rs`** — `Spu`: the registers (reads and writes, with the registers that read back live:
  ENVX at voice +0Ch, the current volumes at 1E00h-1E5Fh, ENDX at 1D9Ch, SPUSTAT), sound RAM, the
  clock, the mix, the capture buffers, the IRQ, `Component` save/restore and `state_json()`.
  `tick(cycle, irq, trace)` is called by the machine every cycle and does its work every 768th
  (from a countdown saved in snapshots), returning the stereo sample produced, if any.
- **`voice.rs`** — `Voice`: the ADPCM decoder (a block's 28 samples, filters 0-4, shift 0-12 and
  the clamping of 13-15), the block flags (loop end, repeat, loop start → the repeat address,
  ENDX; loop end without repeat releases the voice and mutes it), the pitch counter (4.12, step
  clamped to 4000h, modulated by the previous voice's output when its FM bit is set, voice 0
  never), the 4 previous samples and the 512-entry Gaussian table, the noise replacing samples
  when its bit is set. Key on: start address to the current address, ADSR to attack at level 0,
  ENDX cleared, the repeat address set unless the program wrote it; key off: release. Both act at
  the next sample.
- **`envelope.rs`** — `Adsr` (attack, decay, sustain, release; linear and exponential, increase
  and decrease; the rate's shift and step and the cycle counter) and `Sweep`, the same engine
  for the voice volumes and the main volumes in sweep mode.
- **`reverb.rs`** — the reverb at 22.05 kHz (every other sample): the input from the voices in
  reverb mode and CD, the same-side and different-side reflections, the combs, the two all-pass
  filters, the work area as a ring buffer from mBASE to the end of sound RAM (its writes reach
  sound RAM and can raise the IRQ), and the output volume. SPUCNT bit 7 enables writes to the work
  area.
- **`transfer.rs`** — the FIFO, the transfer address, the transfer control register, SPUSTAT's bits
  (busy, DMA read/write request, the transfer mode echo), and the DMA 4 port with its timing.

`bus.rs` changes only where it calls the SPU (its stub calls stay as they are, with the tick
added in `Psx::tick` beside the GPU's), so the CPU-timing work in `bus.rs`, `timing.rs` and
`memctrl.rs` is not touched.

## Behaviour

- **The sample.** Every 768 cycles: each voice in order (fetch and decode a block when it needs
  one, step the pitch counter, interpolate, apply the envelope, the volume and the sweep); the noise
  generator; the voices' sums into dry and reverb inputs; the capture writes (one halfword each to
  the four 1 KiB buffers, at the position SPUSTAT bit 11 reports); the reverb on every other
  sample; the main volume; the clamp to 16 bits. SPUCNT bit 15 (SPU enable) off: the voices stop,
  as psx-spx says; bit 14 (unmute) off: the output is 0 but the voices run.
- **The IRQ.** SPUCNT bit 6 on and the IRQ address (1DA4h × 8) touched by a voice's block fetch,
  a manual or DMA transfer, a capture write or a reverb access: SPUSTAT bit 6 set and IRQ 9
  requested. Bit 6 off acknowledges.
- **SPUSTAT.** Bits 0-5 follow SPUCNT; bit 6 the IRQ; bits 7-9 the DMA request lines and the
  transfer direction; bit 10 busy while the FIFO is being written to sound RAM; bit 11 the capture
  half.
- **Transfers.** A manual write fills the FIFO (32 halfwords); SPUCNT's mode "manual" writes it to
  sound RAM, a halfword at a time over time, busy meanwhile. DMA 4 writes and reads at the rate the
  `memory-transfer` hardware log implies. The transfer control register's type field (1DACh) is
  stored; types other than the normal 2 are noted in the trace as not emulated.

## The debugger

### State JSON

`state_json` gains an `spu` object from `Spu::state_json()`:

- `cnt`, `stat` (hex) and `cntbits`, `statbits` (the set bits by name: "enable", "unmute",
  "reverb", "irq", "transfer manual"...);
- `main`, `reverbvol`, `cdvol`: set and current L/R;
- `transfer` (address, mode), `irqaddr`, `reverbbase`, `endx`, `noise`, `fm`, `reverbon` (voice
  bit masks, hex);
- `voices`: 24 objects with `on`, `pitch`, `start`, `addr` (current), `repeat`, `phase`
  ("attack", "decay", "sustain", "release", "off"), `level` (ENVX), `vol` (current L/R), `out` (the
  last sample).

### SPU tab

The coprocessor column keeps the GPU on top; the space the GTE panel has now becomes two tabs,
**GTE** and **SPU**. A run that stops at an SPU breakpoint shows the SPU tab, at a GTE one the GTE
tab. The SPU tab:

- **Header**: SPUCNT and SPUSTAT decoded, the main volume, and two buttons: ▶ plays the timeline's
  visible range, ▶| plays from the cursor to the frontier. Playing again stops the last one.
- **Sound RAM strip**: a canvas with all 512 KiB, a column of pixels per span of bytes, the bytes
  shaded by value, outlined like the VRAM view with a legend: the capture buffers, the reverb work
  area, each active voice's start, repeat and current address, the transfer address, the IRQ
  address. A click opens the memory view in the `spu` space at that address.
- **Voices**: 24 rows (number, key state, pitch, ADSR phase and a level bar, L/R volume, current
  address); voices that are off are dimmed. The list scrolls.

Below 1200px the column stacks under the CPU panels as now, tabs and all.

### Timeline

- The **SPU lane** keeps the key on and key off points and gains runs for transfers (manual and DMA)
  and points for the SPU IRQ and for each voice setting ENDX ("voice 3 loop end").
- A new **Audio lane** (`Lane::Audio`, after SPU) draws the waveform from the audio log: the
  minimum and maximum per pixel, left and right overlaid. Dragging the ruler moves the cursor, as it
  does now.

### Audio log and playback

`Timeline` keeps an audio log: every stereo sample from the start to the frontier (each sample's
cycle is known from the SPU's clock, so a cycle maps to a sample index). The machine is
deterministic, so going back never changes it; when an input change cuts the frontier back, the
log is cut back with it. It is capped at 10 minutes (106 MB of i16 stereo); past the cap new
samples are not kept and the SPU tab says so. `Debugger.audio(from, to)` returns the samples
between two cycles as an `Int16Array` (interleaved L, R), and `Debugger.audio_peaks(from, to,
width)` the min/max per pixel for the lane. `web/debugger.js` plays with Web Audio at 44.1 kHz.
Stepping makes no sound.

### Breakpoints and search

`spuirq` (the SPU interrupt is raised), `keyon` (any voice is keyed on; `keyon:N` voice N) and
`voiceend` (a voice sets its ENDX bit; `voiceend:N`), in `Breakpoint::parse` and the breakpoint
menu. Search finds SPU runs and points by kind and text like other lanes.

## Snapshots

`Spu`'s save/restore covers sound RAM, every voice's state (decoder position, previous samples,
pitch counter, envelope), the sweeps, the reverb position, the FIFO, the capture position and the
sample countdown, so a run replayed from a snapshot produces the same samples.

## Testing

1. **By hand.** Unit tests in `spu/`, worked out from psx-spx's formulas so a failure points at
   one: ADPCM blocks for each filter, shifts 0-12 and 13-15; the block flags and ENDX; the Gaussian
   interpolation at counter 0 and its table's endpoints; the pitch counter, its clamp and FM; each
   ADSR phase in both modes and directions, with sustain level and release; sweeps; the noise
   sequence for a few clock settings; reverb on an impulse; the IRQ from each source; the capture
   positions and SPUSTAT bit 11; SPUCNT enable and unmute; save and restore in the middle of a note.
2. **Hardware log (ps1-tests).** `tools/vm/import-spu-tests.py` fetches ps1-tests at the GTE
   import's pinned commit and copies `spu/memory-transfer`'s log with the repository's MIT
   `LICENSE` and a README into `crates/necro-vm/tests/data/spu/`. `crates/necro-vm/tests/
   spu_hardware.rs` rewrites its 7 cases (the transfer control register, a manual write, DMA read
   and write, the DMA write and read timings, SPUCNT copied to SPUSTAT) in this project's own
   code and requires the logged results.
3. **MAME.** `tests/vm/psx/spu.s` plays notes with each ADSR mode, loops with and without repeat,
   noise, FM, reverb on a small work area and the IRQ at a voice's loop, then stores in RAM what a
   program can read: ENDX, ENVX, the current volumes, SPUSTAT, the voice 1 and 3 capture buffers
   (the voices' output sample by sample) and the reverb work area. `compare.py` compares that RAM
   with MAME's on the build box, in its own directory `~/necro-build-spu`. Where MAME is known to
   be wrong, the RAM range goes into `KNOWN_MAME_DIFFERENCES` (reported, not failing) and the
   reference doc says which side psx-spx backs. `examples/psx/audio.s` joins the comparison.
   Separately, `compare.py --wav` records MAME's output with `-wavwrite` and compares it with the
   audio log by correlation, as a report only.
4. **Snapshots.** `psx_snapshots` gains a case on `audio.s`: run, go back, replay, and require the
   same state and the same audio log.
5. **Web.** `tools/web/run_tests.mjs` checks the SPU tab renders the 24 voices, the Audio lane
   draws, and `audio()` returns 2 values per 768 cycles.

Done means `cargo test --workspace`, `node tools/web/run_tests.mjs` and the MAME comparison of
`spu.s` and `audio.s` pass.

## Documentation

- `docs/reference/psx.md`: the SPU section describes what is emulated and the gaps, the debugger's
  SPU tab and Audio lane, and the known MAME differences. Edits keep away from the lines the
  CPU-timing work changes.
- `tools/docs/data`: the SPU registers.
- `examples/psx/audio.s`'s header stops implying silence where it does; the playground's text
  about the SPU being a stub goes.
