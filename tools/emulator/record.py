#!/usr/bin/env python3
"""Assembles a program and records MAME running it to an AVI file.

    python3 tools/emulator/record.py --necro target/release/necro -t amiga \
        examples/amiga/copper.s -o copper.avi --seconds 20

Amiga and PlayStation programs are started by the stand-in Kickstart and BIOS in
tests/emulator/support (amiga_boot.s, psx_bios.s), as in the emulator tests; the other platforms run as cartridges (the GBA with the stand-in BIOS
in tests/emulator/support/gba_bios.s).
"""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.dirname(__file__))
from run_tests import EXT, ROOT, build_roms, build_support  # noqa: E402

DRIVERS = {"amiga": "a500 -bios kick13", "psx": "psu", "genesis": "genesis", "nes": "nes", "sms": "sms", "gameboy": "gameboy", "gba": "gba"}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("-t", "--target", required=True, choices=sorted(DRIVERS))
    ap.add_argument("-o", "--output", required=True, help="AVI file to write")
    ap.add_argument("--seconds", type=int, default=20, help="emulated seconds to record")
    ap.add_argument("source")
    args = ap.parse_args()
    necro = os.path.abspath(args.necro)
    with tempfile.TemporaryDirectory() as tmp:
        rompath = os.path.join(tmp, "roms")
        build_roms(necro, rompath)
        if args.target in ("amiga", "psx"):
            program = os.path.join(tmp, "program.exe")
            media = []
        else:
            program = os.path.join(tmp, "program" + EXT.get(args.target, ".bin"))
            media = ["-cart", program]
        subprocess.run([necro, "-t", args.target, "-o", program, args.source], check=True)
        if args.target == "amiga":
            build_support(necro, "68000", "amiga_boot.s", os.path.join(rompath, "a500", "315093-02.u2"), include=tmp)
        if args.target == "psx":
            build_support(necro, "mips", "psx_bios.s", os.path.join(rompath, "psu", "ps-20a.bin"), include=tmp)
        if args.target == "gba":
            build_support(necro, "arm", "gba_bios.s", os.path.join(rompath, "gba", "gba.bin"))
        snap = os.path.join(tmp, "snap")
        cmd = ["mame", *DRIVERS[args.target].split(), "-rompath", rompath, *media, "-video", "none",
               "-sound", "none", "-nothrottle", "-skip_gameinfo", "-seconds_to_run", str(args.seconds),
               "-snapshot_directory", snap, "-aviwrite", "movie.avi"]
        subprocess.run(cmd, check=False, timeout=600)
        shutil.copy(os.path.join(snap, "movie.avi"), args.output)
    print(f"wrote {args.output}")


if __name__ == "__main__":
    main()
