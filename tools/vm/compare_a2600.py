#!/usr/bin/env python3
"""The Atari 2600 (compare.py --target atari2600, or run directly with the same arguments):

    python3 tools/vm/compare_a2600.py --necro target/release/necro --vm target/release/necro-vm \\
        [--frames 60] [--picture --out DIR] [--wav] [--keep DIR] tests/vm/atari2600/positions.s

Runs the cartridge for --frames frames from power-on in necro-vm (`necro-vm atari2600`) and in
MAME's a2600 driver (tools/vm/a2600_mame.lua; MAME's 2600 needs no BIOS), and compares the RIOT's
128 bytes of RAM. The tests/vm/atari2600 programs store their measurements in RAM and end in a loop
with $A5 at $80 (common.inc), so the frame they are stopped on doesn't matter; for them a RAM
difference fails, except the KNOWN_A2600_MAME_DIFFERENCES, and so does a side that didn't finish.
An example's differences are reported. --picture compares the last frame (MAME's snapshot with
necro-vm's --dump-frame, colour for colour; MAME crops its picture, so only the overlap is
compared); --wav correlates the two sides' audio. Both are reports.

It lives apart from compare.py, which hands --target atari2600 to `cli` here, and borrows its
helpers.
"""

import argparse
import contextlib
import os
import subprocess
import sys
import tempfile

from compare import (HERE, byte_differences, compare_pictures, known_words, png_read, png_write, ppm_read,
                     report_audio, run)

A2600_FRAMES = 60
A2600_DONE = 0x00               # $80, the first byte of the RAM dump

# RAM where MAME is known to differ from necro-vm, by program: (source file name, ranges of offsets
# into the 128 bytes (end excluded), the number of bytes that differ there, why and the reference
# that decides it). Listed, not a failure; but a different number of bytes is.
KNOWN_A2600_MAME_DIFFERENCES = [
    ("positions.s", [(0x3D, 0x3E)], 1,
     "an HMOVE written in cycle 17 moves a pixel less here than in MAME: the compares start a fixed 10 clocks "
     "after the write here, on the line's 4-clock phase in the hardware (timing::HMOVE_FIRST_COMPARE)"),
    ("rsync.s", [(0x05, 0x06)], 1,
     "after an RSYNC a WSYNC waits for the restarted line's end here (Towers: RDY returns at the next HBLANK), "
     "for MAME's fixed line's end in MAME"),
    ("riot.s", [(0x01, 0x40)], 36,
     "MAME's timer is 2 cycles ahead from the write (a TIM1T = 3 read 4 cycles after the write reads FD there, "
     "FF here), and 2 more after the first INTIM read past the underflow; here the first decrement ends the "
     "write's cycle, then one each interval (timing::TIMER_FIRST_DECREMENT)"),
    ("collisions.s", [(0x13, 0x14)], 1,
     "P0 under an HMOVE's comb: MAME latches its collision with the playfield, here the object counters don't "
     "run in the late HBLANK (Towers) and the player isn't output under the comb"),
    ("collisions.s", [(0x21, 0x29)], 8,
     "objects drawn with VBLANK on: MAME latches no collisions, here VBLANK blanks only the colour"),
]


def a2600_report(vm, mame, diffs, limit=48):
    """The bytes at offsets `diffs` (the first `limit`) as lines of "addr necro-vm/MAME" pairs, 8 to a line."""
    diffs = diffs[:limit]
    return ["  " + "  ".join(f"{0x80 + i:02X} {vm[i]:02X}/{mame[i]:02X}" for i in diffs[k:k + 8])
            for k in range(0, len(diffs), 8)]


def align(ours, theirs):
    """The overlap of two pictures of one frame, MAME's being cropped differently (its snapshot has
    HBLANK's edges and starts some lines into necro-vm's frame): the offset of `ours` in `theirs` is the
    one (within 24 pixels and 80 lines) where the most pixels are both off the picture's most common
    colour, less those where only one is, compared on every other line. Returns the two pictures cut to the overlap."""
    import collections

    def mask(img):
        common = collections.Counter(p for row in img for p in row).most_common(1)[0][0]
        return [[p != common for p in row] for row in img]

    ma, mb = mask(ours), mask(theirs)
    best = (None, 0, 0)
    for dy in range(-80, 81):
        for dx in range(-24, 25):
            rows = range(max(0, -dy), min(len(ma), len(mb) - dy), 2)
            cols = range(max(0, -dx), min(len(ma[0]), len(mb[0]) - dx))
            pairs = [(ma[y][x], mb[y + dy][x + dx]) for y in rows for x in cols]
            score = sum(a and b for a, b in pairs) - sum(a != b for a, b in pairs)
            if best[0] is None or score > best[0]:
                best = (score, dx, dy)
    _, dx, dy = best
    rows = range(max(0, -dy), min(len(ours), len(theirs) - dy))
    cols = slice(max(0, -dx), min(len(ours[0]), len(theirs[0]) - dx))
    return ([ours[y][cols] for y in rows], [theirs[y + dy][cols.start + dx:cols.stop + dx] for y in rows], dx, dy)


