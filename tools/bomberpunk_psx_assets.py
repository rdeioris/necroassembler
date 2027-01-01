#!/usr/bin/env python3
"""Turns the art of Bomberpunk, Battleroom's demo, into what examples/ghoul/bomberpunk.psx.ghoul shows:

    python3 tools/bomberpunk_psx_assets.py <battleroom>/demos/bomberpunk/game_assets [--preview DIR]

It writes pieces of the PlayStation's video memory, packed, `art.ghoul` with their colours and places, and the sound
chip's samples, from the Neo Geo version's WAVs. Like tools/bomberpunk_assets.py, whose functions it uses, run it
only to change something here.

A cell is 22 pixels. Small pictures are 36x36, seven by seven in each texture page of 16 colours."""

import json
import wave

import numpy as np
from PIL import Image

import bomberpunk_assets as neo
from bomberpunk_assets import ART, GLYPHS, NAMES, PREVIEW, cell, glyph, group_points, shrink, vivid

OUT = neo.OUT / "psx"
SOURCE = neo.OUT
CELL, SIDE = 22, 36
art = []
packed = 0


# --- colours: five bits each, and a sixteenth that marks what is blended with the picture behind -------------


def to_word(rgb, blended=False):
    r, g, b = (int(np.clip(round(float(c) * 31 / 255), 0, 31)) for c in rgb)
    w = r | g << 5 | b << 10
    return w | 0x8000 if blended or w == 0 else w       # a 0 is the one that isn't drawn


def from_word(w):
    return [(w >> n & 31) * 255 / 31 for n in (0, 5, 10)]


