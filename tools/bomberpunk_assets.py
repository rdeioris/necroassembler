#!/usr/bin/env python3
"""Turns the art of Bomberpunk, Battleroom's demo, into what examples/ghoul/bomberpunk.neogeo.ghoul shows:

    python3 tools/bomberpunk_assets.py <battleroom>/demos/bomberpunk/game_assets [--preview DIR]

It writes the tiles as images of 16 colours, and `art.ghoul` with their colours and places. The files are
committed with the example: run it only to change something here. It needs Pillow and NumPy.

Everything is measured in the game's cells, of 20 pixels here and of 100 (the rooftop) or 96 (the alley) in
the paintings. A sprite's image is two tiles wide, with its pictures one below the other, so that the tiles of
one come together: top left, top right, bottom left, bottom right."""

import json
import os
import pathlib
import sys
import wave

import numpy as np
from PIL import Image, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "examples" / "ghoul" / "bomberpunk"
ART = pathlib.Path(sys.argv[1])
PREVIEW = pathlib.Path(sys.argv[sys.argv.index("--preview") + 1]) if "--preview" in sys.argv else None

WIDTH, HEIGHT = 320, 224
PLAYERS = ["cyan", "magenta", "amber", "green"]
NAMES = ["player", "viper", "tank", "nova"]

# --- the console's colours -----------------------------------------------------------------------


def to_word(rgb):
    """A colour as the palettes hold it: five bits each, and a sixth, the dark bit, that all three share."""
    best = None
    for dark in (0, 1):
        # a level is 5 bits and the dark bit's complement, 6 bits in all
        levels = [int(np.clip(round((float(c) * 63 / 255 - (1 - dark)) / 2), 0, 31)) for c in rgb]
        error = sum((v * 2 + 1 - dark - float(c) * 63 / 255) ** 2 for v, c in zip(levels, rgb))
        if best is None or error < best[0]:
            best = (error, dark, levels)
    _, dark, (r, g, b) = best
    return dark << 15 | (r & 1) << 14 | (g & 1) << 13 | (b & 1) << 12 | (r >> 1) << 8 | (g >> 1) << 4 | b >> 1


def from_word(w):
    dark = w >> 15
    levels = [(w >> 8 & 15) << 1 | w >> 14 & 1, (w >> 4 & 15) << 1 | w >> 13 & 1, (w & 15) << 1 | w >> 12 & 1]
    return [round((v * 2 + 1 - dark) * 255 / 63) for v in levels]


def group_points(points, count, turns=10):
    """k-means from points far from each other: the centres, and the number of each point's."""
    rng = np.random.default_rng(1)
    points = np.asarray(points, np.float32)
    centres = [points[0]]
    far = ((points - centres[0]) ** 2).sum(1)
    for _ in range(count - 1):
        centres.append(points[rng.choice(len(points), p=far / far.sum())] if far.sum() > 0 else points[0])
        far = np.minimum(far, ((points - centres[-1]) ** 2).sum(1))
    centres = np.array(centres)
    for _ in range(turns):
        which = ((points[:, None] - centres) ** 2).sum(-1).argmin(1)
        for i in range(count):
            if (which == i).any():
                centres[i] = points[which == i].mean(0)
    return centres, which


