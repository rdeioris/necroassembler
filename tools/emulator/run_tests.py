#!/usr/bin/env python3
"""Assemble the programs in tests/emulator/<platform>/*.s, run them in MAME and check memory.

Runs inside the `necro-tools` Docker image:

    python3 tools/emulator/run_tests.py --necro target/x86_64-unknown-linux-musl/release/necro

Each test file declares, in comments at the top:

    ; PLATFORM gameboy          necroassembler target
    ; DRIVER gameboy            MAME system name
    ; FRAMES 60                 frames to run before reading memory
    ; EXPECT $C000 29 B1 ...    bytes expected at an address of the main CPU (repeatable)
    ; BOOT 68000 amiga_boot.s a500/315093-02.u2
                                assemble the test to program.exe, then build this ROM (for the
                                given CPU) from tests/emulator/support with it and run without
                                a cartridge
"""

import argparse
import glob
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

EXT = {"gameboy": ".gb", "nes": ".nes", "sms": ".sms", "genesis": ".md", "gba": ".gba"}

LUA = """
local frames = 0
local checks = {CHECKS}
sub = emu.add_machine_frame_notifier(function()
    frames = frames + 1
    if frames == {FRAMES} then
        local mem = manager.machine.devices[":maincpu"].spaces["program"]
        for _, c in ipairs(checks) do
            local out = {}
            for i = 0, c[2] - 1 do
                out[#out + 1] = string.format("%02X", mem:read_u8(c[1] + i))
            end
            print(string.format("MEM %04X %s", c[1], table.concat(out, " ")))
        end
        manager.machine:exit()
    end
end)
"""


def parse_header(path):
    meta = {"expect": []}
    for line in open(path):
        m = re.match(r";\s*(PLATFORM|DRIVER|FRAMES|EXPECT|BOOT|BIOS)\s+(.*)", line)
        if not m:
            continue
        key, value = m.group(1), m.group(2).strip()
        if key == "EXPECT":
            addr, *data = value.split()
            meta["expect"].append((int(addr.lstrip("$"), 16), [int(b, 16) for b in data]))
        else:
            meta[key.lower()] = value
    return meta


def build_roms(necro, rompath):
    """System ROMs MAME needs, built from our own sources."""
    os.makedirs(os.path.join(rompath, "gameboy"), exist_ok=True)
    # ROMs of controllers the tests do not use (Amiga keyboard, PlayStation CD-ROM): empty
    # ones will do
    empty = [("a500", "6570-036", 2048), ("a500kbd_us", "6570-036", 2048), ("psu", "ram.ic304", 1024),
             ("psu", "scea.ic304", 16384), ("psu", "test.ic304", 512), ("psx_cd", "424660.bin", 16896)]
    for d, name, size in empty:
        os.makedirs(os.path.join(rompath, d), exist_ok=True)
        with open(os.path.join(rompath, d, name), "wb") as f:
            f.write(bytes(size))
    subprocess.run([necro, "-t", "gameboy", "-o", os.path.join(rompath, "gameboy", "dmg_boot.bin"),
                    os.path.join(ROOT, "tests", "emulator", "support", "dmg_boot.s")], check=True)


def build_support(necro, target, src, dest, include=None):
    """Assembles a system ROM from tests/emulator/support."""
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    support = os.path.join(ROOT, "tests", "emulator", "support", src)
    args = ["-I", include] if include else []
    return subprocess.run([necro, "-t", target, *args, "-o", dest, support], capture_output=True, text=True)


def run_test(necro, path, rompath, tmp):
    meta = parse_header(path)
    boot = meta.get("boot", "").split()
    if boot:
        rom = os.path.join(tmp, "program.exe")
    else:
        rom = os.path.join(tmp, os.path.basename(path) + EXT.get(meta["platform"], ".bin"))
    r = subprocess.run([necro, "-t", meta["platform"], "-o", rom, path], capture_output=True, text=True)
    if r.returncode != 0:
        return False, "assembly failed:\n" + r.stderr
    if boot:
        target, src, dest = boot if len(boot) == 3 else ["68000", *boot]
        r = build_support(necro, target, src, os.path.join(rompath, dest), include=tmp)
        if r.returncode != 0:
            return False, "boot ROM assembly failed:\n" + r.stderr
    bios = meta.get("bios", "").split()
    if bios:
        # a system ROM built from our own source; the program still goes in as a cartridge
        target, src, dest = bios
        r = build_support(necro, target, src, os.path.join(rompath, dest))
        if r.returncode != 0:
            return False, "BIOS assembly failed:\n" + r.stderr
    checks = ", ".join(f"{{{a}, {len(d)}}}" for a, d in meta["expect"])
    lua = os.path.join(tmp, "check.lua")
    with open(lua, "w") as f:
        f.write(LUA.replace("{CHECKS}", "{" + checks + "}").replace("{FRAMES}", meta.get("frames", "60")))
    media = [] if boot else ["-cart", rom]
    cmd = ["mame", *meta["driver"].split(), "-rompath", rompath, *media, "-video", "none", "-sound", "none",
           "-nothrottle", "-skip_gameinfo", "-seconds_to_run", "60", "-autoboot_script", lua]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    got = {}
    for line in r.stdout.splitlines():
        m = re.match(r"MEM ([0-9A-F]+) (.*)", line)
        if m:
            got[int(m.group(1), 16)] = [int(b, 16) for b in m.group(2).split()]
    problems = []
    for addr, data in meta["expect"]:
        actual = got.get(addr)
        if actual != data:
            fmt = lambda bs: " ".join(f"{b:02X}" for b in bs) if bs is not None else "(not read)"
            problems.append(f"  ${addr:04X}: expected {fmt(data)}\n          got      {fmt(actual)}")
    if problems:
        tail = "\n".join(l for l in (r.stdout + r.stderr).splitlines() if "ALSA" not in l)[-1500:]
        return False, "\n".join(problems) + "\n  mame output:\n" + tail
    return True, ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("tests", nargs="*")
    args = ap.parse_args()
    necro = os.path.abspath(args.necro)
    tests = args.tests or sorted(glob.glob(os.path.join(ROOT, "tests", "emulator", "*", "*.s")))
    tests = [t for t in tests if "/support/" not in t.replace("\\", "/")]
    os.environ.setdefault("HOME", tempfile.gettempdir())
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        rompath = os.path.join(tmp, "roms")
        build_roms(necro, rompath)
        for t in tests:
            ok, msg = run_test(necro, t, rompath, tmp)
            print(f"{'PASS' if ok else 'FAIL'} {os.path.relpath(t, ROOT)}")
            if not ok:
                print(msg)
                failed += 1
    print(f"{len(tests) - failed}/{len(tests)} passed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
