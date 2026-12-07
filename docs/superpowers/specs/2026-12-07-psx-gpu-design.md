# PlayStation GPU — design

Date: 2026-12-07. Builds on the PlayStation cycle debugger
(`2026-12-07-psx-cycle-debugger-design.md`) and sits beside the GTE design
(`2026-12-07-psx-gte-design.md`).

## Goal

The debugger's GPU is a stub: it decodes every GP0 and GP1 command, keeps VRAM uploads, fills and
copies, and draws nothing. This makes it a real GPU: every primitive drawn into VRAM bit-exact
with the hardware, the display shown in the debugger, and each command's cost in cycles, so the
time the GPU is busy, and the CPU or DMA waiting for it, shows on the timeline like everything else.

In:

- Polygons (flat, Gouraud, textured, both), lines and polylines, rectangles and sprites, fills and
  VRAM copies.
- Texture pages, 4-bit and 8-bit CLUTs and 15-bit textures, the texture window, rectangle flips.
- Semi-transparency (the 4 modes), dithering, the mask bits, the drawing area and offset.
- A 16-word command FIFO with the GPU's busy time, GPUSTAT's ready bits and the DMA request line,
  so DMA and the CPU wait for the GPU as on hardware.
- A GPU panel in the debugger: VRAM, the display, the FIFO's contents, and the drawing settings.

Out, documented in the code as known gaps:

- The texture cache and the CLUT cache: texels are always read straight from VRAM. A program that
  draws into the texture page it is drawing from without GP0(01h) can see different texels on
  hardware.
- Interlaced drawing (E1h bit 10, odd and even field skipping), the texture-disable bit (GP1(09h)),
  and PAL.
- Drawing pixel by pixel over time: a command draws all its pixels at once (see "Timing").

## Legal ground rules

As for the rest of the machine: behaviour comes from psx-spx and public descriptions, checked
against MAME as a black box and against ps1-tests' reference images. No code is taken from other
emulators (Mednafen and older DuckStation are GPL; current DuckStation is under a non-commercial
licence). The ps1-tests data is imported under its MIT licence, as for the GTE, and its test
programs are not run: their command streams are rewritten for this project, citing the source.

## Structure

`crates/necro-vm/src/psx/gpu.rs` becomes `crates/necro-vm/src/psx/gpu/`:

```
gpu/
  mod.rs        the Gpu component: GP0/GP1 ports, FIFO, GPUSTAT, busy countdown, tick,
                GPUREAD, the state JSON, save and restore
  command.rs    parameter counts, decoding into typed primitives, describe() (the existing
                texts), and each FIFO word's role for the debugger
  raster.rs     triangles: the edge walker and the attribute gradients
  line.rs       lines and polylines
  rect.rs       rectangles, fills and VRAM copies
  pixel.rs      one pixel's path: texture window, texel and CLUT fetch, modulation, blending,
                dither, mask, write
  vram.rs       16-bit VRAM access with wrapping, over the existing PagedMem
```

Costs go into `timing.rs` as `GPU_*` constants. Outside `gpu/`, the edits are small and named:

- `bus.rs`: call `gpu.tick` after the video tick; the `gpufull` happening for breakpoints.
- `dma.rs`: channel 2 in request and linked-list modes moves a word only while the GPU asks for one.
- `trace.rs`: one new lane, `Lane::GpuFifo`.
- `state.rs`: one line adding `gpu.state_json()`.
- `web/debugger.js`: mounting the panel, which lives in a new `web/gpu-view.js`.

The GTE is being built at the same time on master and touches `state.rs`, `trace.rs` and
`web/debugger.js`; keeping the GPU's edits there to a few lines keeps the merge simple.

## Timing

### Clock

The GPU runs on the video clock, 11/7 of the CPU clock. Costs are in GPU cycles and are counted
in the 1/7-unit steps `video.rs` already uses (a CPU cycle is 11 units), so nothing drifts.

### The FIFO

- GP0 words, from the CPU or from DMA, go into a 16-word FIFO.
- When the GPU is idle and the whole command at the head of the FIFO has arrived, it takes the
  command out, decodes it, draws it into VRAM in that same cycle, and stays busy for the command's
  cost. Stepping one cycle past the start shows the whole primitive in VRAM.