def palette(pixels, count, blended=False):
    pixels = np.asarray(pixels, float).reshape(-1, 3)
    distinct = np.unique(np.round(pixels * 31 / 255), axis=0) * 255 / 31
    centres = distinct if len(distinct) <= count else group_points(pixels[:: max(1, len(pixels) // 20000)], count, 8)[0]
    return [to_word(c, blended) for c in sorted(np.asarray(centres).tolist(), key=sum)]


def indices(pixels, words):
    """The number, from 1, of each pixel's nearest colour."""
    table = np.array([from_word(w) for w in words], np.float32)
    flat = np.asarray(pixels, np.float32).reshape(-1, 3)
    out = [((part[:, None] - table) ** 2).sum(-1).argmin(1) for part in np.array_split(flat, max(1, len(flat) // 8000))]
    return np.concatenate(out).reshape(np.shape(pixels)[:-1]).astype(np.uint8) + 1


def words(name, values, comment):
    art.append(f"// {comment}")
    art.append(f"const {name}: [u16; ] = [")
    for i in range(0, len(values), 12):
        art.append("    " + ", ".join(f"0x{v:04X}" for v in values[i : i + 12]) + ",")
    art.append("]")


def padded(colours, size=16):
    return ([0] + list(colours) + [0x8000] * size)[:size]


# --- files ------------------------------------------------------------------------------------------------


def pack(raw):
    """Pairs of some bytes as they are and some that were there before. Each pair starts with the two counts, four
    bits each, the second less 4; a 15 goes on in the bytes that follow, up to one under 255. The bytes come between
    the counts, then how far back the others are, in two bytes: 0 is the end."""
    out, last, i, seen = bytearray(), 0, 0, {}

    def count(n):
        while n >= 255:
            out.append(255)
            n -= 255
        out.append(n)

    def pair(start, end, length, back):
        plain = end - start
        out.append(min(plain, 15) << 4 | min(max(length - 4, 0), 15))
        if plain >= 15:
            count(plain - 15)
        out.extend(raw[start:end])
        out.extend(back.to_bytes(2, "little"))
        if back and length - 4 >= 15:
            count(length - 19)

    def longest(i):
        best, back = 0, 0
        for j in reversed(seen.get(raw[i : i + 4], [])[-48:]):
            if i - j > 65535:
                break
            n = 4
            while i + n < len(raw) and raw[i + n] == raw[j + n] and n < 4000:
                n += 1
            if n > best:
                best, back = n, i - j
        return best, back

    while i < len(raw) - 4:
        n, back = longest(i)
        seen.setdefault(raw[i : i + 4], []).append(i)
        if n and n < 64:
            # one byte later may do better
            m, _ = longest(i + 1)
            if m > n + 1:
                i += 1
                continue
        if n:
            pair(last, i, n, back)
            for k in range(i + 1, min(i + n, len(raw) - 4)):
                seen.setdefault(raw[k : k + 4], []).append(k)
            i += n
            last = i
        else:
            i += 1
    pair(last, len(raw), 0, 0)
    return bytes(out)


def unpack(data):
    out, i = bytearray(), 0
    while True:
        plain, n = data[i] >> 4, data[i] & 15
        i += 1
        if plain == 15:
            while True:
                plain += data[i]
                i += 1
                if data[i - 1] < 255:
                    break
        out += data[i : i + plain]
        i += plain
        back = data[i] | data[i + 1] << 8
        i += 2
        if back == 0:
            return bytes(out)
        if n == 15:
            while True:
                n += data[i]
                i += 1
                if data[i - 1] < 255:
                    break
        for _ in range(n + 4):
            out.append(out[-back])


def page(name, pixels, depth, comment):
    """A piece of video memory: 4 or 8 bits a pixel."""
    global packed
    if depth == 4:
        pixels = pixels[:, 0::2] | pixels[:, 1::2] << 4
    raw = pixels.astype(np.uint8).tobytes()
    small = pack(raw)
    assert unpack(small) == raw
    packed += len(small)
    (OUT / f"{name}.bin").write_bytes(small)
    art.append(f'const {name}_art: [u8; {len(small)}] = asm {{ .incbin "{name}.bin" }}    // {comment}, {pixels.shape[1] // 2}x{pixels.shape[0]} words')
    print(name, len(raw), "->", len(small))


def preview(name, rgb, scale=3):
    if PREVIEW:
        im = Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8))
        im.resize((im.width * scale, im.height * scale), 0).save(PREVIEW / f"psx-{name}.png")


def coloured(pixels, colours, back=(40, 44, 70)):
    table = np.array([back] + [from_word(w) for w in colours])
    return table[pixels]


def sheets(name, pictures, comment):
    """Pictures of 36x36, 49 a page."""
    for p in range(0, len(pictures), 49):
        some = pictures[p : p + 49]
        rows = -(-len(some) // 7)
        whole = np.zeros((rows * SIDE, 256), np.uint8)
        for i, q in enumerate(some):
            y, x = i // 7 * SIDE, i % 7 * SIDE
            whole[y : y + SIDE, x : x + SIDE] = q
        page(f"{name}{p // 49 + 1}", whole, 4, comment)


# --- the characters -------------------------------------------------------------------------------------------

PICTURES = neo.PICTURES     # 48 steps, 4 poses, 16 standing
SHEET = 42                  # a sheet's cell here, of which 36x36 are kept


def players():
    pixels, colours = [], []
    for number in range(1, 5):
        sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
        pictures = []
        for f in PICTURES:
            rgb, cover = shrink(cell(sheet, f, 12, 192), (SHEET, SHEET))
            pictures.append((vivid(rgb, 1.25, 1.15, 1.1)[6:42, 3:39], cover[6:42, 3:39] >= 0.5))
        # a palette for each way they look, and one for the poses
        groups = [list(range(d * 12, d * 12 + 12)) + list(range(52 + d * 4, 56 + d * 4)) for d in range(4)] + [[48, 49, 50, 51]]
        own = [None] * 68
        for g in groups:
            c = palette(np.concatenate([pictures[i][0][pictures[i][1]] for i in g]), 15)
            colours += padded(c)
            for i in g:
                own[i] = np.where(pictures[i][1], indices(pictures[i][0], c), 0)
                pictures[i] = coloured(own[i], c)
        pixels += own
        preview(f"p{number}", np.concatenate([np.concatenate(pictures[i : i + 17], 1) for i in range(0, 68, 17)]))
    sheets("players", pixels, "four players, 68 pictures each: 48 steps, 4 poses, 16 standing")
    words("player_colours", colours, "Five palettes each: looking down, up, left and right, and the poses")


# --- bombs and fire ---------------------------------------------------------------------------------------------


def effects():
    """For each player four bombs, then the fire's four moments of: its centre, across, up and down, and its ends up,
    down, left and right. The fire is light, added to what is behind, and its pieces fade into each other."""
    pixels, colours = [], []
    along = np.clip((np.arange(SIDE) + 0.5) / (SIDE - CELL), 0, 1)
    along = np.minimum(along, along[::-1])
    for number in range(1, 5):
        sheet = Image.open(ART / "fx" / f"p{number}.png").convert("RGBA")
        bombs = [shrink(cell(sheet, f, 4, 256), (SIDE, SIDE)) for f in range(4)]
        bombs = [(vivid(rgb, 1.15, 1.1, 1.0), cover >= 0.5) for rgb, cover in bombs]
        c = palette(np.concatenate([b[0][b[1]] for b in bombs]), 15)
        colours += padded(c)
        shown = [np.where(b[1], indices(b[0], c), 0) for b in bombs]
        seen = [coloured(s, c) for s in shown]
        fires = []
        for first, turn in ((4, 0), (8, 0), (8, 1), (12, 1), (12, 3), (12, 2), (12, 0)):
            for k in range(4):
                rgb, cover = shrink(cell(sheet, first + k, 4, 256), (SIDE, SIDE))
                light = vivid(rgb, 1.05, 1.1, 1.0) * np.clip(cover * 1.2, 0, 1)[..., None]
                if first == 8:
                    light = light * along[None, :, None]
                elif first == 12:
                    light = light * np.where(np.arange(SIDE) < SIDE // 2, along, 1)[None, :, None]
                fires.append(np.rot90(light, turn))
        solid = [f.max(-1) > 12 for f in fires]
        c = palette(np.concatenate([f[s] for f, s in zip(fires, solid)]), 15, True)
        colours += padded(c)
        some = [np.where(s, indices(f, c), 0) for f, s in zip(fires, solid)]
        pixels += shown + some
        seen += [coloured(s, c) for s in some]
        preview(f"fx{number}", np.concatenate([np.concatenate(seen[i : i + 8], 1) for i in range(0, 32, 8)]))
    sheets("fx", pixels, "four players' bombs and fire, 32 pictures each")
    words("fx_colours", colours, "Two palettes each: the bombs', and the fire's")


# --- blocks, power-ups and lights ------------------------------------------------------------------------------------

BLOCK = 32


def blocks():
    """Of each arena five solid blocks, and the one that breaks: whole, cracked, bursting, debris. Then the power-ups,
    a round light and a shadow."""
    pictures, colours, seen = [], [], []

    def add(rgb, solid, c):
        pictures.append(np.where(solid, indices(rgb, c), 0))
        colours.extend(padded(c))
        seen.append(coloured(pictures[-1], c))

    for name in ("rooftop", "alley"):
        sheet = Image.open(ART / "tiles" / f"{name}.png").convert("RGBA")
        for f in (5, 6, 7, 8, 9, 10, 11, 12, 13):
            rgb, cover = shrink(cell(sheet, f, 5, 216), (BLOCK, BLOCK))
            big, over = np.zeros((SIDE, SIDE, 3)), np.zeros((SIDE, SIDE))
            y, x = 32 - round(503 / 528 * BLOCK), (SIDE - BLOCK) // 2
            big[y : y + BLOCK, x : x + BLOCK], over[y : y + BLOCK, x : x + BLOCK] = vivid(rgb, 1.45, 1.1, 1.05), cover
            if name == "alley" and f == 13:     # its debris is a white flash: what is left of the burst instead
                big, over = last[0], last[1] * (np.indices(over.shape).sum(0) % 2)
            last = big, over
            solid = over >= 0.5
            add(big, solid, palette(big[solid], 15))
    for k in range(3):
        p = np.asarray(Image.open(SOURCE / "powerups.png"))[k * 32 : k * 32 + 32]
        text = (SOURCE / "art.ghoul").read_text(encoding="utf-8").split("const powerup_colours:")[1].split("= [")[1].split("]")[0]
        table = np.array([neo.from_word(int(v, 16)) for v in text.replace("\n", " ").split(",") if v.strip()])
        rgb, solid = np.zeros((SIDE, SIDE, 3)), np.zeros((SIDE, SIDE), bool)
        rgb[2:34, 2:34], solid[2:34, 2:34] = np.clip(table[p] * 1.15, 0, 255), p > 0
        add(rgb, solid, palette(rgb[solid], 15))
    y, x = (np.mgrid[0:SIDE, 0:SIDE] - 17.5) / 18
    light = np.clip(1 - np.sqrt(x * x + y * y), 0, 1) ** 1.5 * 255
    light = np.repeat(light[..., None], 3, -1)
    add(light, light[..., 0] > 6, [to_word([17 * i] * 3, True) for i in range(1, 16)])
    add(np.zeros((SIDE, SIDE, 3)), ((x * 18 / 10.5) ** 2 + (y * 18 / 3) ** 2) <= 1, [0x8000])
    preview("blocks", np.concatenate(seen, 1), 2)
    sheets("blocks", pictures, "nine blocks of each arena, three power-ups, a light and a shadow")
    words("block_colours", colours, "A palette each")


# --- the paintings ------------------------------------------------------------------------------------------------------


def arena(name, corner, size, at, columns):
    im = Image.open(ART / "backgrounds" / f"{name}.jpg").convert("RGBA")
    scale = size / CELL
    left, top = corner[0] - at[0] * scale, corner[1] - at[1] * scale
    box = (left, top, left + 320 * scale, top + 240 * scale)
    assert box[0] >= 0 and box[1] >= 0 and box[2] <= im.width and box[3] <= im.height, box
    rgb = vivid(np.asarray(im.resize((320, 240), Image.LANCZOS, box), float)[..., :3], 1.1, 1.1, 1.05)
    for row in range(7):
        for column in range(columns):
            y, x = at[1] + row * CELL, at[0] + column * CELL
            part = rgb[y : y + CELL, x : x + CELL]
            part[:] = np.clip(part * (1.16 if (row + column) % 2 else 0.9) + (4 if (row + column) % 2 else 0), 0, 255)
    c = palette(rgb, 255)
    pixels = indices(rgb, c)
    preview(name, coloured(pixels, c), 2)
    page(name, pixels, 8, f"the {name}, 320x240")
    words(f"{name}_colours", padded(c, 256), "Its palette")


def portraits():
    """Everybody cheering, 120x132, over everybody standing, 84x124, two characters a pair of pages, and the title."""
    colours = []
    whole = [np.zeros((256, 256), np.uint8) for _ in range(2)]
    shown = np.zeros((256, 512, 3))

    def put(half, x, y, rgb, solid):
        c = palette(rgb[solid], 255)
        colours.extend(padded(c, 256))
        p = np.where(solid, indices(rgb, c), 0)
        h, w = p.shape
        whole[half][y : y + h, x : x + w] = p
        shown[y : y + h, half * 256 + x : half * 256 + x + w] = coloured(p, c)

    for frame, box in ((98, (120, 132)), (97, (84, 124))):
        for n in range(4):
            sheet = Image.open(ART / "players" / f"p{n + 1}.png").convert("RGBA")
            im = cell(sheet, frame, 12, 192)
            im = im.crop(im.getchannel("A").point(lambda v: 255 * (v > 100)).getbbox())
            scale = min((box[0] - 2) / im.width, (box[1] - 2) / im.height)
            im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
            big = Image.new("RGBA", box, (0, 0, 0, 0))
            big.alpha_composite(im, ((box[0] - im.width) // 2, box[1] - 1 - im.height))
            a = np.asarray(big, float)
            rgb, solid = vivid(a[..., :3], 1.08, 1.1, 1.05), a[..., 3] >= 128
            # a black edge keeps them apart from what is behind
            near = solid.copy()
            for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
                near |= np.roll(solid, (dy, dx), (0, 1))
            near[:, [0, -1]] = solid[:, [0, -1]]
            rgb[near & ~solid] = 6
            put(n // 2, n % 2 * box[0], 0 if frame == 98 else 132, rgb, near)
    # the title, in two halves, one over the other, beside the last two
    logo, cover = neo.logo_picture()
    for k in range(2):
        put(0 if k == 0 else 1, 168, 132, logo[:, k * 144 :][:, :88], cover[:, k * 144 :][:, :88] >= 0.5)
        put(0 if k == 0 else 1, 168, 196, logo[:60, k * 144 + 88 :][:, :56], cover[:60, k * 144 + 88 :][:, :56] >= 0.5)
    preview("portraits", shown, 2)
    for k in range(2):
        page(f"portraits{k + 1}", whole[k], 8, "two characters cheering, and standing, and half of the title")
    return colours


# --- text -----------------------------------------------------------------------------------------------------------------


def text():
    """Letters of 16 lines in greys, which the program gives a colour, then the four heads of 20x20."""
    font = Image.open(ART / "font.png").convert("RGBA")
    metrics = json.loads((ART / "font.json").read_text(encoding="utf-8"))
    whole, wide = np.zeros((96, 256), np.uint8), []
    for i, c in enumerate(GLYPHS):
        g = glyph(font, metrics, c)
        g = g.crop((0, 8, g.width, 176))
        w = min(16, max(6, round(g.width * 16 / 168 * 0.98)))
        rgb, cover = shrink(g, (w, 16))
        light = vivid(rgb, 1.15, 1, 1.25).mean(-1)
        y, x = i // 16 * 16, i % 16 * 16
        whole[y : y + 16, x : x + w] = np.where(cover >= 0.4, 1 + np.clip(light / 255 * 14.99, 0, 14).astype(np.uint8), 0)
        wide.append(w)
    colours = padded([to_word([17 * i] * 3) for i in range(1, 16)])
    for n in range(4):
        sheet = Image.open(ART / "players" / f"p{n + 1}.png").convert("RGBA")
        im = cell(sheet, 97, 12, 192)
        box = im.getchannel("A").point(lambda v: 255 * (v > 100)).getbbox()
        side = (box[3] - box[1]) * 0.46
        middle = {0: 0.42, 1: 0.45, 2: 0.5, 3: 0.4}[n] * (box[2] - box[0]) + box[0]
        rgb, cover = shrink(im.crop([round(v) for v in (middle - side / 2, box[1], middle + side / 2, box[1] + side)]), (20, 20))
        rgb, solid = vivid(rgb, 1.15, 1.15, 1.1), cover >= 0.5
        c = palette(rgb[solid], 15)
        whole[48:68, n * 20 : n * 20 + 20] = np.where(solid, indices(rgb, c), 0)
        colours += padded(c)
        colours += padded([to_word([np.mean(from_word(w)) * 0.55] * 3) for w in c])
    preview("text", coloured(whole, colours[1:16]))
    page("text", whole, 4, "letters of 16 lines and four heads of 20x20")
    words("text_colours", colours, "The letters' greys, then each head's palette and the same in grey")
    art.append("// How wide each letter is")
    art.append(f"const letter_widths: [u8; ] = [{', '.join(map(str, wide))}]")


# --- sound ------------------------------------------------------------------------------------------------------------------

FILTERS = [(0, 0), (60 / 64, 0), (115 / 64, -52 / 64), (98 / 64, -55 / 64), (122 / 64, -60 / 64)]


def adpcm(samples, loop=False):
    """Blocks of 28 samples in 16 bytes: of each filter and range, the one that comes closest."""
    x = np.clip(np.asarray(samples, float), -32000, 32000)
    x = np.append(x, np.zeros(-len(x) % 28))
    out, one, two = bytearray(), 0.0, 0.0
    if loop:
        one, two = x[-1], x[-2]
    for at in range(0, len(x), 28):
        best = None
        for f, (a, b) in enumerate(FILTERS):
            if f and loop and at == 0:
                break       # a loop's first block can't depend on what came before
            for r in range(13):
                p, q, error, codes = one, two, 0.0, []
                step = 4096 / (1 << r)
                for v in x[at : at + 28]:
                    guess = a * p + b * q
                    c = int(np.clip(round((v - guess) / step), -8, 7))
                    got = float(np.clip(c * step + guess, -32768, 32767))
                    error += (v - got) ** 2
                    codes.append(c & 15)
                    p, q = got, p
                    if best and error >= best[0]:
                        break
                else:
                    best = (error, f, r, codes, p, q)
        _, f, r, codes, one, two = best
        last = at + 28 >= len(x)
        # 4: goes round to here, 1: the end, 2: and round
        # the start and the end of a loop; its blocks all say that it repeats, as Sony's tools have it, and as MAME wants
        out += bytes([f << 4 | r, (4 if loop and at == 0 else 0) | (1 if last else 0) | (2 if loop else 0)])
        out += bytes(codes[k] | codes[k + 1] << 4 for k in range(0, 28, 2))
    return bytes(out)


def sounds():
    """Four waves of 112 samples that go round, then the drums and effects."""
    t = np.arange(112) / 112

    def harmonics(levels):
        v = sum(l * np.sin(2 * np.pi * (k + 1) * t) for k, l in enumerate(levels))
        return v / abs(v).max() * 28000

    waves = {
        "bass": harmonics([1, 0.62, 0.42, 0.32, 0.24, 0.18, 0.14, 0.11, 0.08, 0.06, 0.04, 0.03]),
        "soft": harmonics([1, 0.35, 0.22, 0.1, 0.06, 0.03]),
        "lead": harmonics([1 / k * np.exp(-k / 14) for k in range(1, 20)]),
        "pulse": harmonics([np.sin(np.pi * k * 0.25) / k * np.exp(-k / 12) for k in range(1, 18)]),
    }
    parts = [(n, adpcm(w, True)) for n, w in waves.items()]
    for name in ("kick", "snare", "hat", "boom", "place", "pickup", "death", "thud"):
        with wave.open(str(SOURCE / f"{name}.wav")) as f:
            parts.append((name, adpcm(np.frombuffer(f.readframes(f.getnframes()), "<i2"))))
    place, places = 0, []
    for name, b in parts:
        places.append(place // 8)
        place += len(b)
    place += -place % 64
    (OUT / "samples.bin").write_bytes(b"".join(b for _, b in parts).ljust(place, b"\0"))
    art.append(f'const samples: [u8; {place}] = asm {{ .incbin "samples.bin" }}')
    art.append(f"// Where each starts, in eights: {', '.join(n for n, _ in parts)}")
    art.append(f"const sample_places: [u16; ] = [{', '.join(map(str, places))}]")
    print("samples:", place, "bytes")
    return place


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    art.append("// Bomberpunk's pictures and sounds for the PlayStation. Made by tools/bomberpunk_psx_assets.py from the art of")
    art.append("// Battleroom's demo: don't edit.")
    players()
    effects()
    blocks()
    arena("rooftop", (548, 300), 100, (17, 64), 13)
    arena("alley", (778, 390), 96, (61, 64), 9)
    words("portrait_colours", portraits(), "A palette of 256 each: four cheering, four standing, and the title's four pieces")
    text()
    size = sounds()
    (OUT / "art.ghoul").write_text("\n".join(art) + "\n", encoding="utf-8", newline="\n")
    print("in all", packed + size)


if __name__ == "__main__":
    main()
