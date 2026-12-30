#!/usr/bin/env python3
"""Draws the pictures and makes the samples of examples/neogeo: python3 tools/neogeo_assets.py

The files are committed with the examples; run it after changing something here. Nothing in them comes from
a game or a system ROM."""

import math
import os
import random
import struct

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "examples", "neogeo")


def bmp(name, width, height, pixel, palette):
    """A 4-bit BMP of pixel(x, y), 0-15; `palette` is for looking at it, the program has its own colours."""
    rows = []
    for y in reversed(range(height)):
        row = [pixel(x, y) for x in range(width)]
        packed = bytes(a << 4 | b for a, b in zip(row[::2], row[1::2]))
        rows.append(packed + bytes(-len(packed) % 4))
    colours = b"".join(bytes((b, g, r, 0)) for r, g, b in (palette + [(0, 0, 0)] * 16)[:16])
    data = b"".join(rows)
    head = struct.pack("<IiiHHIIiiII", 40, width, height, 1, 4, 0, len(data), 2835, 2835, 16, 16)
    with open(os.path.join(OUT, name), "wb") as f:
        f.write(b"BM" + struct.pack("<IHHI", 14 + 40 + 64 + len(data), 0, 0, 14 + 40 + 64) + head + colours + data)


def wav(name, rate, samples):
    """A 16-bit mono WAV file of samples from -1 to 1."""
    pcm = b"".join(struct.pack("<h", int(max(-1, min(1, s)) * 32000)) for s in samples)
    with open(os.path.join(OUT, name), "wb") as f:
        f.write(b"RIFF" + struct.pack("<I", 36 + len(pcm)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16)
                + b"data" + struct.pack("<I", len(pcm)) + pcm)


def ball(x, y):
    """A 32x32 ball lit from the top left: 1 the brightest to 7, 8 its rim."""
    dx, dy = x - 15.5, y - 15.5
    r = math.hypot(dx, dy)
    if r > 15.8:
        return 0
    if r > 14.6:
        return 8
    light = math.hypot(x - 10, y - 9)
    return min(7, 1 + int(light / 3.6))


def scenery(x, y):
    """Sixteen tiles in a row: 0 empty, 1 grass, 2 earth, 3 earth with stones, 4 a slope up, 5 a slope down,
    6 a hill's inside, 7 bricks, 8 and 9 a cloud, 10 a tree's top, 11 its trunk, 12 snow going up, 13 going down."""
    tile, x = x // 16, x % 16
    speck = (x * 7 + y * 13 + x * y) % 11 == 0
    if tile == 1:
        edge = 2 + (x * 5 % 7) // 3
        return 1 if y < 2 else 2 if y < edge + 3 else 4 if speck else 3
    if tile == 2:
        return 4 if speck else 3
    if tile == 3:
        return 5 if math.hypot(x - 5, y - 6) < 3.2 or math.hypot(x - 12, y - 11) < 2.4 else 4 if speck else 3
    if tile in (4, 12):
        return 0 if y < 15 - x else 6 if tile == 12 and y < 24 - x else 7 if y < 17 - x else 8
    if tile in (5, 13):
        return 0 if y < x else 6 if tile == 13 and y < x + 9 else 9 if y < x + 2 else 8
    if tile == 6:
        return 9 if speck else 8
    if tile == 7:
        return 11 if y % 8 == 7 or (x + (y // 8) * 8) % 16 == 15 else 10
    if tile in (8, 9):
        cx = x if tile == 8 else x + 16
        inside = any(math.hypot(cx - a, y - b) < r for a, b, r in ((9, 10, 5.5), (16, 7, 6.5), (23, 10, 5.5)))
        return (6 if y < 10 else 12) if inside else 0
    if tile == 10:
        r = math.hypot(x - 7.5, y - 8)
        return 0 if r > 7.6 else 13 if (x * 3 + y * 5) % 7 < 2 or r > 6.6 else 2 if x + y < 13 else 1
    if tile == 11:
        return 14 if x in (6, 7) else 15 if x in (8, 9) else 0
    return 0


def badge(x, y):
    """A 64x64 badge: a ring, a disc of rays and an N."""
    dx, dy = x - 31.5, y - 31.5
    r = math.hypot(dx, dy)
    if r > 31.8:
        return 0
    if r > 27:
        return 1 + min(5, int((dx + dy) / 11 + 3))
    if 14 <= x < 50 and 16 <= y < 48:
        slant = 14 + (y - 16) * 26 / 31
        if x < 23 or x >= 41 or slant <= x < slant + 10:
            return 7
        if x < 25 or slant <= x < slant + 12:
            return 8
    return 9 + int((math.atan2(dy, dx) + math.pi) / (2 * math.pi) * 24) % 2


def decay(i, rate, seconds):
    return math.exp(-i / rate / seconds)


def samples():
    rng = random.Random(1990)
    a = 18519  # ADPCM-A's only rate: 8 MHz / 432
    phase = 0
    kick = []
    for i in range(int(a * 0.18)):
        phase += (45 + 140 * decay(i, a, 0.025)) / a
        kick.append(0.95 * math.sin(2 * math.pi * phase) * decay(i, a, 0.07))
    snare = [(0.6 * rng.uniform(-1, 1) * decay(i, a, 0.05) + 0.35 * math.sin(2 * math.pi * 185 * i / a) * decay(i, a, 0.035))
             for i in range(int(a * 0.16))]
    hat, last = [], 0.0
    for i in range(int(a * 0.06)):
        noise = rng.uniform(-1, 1)
        hat.append(0.4 * (noise - last) * decay(i, a, 0.014))
        last = noise
    wav("kick.wav", a, kick)
    wav("snare.wav", a, snare)
    wav("hat.wav", a, hat)
    b = 22050  # ADPCM-B plays at any rate up to 55.5 kHz: this is A3's, the program changes it for the others
    wav("pluck.wav", b, [0.8 * decay(i, b, 0.12) * sum(math.sin(2 * math.pi * 220 * h * i / b) / h * decay(i, b, 0.25 / h) for h in range(1, 9)) / 1.6
                         for i in range(int(b * 0.5))])


if __name__ == "__main__":
    bmp("ball.bmp", 32, 32, ball, [(0, 0, 0)] + [(255 - 24 * i, 200 - 28 * i, 80 - 11 * i) for i in range(7)] + [(60, 0, 0)])
    bmp("scenery.bmp", 256, 16, scenery, [(120, 180, 255), (120, 220, 60), (40, 150, 40), (130, 80, 40), (90, 50, 20), (160, 150, 140),
                                          (255, 255, 255), (150, 160, 200), (100, 110, 160), (80, 90, 140), (200, 90, 60), (230, 210, 190),
                                          (210, 220, 240), (20, 90, 30), (120, 70, 30), (80, 40, 10)])
    bmp("badge.bmp", 64, 64, badge, [(0, 0, 0)] + [(255 - 30 * i, 220 - 30 * i, 90 - 12 * i) for i in range(6)]
        + [(255, 255, 255), (40, 40, 80), (40, 60, 180), (60, 90, 220)])
    samples()