def a2600_finished(ram):
    """The program reached common.inc's finish: $A5 at $80."""
    return len(ram) > A2600_DONE and ram[A2600_DONE] == 0xA5


def parse_args(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("--vm", required=True)
    ap.add_argument("--frames", type=int, default=A2600_FRAMES)
    ap.add_argument("--wav", action="store_true", help="also record both sides' audio and report their correlation")
    ap.add_argument("--target", choices=["atari2600"], default="atari2600")
    ap.add_argument("--picture", action="store_true", help="also compare MAME's picture with necro-vm's")
    ap.add_argument("--out", help="where --picture writes its PNGs (default: the work directory)")
    ap.add_argument("--keep", help="work in this directory and keep it (the ROM, the dumps, the script)")
    ap.add_argument("program")
    return ap.parse_args(argv)


def main(args):
    program = os.path.basename(args.program)
    strict = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with (contextlib.nullcontext(args.keep) if args.keep else tempfile.TemporaryDirectory()) as tmp:
        tmp = os.path.abspath(tmp)
        rom = os.path.join(tmp, "program.bin")
        run([os.path.abspath(args.necro), "-t", "atari2600", "-o", rom, args.program])

        vm_ram, vm_ppm, vm_wav = (os.path.join(tmp, n) for n in ("vm.bin", "vm.ppm", "vm.wav"))
        cmd = [os.path.abspath(args.vm), "atari2600", rom, "--frames", str(args.frames), "--ram", vm_ram]
        if args.picture:
            cmd += ["--dump-frame", vm_ppm]
        if args.wav:
            cmd += ["--wav", vm_wav]
        r = run(cmd)
        if r.stderr:
            print(r.stderr.strip())

        mame_ram, mame_wav, snap = (os.path.join(tmp, n) for n in ("mame.bin", "mame.wav", "snap"))
        lua = os.path.join(tmp, "a2600.lua")
        script = open(os.path.join(HERE, "a2600_mame.lua")).read()
        open(lua, "w").write(script.replace("{FRAMES}", str(args.frames)).replace("{OUT}", mame_ram)
                             .replace("{SNAPSHOT}", "true" if args.picture else "false"))
        sound = ["-wavwrite", mame_wav, "-samplerate", "44100"] if args.wav else []
        subprocess.run(["mame", "a2600", "-cart", rom, "-video", "none", "-sound", "none", *sound, "-nothrottle",
                        "-skip_gameinfo", "-seconds_to_run", str(args.frames // 60 + 30), "-snapshot_directory",
                        snap, "-autoboot_script", lua], capture_output=True, text=True, timeout=1800)
        if not os.path.exists(mame_ram):
            print("MAME wrote no RAM: check tools/vm/a2600_mame.lua with `mame a2600 -cart ROM -autoboot_script`")
            return 1

        a, b = open(vm_ram, "rb").read(), open(mame_ram, "rb").read()
        ok = True
        if strict:
            for name, ram in (("necro-vm", a), ("MAME", b)):
                if not a2600_finished(ram):
                    print(f"{name}: the program didn't finish in {args.frames} frames ($80 is not A5)")
                    ok = False
        entries = [(ranges, count, why) for p, ranges, count, why in KNOWN_A2600_MAME_DIFFERENCES
                   if strict and p == program]
        diffs, held = known_words(byte_differences(a, b), entries, 0, "known MAME difference (not a failure)",
                                  "known MAME difference changed", unit="byte")
        ok = ok and held
        if diffs:
            print(f"RAM differs in {len(diffs)} bytes (address necro-vm/MAME):")
            print("\n".join(a2600_report(a, b, diffs)))
            ok = ok and not strict
        else:
            print("RAM matches")

        if args.picture:
            out = args.out or tmp
            os.makedirs(out, exist_ok=True)
            shots = sorted(os.path.join(dp, f) for dp, _, fs in os.walk(snap) for f in fs if f.endswith(".png"))
            if not shots:
                print("picture: MAME wrote no snapshot")
            else:
                w, h, theirs = png_read(shots[-1])
                _, _, ours = ppm_read(vm_ppm)
                ours, theirs, dx, dy = align(ours, theirs)
                n, diff = compare_pictures(ours, theirs)
                png_write(os.path.join(out, "necro-vm.png"), ours)
                png_write(os.path.join(out, "mame.png"), theirs)
                png_write(os.path.join(out, "difference.png"), diff)
                print(f"picture: {n} of {len(ours) * len(ours[0])} pixels differ from MAME's {w}x{h} snapshot, "
                      f"necro-vm's frame at ({dx}, {dy}) in it (report only; PNGs in {out})")
        if args.wav:
            report_audio(vm_wav, mame_wav)
    return 0 if ok else 1


def cli():
    """The command line's run: compare.py --target atari2600 comes here."""
    return main(parse_args())


if __name__ == "__main__":
    sys.exit(cli())