- E1h–E6h, nop (00h), clear cache (01h) and the interrupt request (1Fh) go through the FIFO too,
  with a small fixed cost, so they take effect in order with the drawing.
- A polyline is taken out of the FIFO segment by segment: each segment is drawn as soon as its two
  points are there, and the command ends at the terminator word (`5xxx5xxx`).
- GP1 commands bypass the FIFO and act at once; GP1(01h) empties it and ends any transfer.

### Transfers

- **CPU to VRAM (A0h).** After its 3 words, the data words pass through the FIFO and are written to
  VRAM at a cost per halfword. The transfer is a single run on the GPU lane.
- **VRAM to CPU (C0h).** After a setup cost, GPUSTAT bit 27 (ready to send) is set and GPUREAD
  returns the data, as now.
- **Fill (02h) and VRAM copy (80h)** draw at once like primitives, with costs per line and per pixel.

### GPUSTAT and DMA

- Bit 26, ready for a command word: the FIFO is empty and the GPU isn't busy.
- Bit 28, ready for a DMA block: the FIFO isn't full.
- Bit 27, ready to send VRAM: a C0h transfer is ready.
- Bit 25, the DMA request, by the DMA direction (GP1(04h)): 0 off, 1 the FIFO isn't full, 2 bit 28,
  3 bit 27.
- DMA channel 2 in request mode (1) and linked-list mode (2) moves a word only while bit 25 is set,
  and goes on when it is set again. Block mode (0) doesn't wait, as on hardware. Today the DMA
  assumes "devices are always ready"; this is the first device that isn't.
- A CPU write to GP0 while the FIFO is full is lost. It is a flagged point on the GPU lane ("GP0
  write lost: FIFO full") and a breakpoint kind, `gpufull`, since it is always a bug in the program.
  ESTIMATE: psx-spx doesn't settle what the hardware does.

### Costs

All in `timing.rs`, all ESTIMATE:

- a setup cost per primitive kind, more for Gouraud, textured and semi-transparent ones
- a cost per line drawn and per pixel drawn, more per pixel for textured and for blended pixels;
  the line and pixel counts come from the rasteriser itself
- per halfword for uploads, per line and per pixel for fills and copies
- the small fixed cost of the other commands

The values follow the descriptions of ps1-tests' `gpustat`, `bandwidth` and `benchmark` tests.
`compare.py` reports how far the totals drift from MAME's; they don't fail the comparison.

## Drawing

### Vertices

- Coordinates are 11-bit signed; the drawing offset (E5h) is added.
- A triangle whose bounding box is wider than 1023 or taller than 511 pixels is not drawn. This is
  checked per triangle, so one half of a quad can be dropped, as on hardware.
- Every pixel is clipped to the drawing area (E3h and E4h, both corners inclusive).

### Triangles

- The vertices are sorted by y and the triangle is split at the middle vertex into a top and a
  bottom part.
- The left and right edges are stepped one line at a time in fixed point. A line's span covers the
  pixels from its left edge up to, but not including, its right edge, and the bottom line is left
  out: the hardware's rule, so a shared edge is drawn exactly once.
- Colour (8 bits per channel) and texture coordinates (8 bits each) come from gradients computed
  once per triangle: a pixel's value is vertex 0's plus the gradients times its distance from
  vertex 0, at the hardware's fixed-point precision. The precision is pinned down by the ps1-tests
  `triangle`, `quad` and `uv-interpolation` references; the code writes down the formula and names
  the test that decides each part of it.
- A quad is the triangles 0-1-2 and 1-2-3.
- A textured polygon's CLUT comes from its first texture word and its texture page from its second,
  which also sets E1h's page, depth and blend-mode bits (and so GPUSTAT's).

### Lines and polylines

- Lines step from one end point to the other the way the hardware does, with Gouraud colour along
  the line, and are dithered when dithering is on.
- A line wider than 1023 or taller than 511 pixels is not drawn.
- Lines are never textured.

### Rectangles and sprites

