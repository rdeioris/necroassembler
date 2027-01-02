#!/usr/bin/env python3
"""Turns the art of Bomberpunk, Battleroom's demo, into what examples/ghoul/bomberpunk.gameboy.ghoul shows:

    python3 tools/bomberpunk_gameboy_assets.py <battleroom>/demos/bomberpunk/game_assets [--preview DIR]

It writes the Game Boy Color's tiles, which the program takes with `.incbin`, and `art.ghoul` with their colours and
places. Like tools/bomberpunk_assets.py, whose functions it uses, run it only to change something here.

A cell is 16 pixels, four tiles of the background, and what it holds fills it: a tile has one palette of four colours.
The four tiles of anything 16x16 go down and then across, as sprites of 8x16 have them. A player is four such sprites,
16x32."""

import numpy as np
from PIL import Image, ImageDraw

import bomberpunk_assets as neo
from bomberpunk_assets import ART, NAMES, PREVIEW, cell, group_points, shrink, vivid

OUT = neo.OUT / "gameboy"


def to_word(rgb):
    r, g, b = (int(np.clip(round(float(c) * 31 / 255), 0, 31)) for c in rgb)
    return b << 10 | g << 5 | r


def from_word(w):
    return [round((w >> s & 31) * 255 / 31) for s in (0, 5, 10)]


neo.to_word, neo.from_word = to_word, from_word     # palette() and indices() count in these
palette, indices = neo.palette, neo.indices
art, rest = [], []       # the tiles come first in each bank: the console copies from multiples of 16


def words(name, values, comment, type="u16", bank=0):
    art = rest
    art.append(f"// {comment}")
    art.append(f"const {name}: [{type}; ] in bank({bank}) = [")
    across, form = (12, "0x{:04X}") if type == "u16" else (32, "{}")
    for i in range(0, len(values), across):
        art.append("    " + ", ".join(form.format(int(v)) for v in values[i : i + across]) + ",")
    art.append("]")


def tile(pixels):
    out = bytearray()
    for row in pixels:
        for plane in (0, 1):
            out.append(sum((int(v) >> plane & 1) << (7 - x) for x, v in enumerate(row)))
    return bytes(out)


def across(pixels):
    """Row by row."""
    h, w = pixels.shape
    return b"".join(tile(pixels[y : y + 8, x : x + 8]) for y in range(0, h, 8) for x in range(0, w, 8))


def down(pixels):
    """16 lines at a time, and in those each pair of tiles down and then across."""
    h, w = pixels.shape
    return b"".join(tile(pixels[y + k : y + k + 8, x : x + 8]) for y in range(0, h, 16) for x in range(0, w, 8) for k in (0, 8))


def data(name, content, bank, comment):
    assert len(content) % 16 == 0, name
    (OUT / f"{name}.bin").write_bytes(content)
    art.append(f"const {name}: [u8; {len(content)}] in bank({bank}) = asm {{ .incbin \"{name}.bin\" }}    // {comment}")


def preview(name, rgb, scale=4):
    if PREVIEW:
        im = Image.fromarray(np.asarray(rgb, np.uint8))
        im.resize((im.width * scale, im.height * scale), 0).save(PREVIEW / f"gb-{name}.png")


def coloured(pixels, colours):
    return np.array([from_word(w) for w in colours], np.uint8)[pixels]


def share(parts, most, count, fixed=None):
    """Palettes of `count` colours for parts of pictures, each a list of pixels (n, 3), and the number of each part's.
    A `fixed` colour is one more in every palette, the first."""
    def features(p):
        if len(p) == 0:
            return np.zeros(24)
        p = p[np.argsort(p.sum(1))]
        return np.array([q.mean(0) for q in np.array_split(np.repeat(p, 8, 0), 8)]).ravel()
    described = np.array([features(p) for p in parts])
    weight = np.array([len(p) for p in parts])
    _, group = group_points(described, most, 20)
    for _ in range(12):
        colours = []
        for g in range(most):
            mine = [p for p, k in zip(parts, group) if k == g and len(p)]
            colours.append(palette(np.concatenate(mine), count) if mine else [0] * count)
        tables = [np.array([from_word(c) for c in ([fixed] if fixed is not None else []) + t], float) for t in colours]
        errors = np.array([[((p[:, None] - t) ** 2).sum(-1).min(1).sum() if len(p) else 0 for p in parts] for t in tables])
        group = errors.argmin(0)
        # a palette that nobody has takes the part that is drawn worst
        for g in range(most):
            if not (group == g).any():
                group[(errors.min(0) * (weight > 0)).argmax()] = g
    return [t + [t[-1]] * (count - len(t)) for t in colours], group