def palette(pixels, count=15):
    """Up to `count` colours for some pixels, as words."""
    pixels = np.asarray(pixels, float).reshape(-1, 3)
    distinct = np.unique(pixels, axis=0)
    if len(distinct) <= count:
        centres = distinct
    else:
        some = pixels[:: max(1, len(pixels) // 6000)]
        centres, _ = group_points(some, count)
    centres = sorted(centres.tolist(), key=sum)
    return [to_word(c) for c in centres]


def indices(pixels, words):
    """The number, from 1, of each pixel's nearest colour."""
    table = np.array([from_word(w) for w in words], float)
    pixels = np.asarray(pixels, float)
    return np.argmin(((pixels[..., None, :] - table) ** 2).sum(-1), axis=-1).astype(np.uint8) + 1


# --- pictures ------------------------------------------------------------------------------------


def shrink(image, size):
    """Smaller, its edges hard and its colours a little stronger, which a small picture needs."""
    a = np.asarray(image.convert("RGBA"), float)
    alpha = a[..., 3:] / 255
    flat = np.dstack([a[..., :3] * alpha, a[..., 3]])
    layers = [np.asarray(Image.fromarray(flat[..., i].astype(np.float32)).resize(size, Image.BOX if image.width > size[0] * 6 else Image.LANCZOS)) for i in range(4)]
    cover = np.clip(layers[3] / 255, 0, 1)
    rgb = np.stack(layers[:3], -1) / np.maximum(cover, 1e-3)[..., None]
    return np.clip(rgb, 0, 255), cover


def vivid(rgb, light=1.0, colour=1.0, contrast=1.0):
    grey = rgb.mean(-1, keepdims=True)
    rgb = grey + (rgb - grey) * colour
    return np.clip(((rgb / 255 - 0.5) * contrast + 0.5) * 255 * light, 0, 255)


def cell(sheet, number, columns, size):
    y, x = divmod(number, columns)
    return sheet.crop((x * size, y * size, (x + 1) * size, (y + 1) * size))


def save(name, pixels, colours):
    """An image of 16 colours; the program has the real ones, as a tile's palette is chosen on the screen."""
    im = Image.fromarray(pixels.astype(np.uint8), "P")
    table = [90, 90, 110] + [v for w in colours for v in from_word(w)]
    im.putpalette((table + [0] * 48)[:48])
    im.save(OUT / name, bits=4, optimize=True)


art = []  # the lines of art.ghoul
place = 0  # the next free byte of the C ROM


def crom(name, file, tiles, comment):
    art.append(f"const {name}: [u8; {tiles * 128}] in crom = asm {{ .tiles \"{file}\" }}{' ' * max(1, 12 - len(file))}// {comment}")


def words(name, values, comment=""):
    values = list(values)
    if comment:
        art.append(f"// {comment}")
    art.append(f"const {name}: [u16; {len(values)}] = [")
    for i in range(0, len(values), 12):
        art.append("    " + ", ".join(f"0x{v:04X}" for v in values[i : i + 12]) + ",")
    art.append("]")


def padded(colours):
    """A whole palette: colour 0 is never seen."""
    return ([0x8000] + list(colours) + [0x8000] * 15)[:16]


def frames(name, pictures, comment, colours=None, light=1.0):
    """Pictures of 32x32 in one palette. Each is (rgb, cover)."""
    rgb = np.concatenate([p[0] for p in pictures])
    cover = np.concatenate([p[1] for p in pictures])
    solid = cover >= 0.5
    colours = colours or palette(rgb[solid])
    pixels = np.where(solid, indices(rgb, colours), 0)
    save(f"{name}.png", pixels, colours)
    crom(f"{name}_tiles", f"{name}.png", len(pictures) * 4, comment)
    return colours, pixels


def painting(name, rgb, cover, most, comment):
    """A picture of any size, each tile with the palette that suits it best of up to `most`. Gives the
    palettes, and writes each tile's: its tiles are row by row."""
    h, w = rgb.shape[0] // 16, rgb.shape[1] // 16
    blocks = [(rgb[y * 16 : y * 16 + 16, x * 16 : x * 16 + 16], cover[y * 16 : y * 16 + 16, x * 16 : x * 16 + 16] >= 0.5) for y in range(h) for x in range(w)]
    # tiles of like colours share a palette: a tile is described by its colours from dark to light
    def features(block, solid):
        p = block[solid]
        if len(p) == 0:
            return np.zeros(24)
        p = p[np.argsort(p.sum(1))]
        return np.concatenate([part.mean(0) for part in np.array_split(p, 8) if len(part)] + [p[-1]] * max(0, 8 - len(p)))[:24]
    described = np.array([features(*b) for b in blocks])
    count = min(most, len(blocks))
    _, group = group_points(described, count)
    colours = []
    for _ in range(3):
        colours = []
        for g in range(count):
            p = [b[s] for (b, s), k in zip(blocks, group) if k == g and s.any()]
            colours.append(palette(np.concatenate(p)) if p else [0x8000])
        # each tile then moves to the palette that draws it best
        tables = [np.array([from_word(c) for c in t], float) for t in colours]
        for i, (b, s) in enumerate(blocks):
            if s.any():
                errors = [((b[s][:, None] - t) ** 2).sum(-1).min(1).sum() for t in tables]
                group[i] = int(np.argmin(errors))
    used = sorted(set(group.tolist()))
    colours, group = [colours[g] for g in used], [used.index(g) for g in group]
    pixels = np.zeros((h * 16, w * 16), np.uint8)
    for i, (b, s) in enumerate(blocks):
        y, x = divmod(i, w)
        pixels[y * 16 : y * 16 + 16, x * 16 : x * 16 + 16] = np.where(s, indices(b, colours[group[i]]), 0)
    grey = [to_word([17 * i] * 3) for i in range(1, 16)]
    save(f"{name}.png", pixels, grey)
    crom(f"{name}_tiles", f"{name}.png", w * h, comment)
    if PREVIEW:
        table = np.array([[from_word(w) for w in padded(c)] for c in colours], np.uint8)
        which = np.kron(np.array(group).reshape(h, w), np.ones((16, 16), int))
        Image.fromarray(table[which, pixels]).save(PREVIEW / f"{name}.png")
    return colours, group


def bytes_(name, values, comment):
    art.append(f"// {comment}")
    art.append(f"const {name}: [u8; {len(values)}] = [")
    for i in range(0, len(values), 20):
        art.append("    " + ", ".join(str(v) for v in values[i : i + 20]) + ",")
    art.append("]")


def preview(name, pixels, colours, across=12):
    if not PREVIEW:
        return
    table = np.array([from_word(w) for w in padded(colours)], np.uint8)
    table[0] = (34, 36, 60)
    shown = [table[pixels[y : y + 32]] for y in range(0, len(pixels), 32)]
    shown += [np.zeros_like(shown[0])] * (-len(shown) % across)
    rows = [np.concatenate(shown[i : i + across], 1) for i in range(0, len(shown), across)]
    im = Image.fromarray(np.concatenate(rows))
    im.resize((im.width * 3, im.height * 3), 0).save(PREVIEW / f"{name}.png")


# --- the characters ------------------------------------------------------------------------------

PLAYER = 38  # a sheet's cell here, and the 32x32 of it that are kept
PLAYER_X, PLAYER_Y = 3, 6
# twelve of the 24 pictures of each walk, then the poses, then how they stand: down, up, left, right
PICTURES = [f for d in range(4) for f in range(d * 24, d * 24 + 24, 2)] + [96, 97, 98, 99] + list(range(100, 116))


def player(number):
    sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
    pictures = []
    for f in PICTURES:
        rgb, cover = shrink(cell(sheet, f, 12, 192), (PLAYER, PLAYER))
        keep = (slice(PLAYER_Y, PLAYER_Y + 32), slice(PLAYER_X, PLAYER_X + 32))
        pictures.append((vivid(rgb, 1.25, 1.15, 1.1)[keep], cover[keep]))
    for rgb, cover in pictures[:51] + pictures[52:]:
        # a shadow at the feet
        y, x = np.mgrid[0:32, 0:32]
        under = (((x - 15.5) / 10) ** 2 + ((y - 29) / 2.6) ** 2 <= 1) & (cover < 0.5)
        rgb[under], cover[under] = 6, 1
    colours, pixels = frames(f"p{number}", pictures, f"{NAMES[number - 1]}: 48 steps, 4 poses, 16 standing")
    preview(f"p{number}", pixels, colours)
    return colours, pixels


# --- bombs and fire --------------------------------------------------------------------------------


def effects(number):
    """Four bombs, then the fire's four moments of: its centre, across, up and down, and its ends up, down, left, right."""
    sheet = Image.open(ART / "fx" / f"p{number}.png").convert("RGBA")
    size = 32
    def picture(f, turn=0, flip=False, dy=0):
        im = cell(sheet, f, 4, 256)
        if flip:
            im = im.transpose(Image.FLIP_LEFT_RIGHT)
        if turn:
            im = im.rotate(turn)
        rgb, cover = shrink(im, (size, size))
        # faint sparks count too
        return vivid(rgb, 1.05, 1.1, 1.0), np.clip(cover * (1.0 if f < 4 else 1.35), 0, 1)
    pictures = [picture(f) for f in range(4)]
    for first, turn, flip in ((4, 0, False), (8, 0, False), (8, 90, False), (12, 90, False), (12, 270, False), (12, 0, True), (12, 0, False)):
        pictures += [picture(first + k, turn, flip) for k in range(4)]
    colours, pixels = frames(f"fx{number}", pictures, f"{NAMES[number - 1]}'s bombs and fire")
    preview(f"fx{number}", pixels, colours, 8)
    return colours


# --- blocks and power-ups --------------------------------------------------------------------------

BLOCK = 29  # a sheet's cell of 528 source pixels, a little over its own scale


def blocks(name):
    """Five solid blocks, a palette each; then the one that breaks: whole, cracked, bursting, debris."""
    sheet = Image.open(ART / "tiles" / f"{name}.png").convert("RGBA")
    pictures = []
    for f in (5, 6, 7, 8, 9, 10, 11, 12, 13):
        rgb, cover = shrink(cell(sheet, f, 5, 216), (BLOCK, BLOCK))
        big, over = np.zeros((32, 32, 3)), np.zeros((32, 32))
        # the base of each, at 503 of 528, goes to line 29
        y, x = 29 - round(503 / 528 * BLOCK), (32 - BLOCK) // 2
        big[y : y + BLOCK, x : x + BLOCK], over[y : y + BLOCK, x : x + BLOCK] = vivid(rgb, 1.45, 1.1, 1.05), cover
        pictures.append((big, over))
    sets = [[p] for p in pictures[:5]] + [pictures[5:]]
    colours, parts = [], []
    for s in sets:
        colours.append(palette(np.concatenate([p[0][p[1] >= 0.5] for p in s])))
        parts += [np.where(p[1] >= 0.5, indices(p[0], colours[-1]), 0) for p in s]
    pixels = np.concatenate(parts)
    save(f"{name}_blocks.png", pixels, colours[-1])
    crom(f"{name}_block_tiles", f"{name}_blocks.png", 36, "five solid blocks, then the one that breaks in its four moments")
    if PREVIEW:
        table = [np.array([from_word(w) for w in padded(c)], np.uint8) for c in colours]
        im = Image.fromarray(np.concatenate([table[min(i, 5)][p] for i, p in enumerate(parts)], 1))
        im.resize((im.width * 3, im.height * 3), 0).save(PREVIEW / f"{name}_blocks.png")
    return colours


def powerups():
    """The demo has no art for them: cards with the bomb, the fire and, for speed, two arrows."""
    fx = Image.open(ART / "fx" / "p1.png").convert("RGBA")
    amber = Image.open(ART / "fx" / "p3.png").convert("RGBA")
    pictures = []
    for kind, edge in enumerate([(90, 220, 255), (255, 170, 50), (150, 255, 90)]):
        scale = 8
        im = Image.new("RGBA", (32 * scale, 32 * scale), (0, 0, 0, 0))
        d = ImageDraw.Draw(im)
        d.rounded_rectangle([7 * scale, 8 * scale, 25 * scale - 1, 26 * scale - 1], 3 * scale, fill=(10, 10, 24, 255))
        d.rounded_rectangle([7 * scale, 7 * scale, 25 * scale - 1, 25 * scale - 1], 3 * scale, fill=(30, 30, 66, 255), outline=edge + (255,), width=int(1.5 * scale))
        if kind < 2:
            icon = cell(fx, 0, 4, 256) if kind == 0 else cell(amber, 5, 4, 256)
            size = (22 if kind == 0 else 18) * scale
            icon = icon.crop(icon.getbbox()).resize((size * 3 // 5, size * 3 // 5), Image.LANCZOS)
            im.alpha_composite(icon, (16 * scale - icon.width // 2, 16 * scale - icon.height // 2))
        else:
            for x in (11, 15):
                d.line([(x * scale, 11 * scale), ((x + 5) * scale, 16 * scale), (x * scale, 21 * scale)], fill=(200, 255, 120, 255), width=int(2.4 * scale), joint="curve")
        pictures.append(shrink(im, (32, 32)))
    colours, pixels = frames("powerups", pictures, "a bomb more, a longer fire, speed")
    preview("powerups", pixels, colours, 3)
    return colours


# --- the paintings ---------------------------------------------------------------------------------


def arena(name, origin, size, at, grid, most):
    """The part of a background around its grid: `at` is where the grid's corner goes on the screen."""
    im = Image.open(ART / "backgrounds" / f"{name}.jpg").convert("RGBA")
    scale = size / 20
    left, top = origin[0] - at[0] * scale, origin[1] - at[1] * scale
    im = im.resize((WIDTH, HEIGHT), Image.LANCZOS, (left, top, left + WIDTH * scale, top + HEIGHT * scale))
    rgb = vivid(np.asarray(im, float)[..., :3], 1.1, 1.1, 1.05)
    # the floor's cells show a little, as the game is about them
    for row in range(grid[1]):
        for column in range(grid[0]):
            y, x = at[1] + row * 20, at[0] + column * 20
            part = rgb[y : y + 20, x : x + 20]
            part[:] = np.clip(part * (1.16 if (row + column) % 2 else 0.9) + (4 if (row + column) % 2 else 0), 0, 255)
    return painting(name, rgb, np.ones((HEIGHT, WIDTH)), most, f"the {name}, {WIDTH}x{HEIGHT}")


def portrait(number, frame, name, most):
    """A character at the size it was drawn, 80x112."""
    sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
    im = cell(sheet, frame, 12, 192)
    box = im.getchannel("A").point(lambda v: 255 * (v > 100)).getbbox()
    scale = min(78 / (box[2] - box[0]), 110 / (box[3] - box[1]), 0.8)
    im = im.crop(box)
    im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
    big = Image.new("RGBA", (80, 112), (0, 0, 0, 0))
    big.alpha_composite(im, ((80 - im.width) // 2, 111 - im.height))
    a = np.asarray(big, float)
    return painting(name, vivid(a[..., :3], 1.08, 1.1, 1.05), a[..., 3] / 255, most, f"{NAMES[number - 1]}, 80x112")


# --- text -------------------------------------------------------------------------------------------

GLYPHS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!?.,:-+/%\u00d7"


def glyph(font, metrics, c):
    g = metrics["glyphs"][c]
    return font.crop((g["x"], g["y"], g["x"] + g["w"], g["y"] + g["h"]))


def logo_picture():
    font = Image.open(ART / "font.png").convert("RGBA")
    metrics = json.loads((ART / "font.json").read_text(encoding="utf-8"))
    letters = [glyph(font, metrics, c) for c in "BOMBERPUNK"]
    width = sum(l.width for l in letters) - 14 * 9
    im = Image.new("RGBA", (width + 20, 184), (0, 0, 0, 0))
    x = 10
    for l in letters:
        im.alpha_composite(l, (x, 0))
        x += l.width - 14
    im = im.crop(im.getbbox()).resize((282, 44), Image.LANCZOS)
    a = np.asarray(im, float)
    # from cyan to magenta, as the two sides of the city, and lighter at the top
    t = np.linspace(0, 1, 282)[None, :, None]
    tint = np.array([70, 235, 255]) * (1 - t) + np.array([255, 70, 210]) * t
    down = np.linspace(1.15, 0.8, 44)[:, None, None]
    light = a[..., :3].mean(-1, keepdims=True) / 255
    rgb = np.clip(tint * light * down + 90 * np.clip(light - 0.8, 0, 1) * 2, 0, 255)
    big, cover = np.zeros((64, 288, 3)), np.zeros((64, 288))
    # a glow of each side's colour around the letters
    glow = a[..., 3] / 255
    big[10:54, 3:285], cover[10:54, 3:285] = rgb, glow
    edge = cover >= 0.5
    near = np.zeros_like(edge)
    for dy in range(-2, 3):
        for dx in range(-2, 3):
            if dy * dy + dx * dx <= 5:
                near |= np.roll(edge, (dy, dx), (0, 1))
    ring = near & ~edge
    tint = np.broadcast_to(np.concatenate([np.zeros((1, 3, 3)) + tint[:, :1], tint, np.zeros((1, 3, 3)) + tint[:, -1:]], 1), (64, 288, 3))
    big[ring], cover[ring] = tint[ring] * 0.42, 1
    return big, cover


def logo():
    return painting("logo", *logo_picture(), 24, "the title, 288x64")


def fix(player_colours, player_pixels):
    """The tiles of the layer of text: the assembler's own font, where a character's tile is its code, then
    the demo's font at 16x16, four tiles each, and the four heads."""
    font = Image.open(ART / "font.png").convert("RGBA")
    metrics = json.loads((ART / "font.json").read_text(encoding="utf-8"))
    rows = np.zeros((8 * 16 + 16 * 4, 256), np.uint8)
    own = (ROOT / "crates" / "necroassembler" / "src" / "platform" / "neogeo_font.bin").read_bytes()
    for tile in range(len(own) // 32):
        for y in range(8):
            for pair, x in ((0, 4), (1, 6), (2, 0), (3, 2)):
                b = own[tile * 32 + pair * 8 + y]
                rows[tile // 32 * 8 + y, tile % 32 * 8 + x : tile % 32 * 8 + x + 2] = b & 15, b >> 4
    # letters in eight greys, 2 to 9: each palette gives them a colour
    for i, c in enumerate(GLYPHS):
        g = glyph(font, metrics, c)
        g = g.crop((0, 8, g.width, 176))
        w = min(16, max(6, round(g.width * 16 / 168 * 0.98)))
        rgb, cover = shrink(g, (w, 16))
        light = vivid(rgb, 1.15, 1, 1.25).mean(-1)
        shown = np.where(cover >= 0.45, 2 + np.clip(light / 255 * 7.99, 0, 7).astype(np.uint8), 0)
        y, x = 128 + i // 16 * 16, i % 16 * 16
        rows[y : y + 16, x + (16 - w) // 2 : x + (16 - w) // 2 + w] = shown
    for n in range(4):
        # the head of the picture of each standing still, in the character's own colours
        whole = player_pixels[n][52 * 32 : 53 * 32]
        top = np.nonzero(whole.any(1))[0][0]
        y = 128 + 47 // 16 * 16
        x = (47 % 16 + n) * 16
        if x >= 256:
            y, x = y + 16, x - 256
        rows[y : y + 16, x : x + 16] = whole[top : top + 16, 8:24]
    tints = [(255, 255, 255), (80, 225, 255), (255, 90, 200), (255, 180, 50), (150, 255, 80), (120, 130, 170)]
    text = []
    for t in tints:
        t = np.array(t, float)
        levels = [t * 0.10, t * 0.22, t * 0.38, t * 0.55, t * 0.72, t * 0.88, t, t + (255 - t) * 0.6]
        text.append(padded([to_word(t)] + [to_word(v) for v in levels]))
    save("text.png", rows, text[0][1:])
    art.append("")
    art.append(f"const text_tiles: [u8; {rows.size // 2}] in srom = asm {{ .tiles \"text.png\" }}")
    text += [padded(d) for d in player_colours] + [padded([to_word([12 * i] * 3) for i in range(1, 16)])]
    words("text_colours", sum(text, []), "White, then the four players' colours, then grey (colour 1 is the small font's); then the heads' four, and grey for who is out")


# --- sounds: made here, as the demo has none --------------------------------------------------------

RATE = 18519  # ADPCM-A's only one: 8 MHz / 432


def sounds():
    rng = np.random.default_rng(1990)

    def time(seconds):
        """Whole blocks of 256 bytes, of two samples each."""
        return np.arange(int(np.ceil(seconds * RATE / 512)) * 512) / RATE

    def sweep(t, start, end, fall):
        return np.sin(2 * np.pi * np.cumsum(end + (start - end) * np.exp(-t / fall)) / RATE)

    def low(x, width):
        return np.convolve(x, np.ones(width) / width, "same")

    def noise(t):
        return rng.uniform(-1, 1, len(t))

    out = {}
    t = time(0.2)
    out["kick"] = sweep(t, 210, 46, 0.022) * np.exp(-t / 0.07)
    t = time(0.18)
    out["snare"] = 0.6 * noise(t) * np.exp(-t / 0.05) + 0.4 * sweep(t, 260, 180, 0.02) * np.exp(-t / 0.04)
    t = time(0.06)
    out["hat"] = 0.5 * np.diff(noise(t), append=0) * np.exp(-t / 0.014)
    t = time(1.0)
    rumble = low(noise(t), 24) * 4.5 * np.exp(-t / 0.28) + low(noise(t), 5) * 1.5 * np.exp(-t / 0.07)
    out["boom"] = np.tanh(1.6 * (rumble + 0.9 * sweep(t, 150, 34, 0.09) * np.exp(-t / 0.25)))
    t = time(0.12)
    out["place"] = 0.8 * sweep(t, 620, 210, 0.02) * np.exp(-t / 0.035) + 0.3 * noise(t) * np.exp(-t / 0.006)
    t = time(0.4)
    notes = [659, 880, 1319]
    out["pickup"] = sum(0.5 * np.where(t >= k * 0.06, np.sign(np.sin(2 * np.pi * f * t)) * np.exp(-(t - k * 0.06).clip(0) / 0.07), 0) for k, f in enumerate(notes))
    t = time(0.7)
    buzz = np.sign(sweep(t, 900, 60, 0.18))
    out["death"] = (0.5 * buzz + 0.35 * low(noise(t), 3)) * np.exp(-t / 0.22)
    t = time(0.25)
    out["thud"] = np.tanh(2 * (sweep(t, 120, 40, 0.03) * np.exp(-t / 0.08) + 0.5 * low(noise(t), 8) * np.exp(-t / 0.04)))
    art.append("")
    for name, x in out.items():
        pcm = (np.clip(x, -1, 1) * 30000).astype("<i2").tobytes()
        with wave.open(str(OUT / f"{name}.wav"), "wb") as f:
            f.setnchannels(1)
            f.setsampwidth(2)
            f.setframerate(RATE)
            f.writeframes(pcm)
        art.append(f"const {name}_sample: [u8; {len(x) // 2}] in vrom = asm {{ .adpcm_a \"{name}.wav\" }}")
    sizes = "".join(f"{name.upper()}_SIZE\tequ\t{len(x) // 2}\n" for name, x in out.items())
    (OUT / "samples.inc").write_text("; The samples' bytes. Made by tools/bomberpunk_assets.py.\n" + sizes, newline="\n")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    art.append("// Bomberpunk's pictures. Made by tools/bomberpunk_assets.py from the art of Battleroom's demo: don't edit.")
    art.append("")
    art.append("const empty: [u8; 128] in crom = asm { .fill 128 }      // tile 0 shows nothing")
    done = [player(n) for n in range(1, 5)]
    fx = [effects(n) for n in range(1, 5)]
    tiles = {name: blocks(name) for name in ("rooftop", "alley")}
    cards = powerups()
    views = {
        "rooftop": arena("rooftop", (548, 300), 100, (30, 52), (13, 7), 90),
        "alley": arena("alley", (778, 390), 96, (70, 52), (9, 7), 90),
    }
    title = logo()
    people = []
    for n in range(1, 5):
        people.append(portrait(n, 97, f"big{n}", 6))
        people.append(portrait(n, 98, f"win{n}", 6))
    fix([d[0] for d in done], [d[1] for d in done])
    sounds()
    art.append("")
    words("player_colours", sum([padded(d[0]) for d in done], []), "A palette each")
    words("fx_colours", sum([padded(c) for c in fx], []))
    words("powerup_colours", padded(cards))
    for name in views:
        words(f"{name}_block_colours", sum([padded(c) for c in tiles[name]], []), "A palette for each solid block, and one for the block that breaks")
    for name, (colours, group) in views.items():
        words(f"{name}_colours", sum([padded(c) for c in colours], []), f"{len(colours)} palettes")
        bytes_(f"{name}_palettes", group, "The palette of each tile, row by row")
    words("logo_colours", sum([padded(c) for c in title[0]], []), f"{len(title[0])} palettes")
    bytes_("logo_palettes", title[1], "As above")
    # all the same length, so that one number finds any of them
    most = max(len(c) for c, _ in people)
    words("people_colours", sum([sum([padded(c) for c in (colours + [[0x8000]] * most)[:most]], []) for colours, _ in people], []), f"{most} palettes for each picture: standing and cheering, player by player")
    bytes_("people_palettes", sum([g for _, g in people], []), "35 tiles each")
    art.append(f"const PEOPLE_COLOURS: u16 = {most}")
    art.append(f"const ROOFTOP_COLOURS: u16 = {len(views['rooftop'][0])}")
    art.append(f"const ALLEY_COLOURS: u16 = {len(views['alley'][0])}")
    art.append(f"const LOGO_COLOURS: u16 = {len(title[0])}")
    (OUT / "art.ghoul").write_text("\n".join(art) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {OUT}: {sum(f.stat().st_size for f in OUT.iterdir()) // 1024} KB")


if __name__ == "__main__":
    main()