- Sizes 1×1, 8×8, 16×16 or variable, at the vertex plus the drawing offset.
- Texture coordinates step by one per pixel, backwards when E1h's flip bits (12 and 13) are set.
  The texture page and depth come from E1h.
- Rectangles are never dithered.

### Fill (02h)

It ignores the drawing area and the mask bits. x is rounded down to a multiple of 16 and the width
up to one, with VRAM wrapping; the colour is cut to 15 bits without dither.

### VRAM copy (80h)

Pixel by pixel, with the mask check and set, in the order that gives the results ps1-tests'
`vram-to-vram-overlap` shows for overlapping areas.

### The pixel path

`pixel.rs` has one function every primitive uses. For each pixel, in order:

1. **Texture window** (E2h): `u = (u & !(mask_x * 8)) | ((offset_x & mask_x) * 8)`, and the same
   for v.
2. **Texel fetch**: 4-bit and 8-bit texels through the CLUT, or 15-bit direct, wrapping within
   VRAM. Texel `0000h` is transparent: the pixel isn't drawn.
3. **Modulation**: each channel becomes `texel * colour >> 4` (8 bits; 80h is "as is"), unless the
   command asks for the raw texture, then clamped to 0..255.
4. **Dither**, when E1h bit 9 is set and the primitive is Gouraud-shaded or texture-modulated (not
   a raw texture): the 4×4 matrix's value (−4 to +3) for the pixel's position is added, the channel
   is clamped again and cut to 5 bits.
5. **Semi-transparency**, for semi-transparent commands only, and for textured ones only where the
   texel's bit 15 is set, on the 5-bit values (B in VRAM, F new): (B+F)/2, B+F, B−F or B+F/4 by the
   blend mode, each channel saturated to 0..31. ps1-tests' transparency reference confirms the
   order (Task 10).
6. **Mask**: with E6h bit 1 set, a pixel whose VRAM value has bit 15 set isn't drawn. The written
   bit 15 is the texel's bit 15 (0 for untextured pixels) OR E6h bit 0.
7. **Write** to VRAM.

## The debugger

### GPU panel

A section in the right column, in `web/gpu-view.js`:

- **A canvas** with two modes:
  - **VRAM**: all 1024×512 pixels, from the existing `memory(0, 1048576, "vram")`, with outlines
    for the display area, the drawing area, the current texture page and the current CLUT.
  - **Display**: what the TV shows, from the display start at the display mode's resolution, with
    24-bit mode decoded.
- Hovering shows the pixel's coordinates, its raw value and its mask bit.
- Selecting a GP0 event on the timeline outlines that primitive on the canvas: its vertices after
  the offset, its texture page and its CLUT.
- The panel can be enlarged into a large view.

### FIFO view

Under the canvas, the FIFO at the cursor, oldest word first, grouped by command:

- Every word shows its hex value and its role, decoded by the same tables the GPU parses with:
  `28 Flat quad`, `colour 0000FF`, `vertex 1 (16,0)`, `texcoord (8,8) + CLUT (0,480)`,
  `texcoord (16,8) + page (640,0) 4-bit`.
- A command still collecting words says how many it waits for ("needs 3 more words").
- Above the list:
  - **Drawing**: the command being drawn and its busy cycles left
  - **Upload**: a CPU-to-VRAM transfer's progress ("CPU to VRAM (320,0) 64×64: 1,024 of 4,096
    halfwords")
  - **Download**: a VRAM-to-CPU transfer's progress
- The header shows the depth ("FIFO 11/16") and turns red when the FIFO is full.

### Timeline

- **GPU lane**: each command is a run from when it starts to the end of its busy time, labelled with
  its `describe()` text; an upload is one run; lost writes are flagged points.
- **GPU FIFO lane** (new, `Lane::GpuFifo`): the FIFO's depth over time as runs ("FIFO 11/16"),
  showing where DMA or the CPU fills it and where the GPU drains it.

### State JSON

`state()` gains a `gpu` object:

- E1h–E6h decoded: texture page and depth, blend mode, dither, flips, texture window, drawing
  area, drawing offset, mask bits
- the display: start, horizontal and vertical ranges, mode, on or off, DMA direction
- the FIFO: its words, each with its role and the command it belongs to
- the command being drawn and its busy cycles left
- upload and download progress

