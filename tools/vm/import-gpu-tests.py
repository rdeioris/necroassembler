#!/usr/bin/env python3
"""Imports the reference VRAM images of JaCzekanski's ps1-tests GPU tests (MIT licence) into
crates/necro-vm/tests/data/gpu as run-length encoded 15-bit VRAM (count, value pairs, u16 little
endian), and the licence next to them. Standard library only: the PNGs are decoded here.

    python3 tools/vm/import-gpu-tests.py
"""

import os, struct, urllib.request, zlib

COMMIT = "f727802fead11f1daa7549285548392ef87749cb"
TESTS = ["triangle", "quad", "lines", "rectangles", "transparency", "texture-overflow",
         "uv-interpolation", "vram-to-vram-overlap", "clipping"]
TIMS = [("texture-overflow", "lena.tim"), ("texture-overflow", "cube.tim")]
RAW = f"https://raw.githubusercontent.com/JaCzekanski/ps1-tests/{COMMIT}/"
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "crates", "necro-vm", "tests", "data", "gpu")


def fetch(path):
    with urllib.request.urlopen(RAW + path) as r:
        return r.read()


def png_rgb(data):
    """8-bit RGB, RGBA, or palette of 1, 2, 4 or 8 bits, non-interlaced: rows of (r, g, b)."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat, w, pal = 8, b"", 0, []
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            w, h, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
            assert (depth == 8 and colour in (2, 3, 6) or depth in (1, 2, 4, 8) and colour == 3) and interlace == 0, (depth, colour, interlace)
            bpp = {2: 3, 3: 1, 6: 4}[colour]
            stride = (w * depth + 7) // 8 if colour == 3 else w * bpp
        elif kind == b"PLTE":
            pal = [tuple(body[i:i + 3]) for i in range(0, n, 3)]
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    raw, rows, prev = zlib.decompress(idat), [], bytearray(stride)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        assert f <= 4, f
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b, c = prev[i], prev[i - bpp] if i >= bpp else 0
            if f == 1: line[i] = (line[i] + a) & 255
            elif f == 2: line[i] = (line[i] + b) & 255
            elif f == 3: line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        if colour == 3:
            idx = [(line[x * depth // 8] >> (8 - depth - (x * depth) % 8)) & ((1 << depth) - 1) for x in range(w)]
            rows.append([pal[i] for i in idx])
        else:
            rows.append([tuple(line[x * bpp:x * bpp + 3]) for x in range(w)])
        prev = line
    return w, h, rows


def rle(w, h, rows):
    assert (w, h) == (1024, 512), (w, h)
    out, run, last = bytearray(), 0, None
    for row in rows:
        for r, g, b in row:
            v = (r >> 3) | ((g >> 3) << 5) | ((b >> 3) << 10)
            if v == last and run < 0xFFFF:
                run += 1
            else:
                if last is not None:
                    out += struct.pack("<HH", run, last)
                run, last = 1, v
    out += struct.pack("<HH", run, last)
    return bytes(out)


def main():
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, "LICENSE"), "wb") as f:
        f.write(fetch("LICENSE"))
    for t in TESTS:
        with open(os.path.join(OUT, t + ".rle"), "wb") as f:
            f.write(rle(*png_rgb(fetch(f"gpu/{t}/vram.png"))))
        print(t)
    for d, name in TIMS:  # texture images the programs upload (rectangles' lena.h is the same bytes as lena.tim)
        with open(os.path.join(OUT, name), "wb") as f:
            f.write(fetch(f"gpu/{d}/{name}"))
        print(name)


main()
