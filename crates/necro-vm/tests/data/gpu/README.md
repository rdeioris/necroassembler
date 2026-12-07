# GPU reference images

VRAM images from the GPU tests of JaCzekanski's ps1-tests,
https://github.com/JaCzekanski/ps1-tests, at commit `f727802fead11f1daa7549285548392ef87749cb`.
MIT licence, see LICENSE. The images are screenshots of VRAM taken on real hardware. The test
programs themselves are not run: `tests/gpu_hardware.rs` rebuilds their GP0 and GP1 commands.

Regenerate with `python3 tools/vm/import-gpu-tests.py` (needs network access).

## Format of the `.rle` files

A sequence of `(count: u16 LE, value: u16 LE)` pairs that expands to exactly 1024 x 512 pixels,
row by row. A value is 15-bit VRAM (R in bits 0-4, G in 5-9, B in 10-14): the PNGs are 8 bits per
channel, so each channel is cut to its top 5 bits, and bit 15 is always 0.

## Imported

triangle, quad, lines, rectangles, transparency, texture-overflow, uv-interpolation,
vram-to-vram-overlap, clipping, and the two textures the programs upload, `lena.tim` and `cube.tim`
(copied as they are from gpu/texture-overflow; gpu/rectangles' lena.h is the same image).

## Left out

- `mask-bit` and `gp0-e1`: the directories have no `vram.png` at this commit (only a `psx.log`).
- `texture-flip`: its image is noisy and encodes to 1.4 MB, more than all the others together;
  not worth the repository size for one test. It is the only hardware reference for rectangle
  flips (E1h bits 12 and 13), which the unit tests in `rect.rs` cover instead.
- `gpustat`, `bandwidth`, `benchmark`: they measure timing and have no VRAM image.
