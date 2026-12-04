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
import glob
import shutil
import signal
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(__file__))
from run_tests import EXT, ROOT, build_roms, build_support  # noqa: E402

DRIVERS = {"amiga": "a500 -bios kick13", "psx": "psu", "genesis": "genesis", "nes": "nes", "sms": "sms", "gameboy": "gameboy", "gba": "gba"}
DOLPHIN = ("gamecube", "wii")


def record_dolphin(dol, seconds, output, tmp):
    """Runs a DOL in Dolphin until it has played `seconds` of sound, then joins the frame and
    sound dumps into `output`."""
    user, home = os.path.join(tmp, "dolphin"), os.path.join(tmp, "home")
    os.makedirs(user)
    os.makedirs(home)
    # Dolphin only draws into a window: give it a virtual screen
    xvfb = subprocess.Popen(["Xvfb", "-displayfd", "1", "-screen", "0", "1280x720x24", "-nolisten", "tcp"],
                            stdout=subprocess.PIPE, text=True)
    display = ":" + xvfb.stdout.readline().strip()
    cmd = ["dolphin-emu-nogui", "-u", user, "-p", "x11", "-v", "OGL",
           # one thread for CPU and GPU, so the picture keeps in step with the sound
           "-C", "Dolphin.Core.CPUThread=False", "-C", "Dolphin.Core.EmulationSpeed=0",
           "-C", "Dolphin.Movie.DumpFrames=True", "-C", "Dolphin.Movie.DumpFramesSilent=True",
           "-C", "Dolphin.DSP.DumpAudio=True", "-C", "Dolphin.DSP.DumpAudioSilent=True",
           "-C", "Dolphin.DSP.Backend=No Audio Output", "-e", dol]
    env = dict(os.environ, HOME=home, DISPLAY=display)
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    dumps = os.path.join(user, "Dump")

    def biggest(pattern):
        files = glob.glob(os.path.join(dumps, pattern))
        return max(files, key=os.path.getsize) if files else None

    try:
        # the sound is dumped as it is made, 48000 stereo 16-bit samples a second
        deadline = time.time() + 600
        while time.time() < deadline and p.poll() is None:
            wav = biggest(os.path.join("Audio", "*dspdump*.wav"))
            if wav and os.path.getsize(wav) > 44 + (seconds + 1) * 48000 * 4:
                break
            time.sleep(0.5)
        p.send_signal(signal.SIGINT)  # stops cleanly, closing the dumps
        p.wait(timeout=60)
    finally:
        if p.poll() is None:
            p.kill()
        xvfb.kill()
    video = biggest(os.path.join("Frames", "*.avi"))
    audio = biggest(os.path.join("Audio", "*dspdump*.wav"))
    if not video or not audio:
        sys.exit("Dolphin dumped no picture or no sound")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", video, "-i", audio, "-t", str(seconds),
                    "-c:v", "copy", "-c:a", "copy", output], check=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("-t", "--target", required=True, choices=sorted([*DRIVERS, *DOLPHIN]))
    ap.add_argument("-o", "--output", required=True, help="AVI file to write")
    ap.add_argument("--seconds", type=int, default=20, help="emulated seconds to record")
    ap.add_argument("source")
    args = ap.parse_args()
    necro = os.path.abspath(args.necro)
    with tempfile.TemporaryDirectory() as tmp:
        if args.target in DOLPHIN:
            program = os.path.join(tmp, "program.dol")
            subprocess.run([necro, "-t", args.target, "-o", program, args.source], check=True)
            record_dolphin(program, args.seconds, args.output, tmp)
            print(f"wrote {args.output}")
            return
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