# --- the players -----------------------------------------------------------------------------------

# the walks, twelve steps each way; a bomb dropped, a cheer and a death; two pictures of standing each way
PICTURES = [f for d in range(4) for f in range(d * 24, d * 24 + 24, 2)] + [96, 98, 99, 100, 102, 104, 106, 54, 54, 78, 78]
DEAD = 50


def players():
    """They share the sprites' first seven palettes, two each, but one for the tank, who is all gold: the last is for
    the blocks that fall."""
    table, looks, shown = [], [], []
    for number, light, most in ((1, 1.5, 2), (2, 1.75, 2), (3, 1.5, 1), (4, 1.9, 2)):
        sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
        pictures = []
        for n, f in enumerate(PICTURES):
            size = 24 if n == DEAD else 29
            rgb, cover = shrink(cell(sheet, f, 12, 192), (size, size))
            rgb, solid = vivid(rgb, light, 1.35, 1.2), cover >= 0.5
            middle, feet = round(size / 2), round(size * 0.965)
            if n == DEAD:
                across, downwards = (np.nonzero(solid.any(k))[0] for k in (0, 1))
                middle, feet = (across[0] + across[-1] + 1) // 2, downwards[-1] + 1
            big, over = np.zeros((32, 64, 3)), np.zeros((32, 64), bool)
            part = (slice(31 - feet, 31 - feet + size), slice(32 - middle, 32 - middle + size))
            big[part], over[part] = rgb, solid
            pictures.append((big[:, 24:40], over[:, 24:40]))
        quarters = [(slice(y, y + 16), slice(x, x + 8)) for y in (0, 16) for x in (0, 8)]
        colours, group = share([rgb[q][solid[q]] for rgb, solid in pictures for q in quarters], most, 3)
        drawn = []
        for n, (rgb, solid) in enumerate(pictures):
            pixels, picture, look = np.zeros((32, 16), np.uint8), np.zeros((32, 16, 3), np.uint8) + np.uint8([30, 32, 58]), 0
            for k, q in enumerate(quarters):
                g = group[n * 4 + k]
                pixels[q] = np.where(solid[q], indices(rgb[q], colours[g]), 0)
                picture[q] = np.where(solid[q][..., None], coloured(pixels[q], [0] + colours[g]), picture[q])
                look |= int(g + len(table)) << (k * 4)
            drawn.append(pixels)
            shown.append(picture)
            looks.append(look)
        table += colours
        data(f"p{number}_tiles", b"".join(down(d) for d in drawn), 2 + (number - 1) // 2, f"{NAMES[number - 1]}: 48 steps, 3 poses, 8 standing, of 16x32")
    words("player_palettes", looks, "The palettes of each picture's four sprites, four bits each", bank=1)
    words("sprite_colours", sum([[0] + c for c in table], []), "The sprites' first seven palettes, for the players", bank=1)
    each = len(PICTURES)
    preview("players", np.concatenate([np.concatenate(shown[r : r + each], 1) for r in range(0, each * 4, each)]), 3)


def heads():
    """For the line over the arena, in the players' palettes: a dark, a bright and nearly white."""
    out = []
    for number in range(1, 5):
        im = cell(Image.open(ART / "players" / f"p{number}.png").convert("RGBA"), 100, 12, 192)
        box = im.getchannel("A").point(lambda v: 255 * (v > 110)).getbbox()
        middle = (box[0] + box[2]) // 2
        rgb, cover = shrink(im.crop((middle - 40, box[1] - 2, middle + 40, box[1] + 78)), (16, 16))
        light = rgb.max(-1)
        low, high = np.percentile(light[cover >= 0.5], (35, 75))
        out.append(np.where(cover >= 0.5, 1 + (light > low) + (light > high), 0).astype(np.uint8))
    return out


# --- the cells ---------------------------------------------------------------------------------------


TINTS = [(70, 220, 255), (255, 70, 190), (255, 170, 30), (130, 240, 60)]


def whole(im, size, light):
    """A picture cut to what shows, in 16x16 on its base."""
    im = im.crop(im.getchannel("A").point(lambda v: 255 * (v > 110)).getbbox())
    scale = min(size / im.width, size / im.height)
    w, h = max(1, round(im.width * scale)), max(1, round(im.height * scale))
    rgb, cover = shrink(im, (w, h))
    big, over = np.zeros((16, 16, 3)), np.zeros((16, 16))
    y, x = 16 - h, (16 - w) // 2
    big[y : y + h, x : x + w], over[y : y + h, x : x + w] = vivid(rgb, *light), cover
    return big, over


def effects():
    """Four bombs, then four moments of: the fire's centre, across, up and down, its right end and its lower end. The
    four players' differ in their palettes only: dark, a bright tint and nearly white."""
    sheet = Image.open(ART / "fx" / "p1.png").convert("RGBA")
    out = []
    for f in range(4):
        rgb, cover = whole(cell(sheet, f, 4, 256), 16, (1, 1, 1))
        light, blue = rgb.max(-1), rgb[..., 2] - rgb[..., 0]
        p = np.where(cover >= 0.5, 1, 0)
        p = np.where((cover >= 0.4) & (blue > 60), 2, p)
        out.append(np.where((cover >= 0.5) & (light > 150) & (blue < 90) | (light > 235) & (cover > 0.5), 3, p).astype(np.uint8))
    for first, turn in ((4, 0), (8, 0), (8, 90), (12, 0), (12, 270)):
        for k in range(4):
            im = cell(sheet, first + k, 4, 256)
            if turn:
                im = im.rotate(turn)
            rgb, cover = shrink(im, (24, 24))
            middle = slice(4, 20)
            rgb, cover = rgb[middle, middle], np.clip(cover * 1.5, 0, 1)[middle, middle]
            red = rgb[..., 0]       # the white heart has red too
            out.append(np.where(cover >= 0.35, 1 + (cover > 0.55) + ((red > 110) & (cover > 0.55)), 0).astype(np.uint8))
    return out


def cards():
    """The power-ups, as the other versions have them: cards with a bomb, a flame and two arrows."""
    out = []
    for k in range(3):
        im = Image.new("L", (16, 16), 0)
        d = ImageDraw.Draw(im)
        d.rounded_rectangle([0, 0, 15, 15], 3, fill=1, outline=2)
        d.line([3, 15, 12, 15], fill=2)
        if k == 0:
            d.ellipse([4, 5, 11, 12], fill=2)
            d.point([(6, 7), (7, 6), (6, 8), (12, 2), (11, 3), (10, 4)], fill=3)
        elif k == 1:
            d.polygon([(8, 2), (12, 8), (11, 12), (8, 13), (5, 12), (4, 8), (6, 6)], fill=2)
            d.polygon([(8, 7), (10, 10), (8, 12), (6, 10)], fill=3)
        else:
            for x in (4, 8):
                d.line([(x, 4), (x + 3, 7), (x + 3, 8), (x, 11)], fill=3, width=2)
        out.append(np.asarray(im).copy())
    return out


FLOORS = {"rooftop": (14, 16, 40), "alley": (24, 23, 27)}


def arena(name, fx, power):
    """The tiles: the floor's four, the edge's, and then the cells' pictures."""
    floor = np.array(FLOORS[name], float)
    lit, edge, neon = {
        "rooftop": ((24, 28, 66), (88, 84, 140), (60, 220, 255)),
        "alley": ((44, 42, 46), (112, 84, 62), (255, 150, 40)),
    }[name]
    sheet = Image.open(ART / "tiles" / f"{name}.png").convert("RGBA")
    light = (1.9, 1.25, 1.25) if name == "rooftop" else (1.75, 1.35, 1.25)
    pictures = [whole(cell(sheet, f, 5, 216), 16, light) for f in (5, 6, 7, 8, 9, 10, 11, 12, 13)]
    if name == "alley":     # its debris is a white flash at this size: what is left of the burst instead
        rgb, cover = pictures[7]
        pictures[8] = rgb, cover * (np.indices(cover.shape).sum(0) % 2)
    solid = palette(np.concatenate([p[0][p[1] >= 0.5] for p in pictures[:5]]), 3)
    crate = palette(np.concatenate([p[0][p[1] >= 0.5] for p in pictures[5:7]]), 3)
    if name == "rooftop":   # as blue as the ones that stay, in the painting
        pictures[5:] = [(p[0] * (1.45, 0.85, 1), p[1]) for p in pictures[5:]]
        crate = palette(np.concatenate([p[0][p[1] >= 0.5] for p in pictures[5:7]]).clip(0, 255), 3)
    drawn = [np.where(p[1] >= 0.45, indices(p[0], solid if n < 5 else crate), 0) for n, p in enumerate(pictures)]
    # two floors, which alternate, with the marks of wear of the painting
    rng = np.random.default_rng(5)
    floors = []
    for odd in range(2):
        f = np.zeros((16, 16), np.uint8)
        if odd:
            f[(np.indices(f.shape).sum(0) % 2 == 0)] = 1
        for _ in range(5):
            y, x = rng.integers(1, 14, 2)
            f[y, x : x + 2] = 0 if odd else 1
        f[15, :] = f[:, 15] = 0
        floors.append(f)
    # the edge: a ledge with a line of light; its corner, its side and its top
    top = np.zeros((8, 8), np.uint8)
    top[1:7] = 1
    top[2:4] = 2
    top[5] = 3
    side = top.T.copy()
    corner = np.zeros((8, 8), np.uint8)
    corner[1:, 1:] = 1
    corner[2:, 2:] = 2
    corner[4:, 4:] = 1
    corner[5:, 5:] = 0
    corner[5, 5:] = corner[5:, 5] = 3
    edges = [corner, top, side]
    everything = drawn + power + fx
    data(f"{name}_tiles", down(np.concatenate(floors)) + b"".join(tile(e) for e in edges) + bytes(16) + b"".join(down(d) for d in everything), 1, "the floor, its edge, blocks, power-ups, bombs and fire")
    d = to_word(floor)
    table = [[d, to_word(np.array(t) * 0.33), to_word(t), to_word(np.array(t) * 0.25 + 191)] for t in TINTS]
    table += [[d, to_word(lit), to_word(edge), to_word(neon)], [d] + solid, [d] + crate, [d, to_word((70, 70, 90)), to_word((170, 175, 200)), 0x7FFF]]
    words(f"{name}_colours", sum(table, []), "The players' palettes, the floor's, the blocks', those of the blocks that break, and white", bank=1)
    which = [5] * 5 + [6] * 4 + [0, 2, 3]
    row = [coloured(p, table[w]) for p, w in zip(drawn + power, which)]
    scene = [coloured(floors[0], table[4]), coloured(floors[1], table[4])] + row
    more = [coloured(p, table[n % 4]) for n, p in enumerate(fx)]
    lines = [scene + [scene[0]] * 10, more[:24]]
    preview(name, np.concatenate([np.concatenate(l, 1) for l in lines]), 4)


# --- paintings -----------------------------------------------------------------------------------------


def painting(name, rgb, back, bank, comment):
    """A picture with seven of the background's palettes. The last is the text's."""
    h, w = rgb.shape[0] // 8, rgb.shape[1] // 8
    parts = list(rgb.reshape(h, 8, w, 8, 3).transpose(0, 2, 1, 3, 4).reshape(-1, 64, 3))
    colours, group = share(parts, 7, 4)
    bayer = np.array([[0, 2], [3, 1]]) / 4 - 0.375
    rgb = rgb + np.tile(bayer, (h * 4, w * 4))[..., None] * 22
    pixels, shown = np.zeros((h * 8, w * 8), np.uint8), np.zeros(rgb.shape, np.uint8)
    for i, g in enumerate(group):
        y, x = divmod(i, w)
        part = (slice(y * 8, y * 8 + 8), slice(x * 8, x * 8 + 8))
        pixels[part] = indices(rgb[part], colours[g]) - 1
        shown[part] = coloured(pixels[part], colours[g])
    data(f"{name}_tiles", across(pixels), bank, comment)
    words(f"{name}_palettes", group, "The palette of each tile, row by row", "u8", bank)
    words(f"{name}_colours", sum(colours, []) + [to_word(back), to_word((70, 70, 90)), to_word((170, 175, 200)), 0x7FFF], "Its palettes, and the text's", bank=bank)
    preview(name, shown, 4)


def portrait(number, frame, box):
    sheet = Image.open(ART / "players" / f"p{number}.png").convert("RGBA")
    im = cell(sheet, frame, 12, 192)
    im = im.crop(im.getchannel("A").point(lambda v: 255 * (v > 100)).getbbox())
    scale = min((box[0] - 2) / im.width, (box[1] - 2) / im.height)
    im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
    big = Image.new("RGBA", box, (0, 0, 0, 0))
    big.alpha_composite(im, ((box[0] - im.width) // 2, box[1] - 1 - im.height))
    return big


def title():
    im = Image.open(ART / "backgrounds" / "alley.jpg").convert("RGBA")
    im = im.resize((160, 144), Image.LANCZOS, (432, 0, 432 + 1440, 1296))
    im = Image.fromarray((np.asarray(im, float)[..., :3] * 0.5).astype(np.uint8)).convert("RGBA")
    for n in range(4):
        who = portrait(n + 1, 97, (42, 70))
        mask = who.getchannel("A").point(lambda v: 255 * (v > 110))
        black = Image.new("RGBA", who.size, (4, 4, 8, 255))
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                im.paste(black, (n * 39 + dx, 50 + dy), mask)
        im.paste(who, (n * 39, 50), mask)
    logo = neo.logo_picture()
    small = Image.fromarray(np.dstack([logo[0], logo[1] * 255]).clip(0, 255).astype(np.uint8)).resize((156, 40), Image.LANCZOS)
    im.paste(small, (2, 6), small.getchannel("A").point(lambda v: 255 * (v > 110)))
    a = np.asarray(im, float)[..., :3].copy()
    a[120:] = (8, 8, 14)        # where PRESS START goes
    painting("title", vivid(a, 1.15, 1.25, 1.1), (4, 4, 12), 1, "the title's screen, 160x144")


def winners():
    for n in range(1, 5):
        a = np.asarray(portrait(n, 98, (80, 104)), float)
        rgb = np.where(a[..., 3:] >= 128, vivid(a[..., :3], 1.25, 1.25, 1.1), np.array([10, 8, 24.0]))
        painting(f"win{n}", rgb, (10, 8, 24), 4, f"{NAMES[n - 1]} cheering, 80x104")


# --- text --------------------------------------------------------------------------------------------


def text():
    """Letters of 8x16, two tiles each: the demo's can't be told apart at this size, so these are the assembler's own
    for the Neo Geo, taller, with a light, a body and a shadow. Then an empty one, and the four heads, four tiles each."""
    own = (neo.ROOT / "crates" / "necroassembler" / "src" / "platform" / "neogeo_font.bin").read_bytes()
    out, shown = b"", []
    for c in neo.GLYPHS[:37] + ": ":
        small = np.zeros((8, 8), bool)
        for y in range(8):
            for pair, x in ((0, 4), (1, 6), (2, 0), (3, 2)):
                b = own[ord(c) * 32 + pair * 8 + y]
                small[y, x : x + 2] = b & 15, b >> 4
        lines = [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]
        body = np.zeros((16, 8), np.uint8)
        body[1:15] = small[lines] * np.where(np.arange(14) < 7, 3, 2)[:, None]
        shade = np.zeros_like(body)
        shade[1:, 1:] = body[:-1, :-1] > 0
        pixels = np.where(body > 0, body, shade)
        out += down(pixels)
        shown.append(pixels)
    data("text_tiles", out + b"".join(down(h) for h in heads()), 1, "letters of 8x16, and the players' heads")
    preview("text", np.array([[14, 16, 40], [60, 60, 90], [170, 175, 200], [255, 255, 255]], np.uint8)[np.concatenate(shown, 1)], 4)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    art.append("// Bomberpunk's pictures for the Game Boy Color. Made by tools/bomberpunk_gameboy_assets.py from the art of")
    art.append("// Battleroom's demo: don't edit.")
    art.append("")
    players()
    fx, power = effects(), cards()
    for name in ("rooftop", "alley"):
        arena(name, fx, power)
    text()
    title()
    winners()
    (OUT / "art.ghoul").write_text("\n".join(art + [""] + rest) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {OUT}: {sum(f.stat().st_size for f in OUT.iterdir()) // 1024} KB")


main()
