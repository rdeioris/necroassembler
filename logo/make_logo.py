"""Generates the necroassembler logo: a pixel skull fused with a DIP chip.

Outputs (next to this script):
  necroassembler-mark.svg   square icon (favicon / app icon)
  necroassembler-logo.svg   icon + wordmark, horizontal
  *.png previews rendered with Pillow
"""
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent

BG = "#10140f"      # near-black, slightly green
BONE = "#e9e4cf"    # bone
SHADE = "#b9b39a"   # bone shadow
PIN = "#8a8f86"     # chip legs
GLOW = "#7dff4f"    # necro phosphor green

# 14x14 skull. X = bone, s = shade, g = glowing eye pixel, . = empty
SKULL = [
    "....XXXXXX....",
    "..XXXXXXXXXX..",
    ".XXXXXXXXXXXX.",
    "XXXXXXXXXXXXXs",
    "XXXXXXXXXXXXXs",
    "XX....XX....Xs",
    "XX.gg.XX.gg.Xs",
    "XX.gg.XX.gg.Xs",
    "XX....XX....Xs",
    "XXXXXX..XXXXXs",
    ".XXXXX..XXXXs.",
    "..XXXXXXXXXs..",
    "..X.X.XX.X.X..",
    "..XXXXXXXXXX..",
]
# DIP legs: rows of the skull where a 2px leg sticks out on both sides
PIN_ROWS = (3, 5, 7, 9)

GRID = 20          # mark canvas is 20x20 pixels
OX, OY = 3, 3      # skull offset inside the mark


def pixels():
    """Yields (x, y, colour) for every lit pixel of the mark."""
    for y, row in enumerate(SKULL):
        for x, c in enumerate(row):
            colour = {"X": BONE, "s": SHADE, "g": GLOW}.get(c)
            if colour:
                yield OX + x, OY + y, colour
    for r in PIN_ROWS:
        for dx in (-2, -1):
            yield OX + dx, OY + r, PIN
        for dx in (14, 15):
            yield OX + dx, OY + r, PIN


def rects(px, ox=0, oy=0):
    return "\n".join(
        f'    <rect x="{x * px + ox}" y="{y * px + oy}" width="{px}" height="{px}" fill="{c}"/>'
        for x, y, c in pixels()
    )


def glow_filter():
    return (
        '  <defs>\n'
        '    <filter id="glow" x="-50%" y="-50%" width="200%" height="200%">\n'
        '      <feGaussianBlur stdDeviation="6" result="b"/>\n'
        '      <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>\n'
        '    </filter>\n'
        '  </defs>\n'
    )


def eye_glow(px, ox=0, oy=0):
    # soft halo behind the eyes only
    out = []
    for x, y, c in pixels():
        if c == GLOW:
            out.append(f'    <rect x="{x * px + ox}" y="{y * px + oy}" width="{px}" height="{px}" fill="{GLOW}"/>')
    return '  <g filter="url(#glow)" opacity="0.9">\n' + "\n".join(out) + "\n  </g>\n"


def mark_svg(px=16):
    size = GRID * px
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" width="{size}" height="{size}" '
        f'shape-rendering="crispEdges">\n'
        + glow_filter()
        + f'  <rect width="{size}" height="{size}" rx="{px * 2}" fill="{BG}"/>\n'
        + "  <g>\n" + rects(px) + "\n  </g>\n"
        + eye_glow(px)
        + "</svg>\n"
    )


def logo_svg(px=8):
    mark = GRID * px
    width = mark + 690
    font = "'JetBrains Mono','Fira Code','IBM Plex Mono',Consolas,monospace"
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {mark}" width="{width}" height="{mark}" '
        f'shape-rendering="crispEdges">\n'
        + glow_filter()
        + f'  <rect width="{width}" height="{mark}" rx="{px * 2}" fill="{BG}"/>\n'
        + "  <g>\n" + rects(px) + "\n  </g>\n"
        + eye_glow(px)
        + f'  <text x="{mark + 10}" y="{mark * 0.60}" font-family="{font}" font-size="72" font-weight="700" '
          f'letter-spacing="-1" shape-rendering="auto">'
          f'<tspan fill="{GLOW}">necro</tspan><tspan fill="{BONE}">assembler</tspan></text>\n'
        + f'  <text x="{mark + 14}" y="{mark * 0.60 + 40}" font-family="{font}" font-size="22" fill="{PIN}" '
          f'shape-rendering="auto">assemblers for dead silicon</text>\n'
        + "</svg>\n"
    )


def mark_png(px, path):
    img = Image.new("RGB", (GRID * px, GRID * px), BG)
    d = ImageDraw.Draw(img)
    for x, y, c in pixels():
        d.rectangle([x * px, y * px, (x + 1) * px - 1, (y + 1) * px - 1], fill=c)
    img.save(path)


if __name__ == "__main__":
    (HERE / "necroassembler-mark.svg").write_text(mark_svg(), encoding="utf-8")
    (HERE / "necroassembler-logo.svg").write_text(logo_svg(), encoding="utf-8")
    mark_png(16, HERE / "necroassembler-mark-320.png")
    mark_png(1, HERE / "necroassembler-mark-20.png")
    print("ok")