### Breakpoints and search

- `gpufull` (a lost GP0 write) joins `gp0:xx` and `gp1:xx`.
- `find` already searches the GPU lane's events by text; it finds the draw runs too.

### Refresh

The panel redraws after every step and when the run stops; while running, as often as the other
panels.

## Snapshots

The GPU saves its FIFO, the busy countdown, the transfer states, E1h–E6h, the display registers and
its interrupt flag. VRAM is already paged, so drawing only dirties the pages it touches.
`tests/psx_snapshots.rs` gets cases that seek into the middle of a busy command and of an upload.

## Testing

1. **Hardware references (ps1-tests).**
   - `tools/vm/import-gpu-tests.py` fetches `https://github.com/JaCzekanski/ps1-tests` at a pinned
     commit and converts each GPU test's `vram.png` into raw 15-bit data in
     `crates/necro-vm/tests/data/gpu/`, committed with the repository's MIT `LICENSE` and a README
     naming the source and commit. As for the GTE, the repository doesn't say how the images were
     made; MAME (2.) cross-checks them.
   - `crates/necro-vm/tests/gpu_hardware.rs` rebuilds each test's GP0 and GP1 command stream in
     Rust, rewritten from its `main.c` with a comment citing it, feeds it to the `Gpu` with no CPU,
     and compares VRAM with the reference on the 5-bit channels (a PNG has no mask bit). A failure
     lists the first differing pixels and writes a diff PNG under `target/`.
   - In: `triangle`, `quad`, `lines`, `rectangles`, `transparency`, `texture-flip`,
     `texture-overflow`, `uv-interpolation`, `vram-to-vram-overlap`, `mask-bit`, `clipping`,
     `gp0-e1`.
   - Out, with the reason in the README: `clut-cache` (the cache isn't modelled); `bandwidth`,
     `benchmark` and `gpustat` (timing; they only inform the estimates); `animated-triangle`
     (display only); `version-detect` (GP1(10h) has a unit test instead).
2. **MAME.**
   - `tests/vm/psx/gpu.s` draws one case per feature: each primitive kind, every blend mode, dither
     on and off, mask set and check, the texture window, every texture depth, flips, clipping, the
     offset, and oversize primitives. It reads each region back with GP0(C0h) and GPUREAD into RAM
     and stores a pass or fail word, like the other test programs.
   - `tests/vm/psx/gpu_dma.s` sends linked lists and request-mode DMA that fill the FIFO.
   - `compare.py` compares the instructions executed and the RAM against MAME on the build box, so
     the mask bits are compared too. Where MAME is known to be inexact, `compare.py` lists the
     region and the reason, and differences there are reported, not failed; ps1-tests decides
     those cases.
   - The `polygons`, `sprites`, `scroll`, `video` and `cube` examples join the MAME comparison.
3. **Unit tests by hand,** in `gpu/`, written test-first: the coverage rule (shared edges drawn
   once), oversize rejection, clipping to the drawing area, each blend mode, the dither matrix, the
   texture window, 4-bit, 8-bit and 15-bit fetch through the CLUT, the transparent texel, mask check
   and set, fill rounding, overlapping copies, polyline terminators, GP1(10h), and the FIFO roles in
   the state JSON.
4. **Timing.** Unit tests:
   - a command keeps the GPU busy for its cost
   - GPUSTAT bits 25, 26 and 28 while busy and while full
   - linked-list DMA waits for the request and goes on
   - a CPU write to a full FIFO is lost, flagged, and stops at a `gpufull` breakpoint
   - seeking into a busy command or an upload gives the same `state_hash()` as a forward run
5. **Web.** `tools/web/run_tests.mjs` runs the `polygons` example to a breakpoint and checks
   `state().gpu` (FIFO, busy, display) and that the VRAM bytes aren't zero where the polygons are.

The examples test keeps requiring every PlayStation example to run its 2 frames with no stop.

## Documentation

The README's Debugger section and the playground stop calling the GPU a stub, and describe the GPU
panel and the FIFO view. The debugger design's "Out" list and its GPU-stub section point here.
