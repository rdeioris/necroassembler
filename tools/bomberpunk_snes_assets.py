#!/usr/bin/env python3
"""Turns the art of Bomberpunk, Battleroom's demo, into what examples/ghoul/bomberpunk.snes.ghoul shows:

    python3 tools/bomberpunk_snes_assets.py <battleroom>/demos/bomberpunk/game_assets [--preview DIR]

It writes the Super Nintendo's tiles, which the program takes with `.incbin`, `art.ghoul` with their colours and
places, and the sound chip's samples, from the Neo Geo version's WAVs. Like tools/bomberpunk_assets.py, whose
functions it uses, run it only to change something here.

A cell is 16 pixels: two tiles each way, so that the blocks are tiles of a background. A block is 24 lines high,
and its first eight cover the cell behind it: the lower half of a cell is drawn for each pair of what it holds
and what is in front of it."""

import wave

import numpy as np
from PIL import Image

import bomberpunk_assets as neo
from bomberpunk_assets import ART, NAMES, PREVIEW, cell, group_points, shrink, vivid

OUT = neo.OUT / "snes"
SOURCE = neo.OUT


def to_word(rgb):
    r, g, b = (int(np.clip(round(float(c) * 31 / 255), 0, 31)) for c in rgb)
    return b << 10 | g << 5 | r


def from_word(w):
    return [round((w >> s & 31) * 255 / 31) for s in (0, 5, 10)]


neo.to_word, neo.from_word = to_word, from_word     # palette() and indices() count in these
palette, indices = neo.palette, neo.indices
art = []


def words(name, values, comment, type="u16", where=""):
    art.append(f"// {comment}")
    art.append(f"const {name}: [{type}; ]{where} = [")
    across, form = (12, "0x{:04X}") if type == "u16" else (32, "{}")
    for i in range(0, len(values), across):
        art.append("    " + ", ".join(form.format(int(v)) for v in values[i : i + across]) + ",")
    art.append("]")


def padded(colours):
    return ([0] + list(colours) + [0] * 15)[:16]


def tile(pixels, planes=4):
    out = bytearray()
    for pair in range(0, planes, 2):
        for row in pixels:
            for plane in (pair, pair + 1):
                out.append(sum((int(v) >> plane & 1) << (7 - x) for x, v in enumerate(row)))
    return bytes(out)


def tiles(pixels, planes=4):
    """Row by row."""
    h, w = pixels.shape
    return b"".join(tile(pixels[y : y + 8, x : x + 8], planes) for y in range(0, h, 8) for x in range(0, w, 8))


def data(name, content, comment):
    assert len(content) <= 0x8000, name
    (OUT / f"{name}.bin").write_bytes(content)
    art.append(f"const {name}_tiles: [u8; {len(content)}] in far = asm {{ .incbin \"{name}.bin\" }}    // {comment}")


def preview(name, rgb, scale=3):
    if PREVIEW:
        im = Image.fromarray(np.asarray(rgb, np.uint8))
        im.resize((im.width * scale, im.height * scale), 0).save(PREVIEW / f"snes-{name}.png")


def coloured(pixels, colours, back=(40, 44, 70)):
    table = np.array([from_word(w) for w in padded(colours)], np.uint8)
    table[0] = back
    return table[pixels]


# --- the sprites -----------------------------------------------------------------------------------

# the walks, twelve steps each way; a bomb dropped, a cheer and a death; three pictures of standing each way
PICTURES = [f for d in range(4) for f in range(d * 24, d * 24 + 24, 2)] + [96, 98, 99] + [100 + d * 4 + k for d in range(4) for k in range(3)]
DEAD = 50


def player(number):
    sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
    pictures = []
    for n, f in enumerate(PICTURES):
        rgb, cover = shrink(cell(sheet, f, 12, 192), (32, 32))
        rgb = vivid(rgb, 1.3, 1.2, 1.1)
        if n != DEAD:
            y, x = np.mgrid[0:32, 0:32]
            under = (((x - 15.5) / 8.5) ** 2 + ((y - 29.3) / 2.2) ** 2 <= 1) & (cover < 0.5)
            rgb[under], cover[under] = 6, 1
        pictures.append((rgb, cover))
    rgb, cover = (np.concatenate([p[i] for p in pictures]) for i in (0, 1))
    solid = cover >= 0.5
    colours = palette(rgb[solid])
    pixels = np.where(solid, indices(rgb, colours), 0)
    data(f"p{number}", tiles(pixels), f"{NAMES[number - 1]}: 48 steps, 3 poses, 12 standing, of 32x32")
    shown = coloured(pixels, colours)
    preview(f"p{number}", np.concatenate([np.concatenate(list(shown[k * 32 * 9 : (k + 1) * 32 * 9].reshape(9, 32, 32, 3)), 1) for k in range(7)]))
    return colours, pixels


def effects(number):
    """Four bombs, then four moments of: the fire's centre, across, up and down, its right end and its lower end."""
    sheet = Image.open(ART / "fx" / f"p{number}.png").convert("RGBA")

    def picture(f, turn=0):
        im = cell(sheet, f, 4, 256)
        if f < 4:
            im = im.crop(im.getbbox())
            side = max(im.size)
            square = Image.new("RGBA", (side, side), (0, 0, 0, 0))
            square.alpha_composite(im, ((side - im.width) // 2, side - im.height))
            rgb, cover = shrink(square, (16, 16))
            return vivid(rgb, 1.15, 1.1, 1.0), cover
        if turn:
            im = im.rotate(turn)
        rgb, cover = shrink(im, (26, 26))
        middle = slice(5, 21)
        return vivid(rgb, 1.1, 1.15, 1.0)[middle, middle], np.clip(cover * 1.4, 0, 1)[middle, middle]

    pictures = [picture(f) for f in range(4)]
    for first, turn in ((4, 0), (8, 0), (8, 90), (12, 0), (12, 270)):
        pictures += [picture(first + k, turn) for k in range(4)]
    rgb, cover = (np.concatenate([p[i] for p in pictures]) for i in (0, 1))
    solid = cover >= 0.5
    colours = palette(rgb[solid])
    pixels = np.where(solid, indices(rgb, colours), 0)
    # eight sprites a row, as video memory has them: 16 tiles across
    rows = pixels.reshape(24, 16, 16)
    sheet = np.concatenate([np.concatenate(list(rows[k : k + 8]), 1) for k in range(0, 24, 8)])
    preview(f"fx{number}", coloured(sheet, colours), 5)
    return colours, sheet


# --- the backgrounds -------------------------------------------------------------------------------


def painting(name, rgb, most, comment, first):
    """A picture whose tiles each take one of `most` palettes, from palette `first` on."""
    h, w = rgb.shape[0] // 8, rgb.shape[1] // 8
    blocks = rgb.reshape(h, 8, w, 8, 3).transpose(0, 2, 1, 3, 4).reshape(-1, 64, 3)
    order = np.argsort(blocks.sum(-1), 1)
    described = np.take_along_axis(blocks, order[..., None], 1).reshape(-1, 8, 8, 3).mean(2).reshape(-1, 24)
    _, group = group_points(described, most, 20)
    for _ in range(6):
        colours = [palette(blocks[group == g]) if (group == g).any() else [0] for g in range(most)]
        tables = [np.array([from_word(c) for c in t], float) for t in colours]
        errors = np.array([((blocks[:, :, None] - t) ** 2).sum(-1).min(2).sum(1) for t in tables])
        group = errors.argmin(0)
    pixels = np.zeros((h * 8, w * 8), np.uint8)
    shown = np.zeros(rgb.shape, np.uint8)
    for i, g in enumerate(group):
        y, x = divmod(i, w)
        part = (slice(y * 8, y * 8 + 8), slice(x * 8, x * 8 + 8))
        pixels[part] = indices(rgb[part], colours[g])
        shown[part] = coloured(pixels[part], colours[g])
    data(name, tiles(pixels), comment)
    words(f"{name}_colours", sum([padded(c) for c in colours], []), f"{most} palettes, from number {first}")
    words(f"{name}_palettes", [g + first for g in group], "The palette of each tile, row by row", "u8", " in far")
    preview(name, shown)
    return shown


GRID_TOP = 48       # of the first row, from the painting's top: the screen has 24 lines over it


def arena(name, corner, size, columns):
    """256x200 of a background: `corner` is its grid's, and `size` a cell's side there."""
    im = Image.open(ART / "backgrounds" / f"{name}.jpg").convert("RGBA")
    scale = size / 16
    at = (256 - columns * 16) // 2
    left, top = corner[0] - at * scale, corner[1] - GRID_TOP * scale
    im = im.resize((256, 200), Image.LANCZOS, (left, top, left + 256 * scale, top + 200 * scale))
    rgb = vivid(np.asarray(im, float)[..., :3], 1.15, 1.15, 1.05)
    for row in range(7):
        for column in range(columns):
            part = rgb[GRID_TOP + row * 16 :][:16, at + column * 16 :][:, :16]
            odd = (row + column) % 2
            part[:] = np.clip(part * (1.2 if odd else 0.88) + (5 if odd else 0), 0, 255)
    painting(name, rgb, 5, f"the {name}, 256x200", 2)


BLOCK = 23


def blocks(name, cards):
    """The tiles of the cells: see `draw_upper` and `draw_lower` in video.ghoul for their order."""
    sheet = Image.open(ART / "tiles" / f"{name}.png").convert("RGBA")
    pictures = []
    for f in (5, 6, 7, 8, 9, 10, 11, 12, 13):
        rgb, cover = shrink(cell(sheet, f, 5, 216), (BLOCK, BLOCK))
        big, over = np.zeros((32, 32, 3)), np.zeros((32, 32))
        base, left = 30 - round(503 / 528 * BLOCK), (32 - BLOCK) // 2
        big[base : base + BLOCK, left : left + BLOCK], over[base : base + BLOCK, left : left + BLOCK] = vivid(rgb, 1.5, 1.15, 1.05), cover
        pictures.append((big[7:31, 8:24], over[7:31, 8:24]))
    if name == "alley":     # its debris is a white flash at this size: what is left of the burst instead
        rgb, cover = pictures[7]
        pictures[8] = rgb, cover * (np.indices(cover.shape).sum(0) % 2)
    for rgb, cover in cards:
        pictures.append((np.concatenate([np.zeros((8, 16, 3)), rgb]), np.concatenate([np.zeros((8, 16)), cover])))
    colours = palette(np.concatenate([p[0][p[1] >= 0.5] for p in pictures]))
    drawn = [np.zeros((24, 16), np.uint8)] + [np.where(p[1] >= 0.5, indices(p[0], colours), 0) for p in pictures]
    preview(f"{name}_blocks", coloured(np.concatenate(drawn, 1), colours), 5)
    rows = [np.zeros((8, 8), np.uint8)]
    rows += [half for d in drawn for half in (d[8:16, :8], d[8:16, 8:])]
    for d in drawn:
        for front in drawn[:10]:
            both = np.where(front[:8] > 0, front[:8], d[16:])
            rows += [both[:, :8], both[:, 8:]]
    data(f"{name}_blocks", b"".join(tile(r) for r in rows), "what cells hold")
    words(f"{name}_block_colours", padded(colours), "Their palette")


def cards():
    """The Neo Geo version's power-ups, smaller."""
    im = Image.open(SOURCE / "powerups.png")
    words_ = neo_palette("powerup_colours")
    out = []
    pixels = np.asarray(im)
    for k in range(3):
        p = pixels[k * 32 : k * 32 + 32][6:27, 6:27]
        rgba = np.zeros((21, 21, 4), np.uint8)
        rgba[..., :3], rgba[..., 3] = np.array(words_, np.uint8)[p], np.where(p > 0, 255, 0)
        rgb, cover = shrink(Image.fromarray(rgba), (16, 16))
        out.append((vivid(rgb, 1.9, 1.2, 1.1), cover))
    return out


def neo_palette(name):
    """A palette of the Neo Geo version's art.ghoul."""
    text = (SOURCE / "art.ghoul").read_text(encoding="utf-8").split(f"const {name}:")[1].split("= [")[1].split("]")[0]
    out = []
    for v in text.replace("\n", " ").split(","):
        if v.strip():
            w = int(v, 16)
            levels = [(w >> 8 & 15) << 1 | w >> 14 & 1, (w >> 4 & 15) << 1 | w >> 13 & 1, (w & 15) << 1 | w >> 12 & 1]
            out.append([round((l * 2 + 1 - (w >> 15)) * 255 / 63) for l in levels])
    return out[:16]


def portrait(number, frame, box):
    sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
    im = cell(sheet, frame, 12, 192)
    around = im.getchannel("A").point(lambda v: 255 * (v > 100)).getbbox()
    im = im.crop(around)
    scale = min((box[0] - 2) / im.width, (box[1] - 2) / im.height)
    im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
    big = Image.new("RGBA", box, (0, 0, 0, 0))
    big.alpha_composite(im, ((box[0] - im.width) // 2, box[1] - 1 - im.height))
    return big


def title():
    im = Image.open(ART / "backgrounds" / "alley.jpg").convert("RGBA")
    im = im.resize((256, 224), Image.LANCZOS, (411, 0, 411 + 1481, 1296))
    a = np.asarray(im, float)[..., :3] * 0.62
    im = Image.fromarray(a.astype(np.uint8)).convert("RGBA")
    for n in range(4):
        # a black edge, which keeps them apart from the alley
        who = portrait(n + 1, 97, (64, 100))
        mask = who.getchannel("A").point(lambda v: 255 * (v > 110))
        black = Image.new("RGBA", who.size, (4, 4, 8, 255))
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                im.paste(black, (n * 64 + dx, 78 + dy), mask)
        im.paste(who, (n * 64, 78), mask)
    logo = neo.logo_picture()
    small = Image.fromarray(np.dstack([logo[0], logo[1] * 255]).clip(0, 255).astype(np.uint8)).resize((248, 55), Image.LANCZOS)
    im.paste(small, (4, 14), small.getchannel("A").point(lambda v: 255 * (v > 110)))
    painting("title", vivid(np.asarray(im, float)[..., :3], 1.05, 1.15, 1.05), 6, "the title's screen, 256x224", 2)


def winners():
    art_colours = []
    for n in range(1, 5):
        a = np.asarray(portrait(n, 98, (80, 112)), float)
        rgb, solid = vivid(a[..., :3], 1.1, 1.15, 1.05), a[..., 3] >= 128
        colours = palette(rgb[solid])
        pixels = np.where(solid, indices(rgb, colours), 0)
        data(f"win{n}", bytes(32) + tiles(pixels), f"an empty tile, then {NAMES[n - 1]} cheering, 80x112")
        preview(f"win{n}", coloured(pixels, colours))
        art_colours += padded(colours)
    words("win_colours", art_colours, "A palette each")


# --- text --------------------------------------------------------------------------------------------


def text(head):
    """The demo's letters at 16x16, four tiles each, in three shades; an empty one, and a head for who is out."""
    font = Image.open(ART / "font.png").convert("RGBA")
    metrics = neo.json.loads((ART / "font.json").read_text(encoding="utf-8"))
    out, shown = b"", []
    for c in neo.GLYPHS + " ":
        pixels = np.zeros((16, 16), np.uint8)
        if c != " ":
            g = neo.glyph(font, metrics, c)
            g = g.crop((0, 8, g.width, 176))
            w = min(16, max(6, round(g.width * 16 / 168 * 0.98)))
            rgb, cover = shrink(g, (w, 16))
            light = vivid(rgb, 1.15, 1, 1.25).mean(-1)
            x = (16 - w) // 2
            pixels[:, x : x + w] = np.where(cover >= 0.45, 1 + (light > 95) + (light > 190), 0)
        out += tiles(pixels, 2)
        shown.append(pixels)
    light = np.array(head[0]).astype(float).mean(-1)
    pixels = np.where(head[1] > 0, 1 + (light > 50) + (light > 125), 0)
    out += tiles(pixels, 2)
    shown.append(pixels)
    data("text", out, "letters of 16x16")
    colours = []
    tints = [(255, 255, 255), (80, 225, 255), (255, 90, 200), (255, 180, 50), (150, 255, 80), (120, 130, 170), (110, 110, 120)]
    for t in tints:
        t = np.array(t, float)
        colours += [0, to_word(t * 0.12), to_word(t * 0.55), to_word(t)]
    words("text_colours", colours + [0] * (32 - len(colours)), "White, the four players' colours and two greys: four colours each")
    preview("text", np.array([[30, 30, 60], [20, 20, 20], [140, 140, 140], [255, 255, 255]], np.uint8)[np.concatenate([np.concatenate(shown[k : k + 12], 1) for k in range(0, 48, 12)])], 4)


# --- sound -------------------------------------------------------------------------------------------

FILTERS = [(0, 0), (15 / 16, 0), (61 / 32, -15 / 16), (115 / 64, -13 / 16)]


def brr(samples, loop=False):
    """Blocks of 16 samples in 9 bytes: of each filter and range, the one that comes closest."""
    x = np.clip(np.asarray(samples, float), -32000, 32000) / 2      # the chip works in 15 bits
    x = np.append(x, np.zeros(-len(x) % 16))
    out, one, two = bytearray(), 0.0, 0.0
    for at in range(0, len(x), 16):
        best = None
        for f, (a, b) in enumerate(FILTERS):
            if f and (loop or at == 0):
                break       # the loop's first block can't depend on what came before
            for r in range(13):
                p, q, error, codes = one, two, 0.0, []
                step = (1 << r) / 2
                for v in x[at : at + 16]:
                    guess = a * p + b * q
                    c = int(np.clip(round((v - guess) / step), -8, 7))
                    got = float(np.clip(int(c * step + guess), -16384, 16383))
                    error += (v - got) ** 2
                    codes.append(c & 15)
                    p, q = got, p
                    if best and error >= best[0]:
                        break
                else:
                    best = (error, f, r, codes, p, q)
        _, f, r, codes, one, two = best
        last = at + 16 >= len(x)
        out.append(r << 4 | f << 2 | (2 if last and loop else 0) | (1 if last else 0))
        out += bytes(codes[k] << 4 | codes[k + 1] for k in range(0, 16, 2))
    return bytes(out)


def sounds():
    """Four waves of 32 samples that go round, then the drums and effects at 16000 samples a second."""
    t = np.arange(32) / 32
    def harmonics(levels):
        v = sum(l * np.sin(2 * np.pi * (k + 1) * t) for k, l in enumerate(levels))
        return v / abs(v).max() * 26000
    waves = {
        "bass": harmonics([1, 0.62, 0.4, 0.3, 0.2, 0.14, 0.1, 0.06]),
        "soft": harmonics([1, 0.3, 0.16, 0.06]),
        "lead": harmonics([1, 0.7, 0.33, 0, 0.2, 0.23, 0.14, 0, 0.1]),
        "pulse": harmonics([1, 0, 0.33, 0, 0.2, 0, 0.13]),
    }
    parts = [(n, brr(w, True), True) for n, w in waves.items()]
    for name in ("kick", "snare", "hat", "boom", "place", "pickup", "death", "thud"):
        with wave.open(str(SOURCE / f"{name}.wav")) as f:
            x = np.frombuffer(f.readframes(f.getnframes()), "<i2").astype(float)
        n = int(len(x) * 16000 / neo.RATE)
        x = np.convolve(x, [0.1, 0.8, 0.1], "same")
        parts.append((name, brr(np.interp(np.arange(n) * neo.RATE / 16000, np.arange(len(x)), x)), False))
    place, lines = 0, []
    for name, b, loop in parts:
        lines.append(f"        .dw brr + {place}, brr + {place if loop else 0}    ; {name}")
        place += len(b)
    (OUT / "samples.brr").write_bytes(b"".join(b for _, b, _ in parts))
    (OUT / "samples.inc").write_text("; Where each sample starts and goes round. Made by tools/bomberpunk_snes_assets.py.\n" + "\n".join(lines) + "\n", newline="\n")
    print("samples:", place, "bytes")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    art.append("// Bomberpunk's pictures for the Super Nintendo. Made by tools/bomberpunk_snes_assets.py from the art of")
    art.append("// Battleroom's demo: don't edit.")
    art.append("")
    people = [player(n) for n in range(1, 5)]
    fx = [effects(n) for n in range(1, 5)]
    # four heads and then the players' bombs and fire, all 128 pixels across
    heads = np.zeros((16, 128), np.uint8)
    for n, (_, pixels) in enumerate(people):
        whole = pixels[51 * 32 : 52 * 32]
        top = np.nonzero(whole.any(1))[0][0]
        heads[:, n * 16 : n * 16 + 16] = whole[top : top + 16, 8:24]
    data("fx", tiles(np.concatenate([heads] + [f[1] for f in fx])), "the four heads, then each player's bombs and fire, 16x16 across 16 tiles")
    words("sprite_colours", sum([padded(c) for c, _ in people + fx], []), "The players' palettes, then those of their bombs and fire")
    power = cards()
    for name in ("rooftop", "alley"):
        blocks(name, power)
    arena("rooftop", (548, 300), 100, 13)
    arena("alley", (778, 384), 96, 9)
    title()
    winners()
    text((coloured(heads[:, :16], people[0][0], (0, 0, 0)), heads[:, :16]))
    (OUT / "art.ghoul").write_text("\n".join(art) + "\n", encoding="utf-8", newline="\n")
    sounds()
    print(f"wrote {OUT}: {sum(f.stat().st_size for f in OUT.iterdir()) // 1024} KB")


main()
