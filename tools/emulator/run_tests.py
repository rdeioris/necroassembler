#!/usr/bin/env python3
"""Assemble the programs in tests/emulator/<platform>/*.s, run them in MAME or Dolphin and check
memory.

Runs inside the `necro-tools` Docker image (Dolphin needs a larger /dev/shm). MS-DOS programs
run in DOSBox:

    docker run --shm-size=1g ... python3 tools/emulator/run_tests.py --necro target/release/necro

Each test file declares, in comments at the top:

    ; PLATFORM gameboy          necroassembler target
    ; DRIVER gameboy            MAME system name
    ; FRAMES 60                 frames to run before reading memory
    ; SECONDS 2                 with DRIVER dolphin: seconds to run before reading memory
    ; EXPECT $C000 29 B1 ...    bytes expected at an address of the main CPU (repeatable); with
                                DRIVER dosbox, at an offset of the RESULT.BIN the program writes
    ; BOOT 68000 amiga_boot.s a500/315093-02.u2
                                assemble the test to program.exe, then build this ROM (for the
                                given CPU) from tests/emulator/support with it and run without
                                a cartridge
    ; BIOS openbios | both      PlayStation: run under OpenBIOS (build/bios/openbios.bin, from
                                tools/bios/build-openbios.sh) as MAME's BIOS, with the program
                                side-loaded by the Lua script at the shell; "both" also runs it as
                                BOOT/BIOS say. Skipped when OpenBIOS hasn't been built.
"""

import argparse
import glob
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

EXT = {"gameboy": ".gb", "nes": ".nes", "sms": ".sms", "genesis": ".md", "gba": ".gba", "gamecube": ".dol", "dos": ".com", "snes": ".sfc", "saturn": ".bin"}

OPENBIOS = os.path.join(ROOT, "build", "bios", "openbios.bin")
# OpenBIOS takes about 3 seconds to boot to the shell
OPENBIOS_BOOT_FRAMES = 180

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


# MAME's own quickload hook never fires under OpenBIOS (it waits for the Sony BIOS's way into the
# shell), so the program is side-loaded here: on the first frame from {LOAD} on that ends with the
# PC in the shell (80030000h and up), this copies the PS-X EXE into RAM and jumps to it, as the
# kernel's Exec would.
LUA_SIDELOAD = """
local f = assert(io.open("{EXE}", "rb"))
local exe = f:read("a")
f:close()
assert(exe:sub(1, 8) == "PS-X EXE", "not a PS-X EXE")
local entry, gp, load, size = string.unpack("<I4I4I4I4", exe, 0x11)
size = math.min(size, #exe - 0x800)
local base, off = string.unpack("<I4I4", exe, 0x31)
local frames = 0
local loaded = false
local checks = {CHECKS}
sub = emu.add_machine_frame_notifier(function()
    frames = frames + 1
    local cpu = manager.machine.devices[":maincpu"]
    local mem = cpu.spaces["program"]
    local pc = cpu.state["pc"].value
    if not loaded and frames >= {LOAD} and pc >= 0x80030000 and pc < 0x80100000 then
        loaded = true
        print("SIDELOAD")
        for i = 0, size - 1 do
            mem:write_u8(load + i, exe:byte(0x801 + i))
        end
        cpu.state["gp"].value = gp
        if base ~= 0 then
            cpu.state["sp"].value = base + off
            cpu.state["fp"].value = base + off
        end
        cpu.state["delayr"].value = 0
        cpu.state["pc"].value = entry
    end
    if frames == {FRAMES} then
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
        m = re.match(r"[;#]\s*(PLATFORM|DRIVER|FRAMES|SECONDS|EXPECT|BOOT|BIOS)\s+(.*)", line)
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
             ("psu", "scea.ic304", 16384), ("psu", "test.ic304", 512), ("psx_cd", "424660.bin", 16896),
             # the Saturn's CD block (an SH-1 with its firmware) and the other BIOS of the set
             ("saturn", "cdb105.bin", 65536), ("saturn", "cdb106.bin", 65536), ("saturn", "ygr022.bin", 65536),
             ("satcdb", "cdb105.bin", 65536), ("satcdb", "cdb106.bin", 65536), ("satcdb", "ygr022.bin", 65536),
             ("saturn", "sega_100a.bin", 524288),
             # the rest of the Game Boy Color's, over the cartridge's header: ours never gets there
             ("gbcolor", "gbc_boot.2", 1792)]
    for d, name, size in empty:
        os.makedirs(os.path.join(rompath, d), exist_ok=True)
        with open(os.path.join(rompath, d, name), "wb") as f:
            f.write(bytes(size))
    os.makedirs(os.path.join(rompath, "gbcolor"), exist_ok=True)
    for d, name in (("gameboy", "dmg_boot.bin"), ("gbcolor", "gbc_boot.1")):
        subprocess.run([necro, "-t", "gameboy", "-o", os.path.join(rompath, d, name),
                        os.path.join(ROOT, "tests", "emulator", "support", name.split(".")[0] + ".s")], check=True)


def build_support(necro, target, src, dest, include=None):
    """Assembles a system ROM from tests/emulator/support."""
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    support = os.path.join(ROOT, "tests", "emulator", "support", src)
    args = ["-I", include] if include else []
    return subprocess.run([necro, "-t", target, *args, "-o", dest, support], capture_output=True, text=True)


def bios_modes(meta):
    """How to run a test: under its own BOOT/BIOS ROMs ("own"), OpenBIOS, or both. Raises
    ValueError for a one-word `; BIOS` value it doesn't know."""
    word = meta.get("bios", "").split()
    if len(word) == 1:
        modes = {"openbios": ["openbios"], "both": ["own", "openbios"]}
        if word[0] not in modes:
            raise ValueError(f"; BIOS {word[0]}: expected openbios, both, or a target, source and ROM name")
        return modes[word[0]]
    return ["own"]


def run_openbios(necro, path, rompath, tmp, meta):
    """The program as an EXE, side-loaded by a Lua script once OpenBIOS reaches its shell."""
    if not os.path.exists(OPENBIOS):
        return None, "build/bios/openbios.bin is missing: tools/bios/build-openbios.sh builds it"
    exe = os.path.join(tmp, "program.exe")
    r = subprocess.run([necro, "-t", meta["platform"], "-o", exe, path], capture_output=True, text=True)
    if r.returncode != 0:
        return False, "assembly failed:\n" + r.stderr
    bios_dir = os.path.join(tmp, "openbios-roms")
    os.makedirs(os.path.join(bios_dir, "psu"), exist_ok=True)
    shutil.copy(OPENBIOS, os.path.join(bios_dir, "psu", "ps-20a.bin"))
    frames = int(meta.get("frames", "60")) + OPENBIOS_BOOT_FRAMES
    checks = ", ".join(f"{{{a}, {len(d)}}}" for a, d in meta["expect"])
    lua = os.path.join(tmp, "check.lua")
    with open(lua, "w") as f:
        f.write(LUA_SIDELOAD.replace("{CHECKS}", "{" + checks + "}").replace("{FRAMES}", str(frames))
                .replace("{LOAD}", str(OPENBIOS_BOOT_FRAMES)).replace("{EXE}", exe))
    cmd = ["mame", *meta["driver"].split(), "-rompath", bios_dir + ";" + rompath,
           "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo", "-seconds_to_run", "90",
           "-autoboot_script", lua]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    got = {}
    for line in r.stdout.splitlines():
        m = re.match(r"MEM ([0-9A-F]+) (.*)", line)
        if m:
            got[int(m.group(1), 16)] = [int(b, 16) for b in m.group(2).split()]
    if "SIDELOAD" not in r.stdout.split():
        return False, "never reached the shell: the program was not side-loaded\n" + (r.stdout + r.stderr)[-1500:]
    return compare(meta, got, r.stdout + r.stderr)


def run_test(necro, path, rompath, tmp, mode="own"):
    meta = parse_header(path)
    if mode == "openbios":
        return run_openbios(necro, path, rompath, tmp, meta)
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
    if len(bios) == 3:
        # a system ROM built from our own source; the program still goes in as a cartridge
        target, src, dest = bios
        r = build_support(necro, target, src, os.path.join(rompath, dest))
        if r.returncode != 0:
            return False, "BIOS assembly failed:\n" + r.stderr
    if meta["driver"] == "dolphin":
        got, log = run_dolphin(rom, meta, tmp)
        return compare(meta, got, log)
    if meta["driver"] == "dosbox":
        got, log = run_dosbox(rom, meta, tmp)
        return compare(meta, got, log)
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
    return compare(meta, got, r.stdout + r.stderr)


def compare(meta, got, log):
    problems = []
    for addr, data in meta["expect"]:
        actual = got.get(addr)
        if actual != data:
            fmt = lambda bs: " ".join(f"{b:02X}" for b in bs) if bs is not None else "(not read)"
            problems.append(f"  ${addr:04X}: expected {fmt(data)}\n          got      {fmt(actual)}")
    if problems:
        tail = "\n".join(l for l in log.splitlines() if "ALSA" not in l)[-1500:]
        return False, "\n".join(problems) + "\n  emulator output:\n" + tail
    return True, ""


class Gdb:
    """Just enough of the GDB remote protocol to stop a program and read its memory."""

    def __init__(self, port, timeout=30):
        deadline = time.time() + timeout
        while True:
            try:
                self.s = socket.create_connection(("127.0.0.1", port), timeout=10)
                break
            except OSError:
                if time.time() > deadline:
                    raise
                time.sleep(0.2)
        self.buf = b""

    def send(self, data):
        cs = sum(data.encode()) & 0xFF
        self.s.sendall(b"$" + data.encode() + b"#" + f"{cs:02x}".encode())

    def recv(self):
        while True:
            i = self.buf.find(b"$")
            j = self.buf.find(b"#", i)
            if i >= 0 and j >= 0 and len(self.buf) >= j + 3:
                packet = self.buf[i + 1:j].decode()
                self.buf = self.buf[j + 3:]
                self.s.sendall(b"+")
                return packet
            chunk = self.s.recv(4096)
            if not chunk:
                raise ConnectionError("the GDB stub closed the connection")
            self.buf += chunk

    def drain(self):
        """Reads the packets still on their way (the stub answers an interrupt more than once)."""
        self.s.settimeout(1)
        try:
            while True:
                self.recv()
        except (socket.timeout, TimeoutError):
            pass
        self.s.settimeout(10)

    def read(self, addr, size):
        self.send(f"m{addr:x},{size:x}")
        return bytes.fromhex(self.recv())


def run_dolphin(dol, meta, tmp):
    """Runs a DOL in Dolphin (interpreter, no video or sound) and reads memory through its GDB stub."""
    # a fresh user folder and port for every run
    run = tempfile.mkdtemp(prefix="dolphin", dir=tmp)
    user, home = os.path.join(run, "user"), os.path.join(run, "home")
    os.makedirs(user)
    os.makedirs(home)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    cmd = ["dolphin-emu-nogui", "-u", user, "-p", "headless", "-v", "Null", "-C", f"Dolphin.General.GDBPort={port}",
           # the interpreter answers the GDB interrupt; the JIT does not
           "-C", "Dolphin.Core.CPUCore=0", "-C", "Dolphin.DSP.Backend=No Audio Output", "-e", dol]
    # Dolphin also keeps state under $HOME, which hangs the next instance
    env = dict(os.environ, HOME=home)
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env)
    got = {}
    try:
        gdb = Gdb(port)
        # the stub can take the connection before it is ready: ask until it answers
        gdb.s.settimeout(2)
        deadline = time.time() + 60
        while True:
            gdb.send("?")
            try:
                gdb.recv()
                break
            except (socket.timeout, TimeoutError):
                if time.time() > deadline:
                    raise
        gdb.drain()
        gdb.send("c")
        time.sleep(float(meta.get("seconds", "2")))
        gdb.s.sendall(b"\x03")
        gdb.recv()
        gdb.drain()
        for addr, data in meta["expect"]:
            got[addr] = list(gdb.read(addr, len(data)))
    except (OSError, ConnectionError, ValueError) as e:
        got = {}
        print(f"  dolphin: {e}")
    finally:
        p.kill()
        log = p.communicate()[0].decode(errors="replace")
    return got, log


DOSBOX_CONF = """
[sdl]
output=surface
[render]
frameskip=10
[cpu]
cycles=max
[mixer]
nosound=true
[speaker]
pcspeaker=false
[midi]
mpu401=none
[sblaster]
sbtype=none
[gus]
gus=false
"""


def run_dosbox(com, meta, tmp):
    """Runs a .COM program in DOSBox (no window, no sound); `got` holds the bytes of the
    RESULT.BIN it writes, by offset."""
    run = tempfile.mkdtemp(prefix="dosbox", dir=tmp)
    drive = os.path.join(run, "c")
    os.makedirs(drive)
    shutil.copy(com, os.path.join(drive, "TEST.COM"))
    conf = os.path.join(run, "dosbox.conf")
    with open(conf, "w") as f:
        f.write(DOSBOX_CONF)
    env = dict(os.environ, SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy", HOME=run)
    cmd = ["dosbox", "-conf", conf, "-c", f"mount c {drive}", "-c", "c:", "-c", "TEST.COM", "-c", "exit"]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=float(meta.get("seconds", "60")))
        log = r.stdout + r.stderr
    except subprocess.TimeoutExpired as e:
        log = f"DOSBox did not exit within {e.timeout} seconds"
    result = next((os.path.join(drive, n) for n in os.listdir(drive) if n.upper() == "RESULT.BIN"), None)
    if result is None:
        return {}, log + "\nthe program wrote no RESULT.BIN"
    data = open(result, "rb").read()
    return {addr: list(data[addr:addr + len(want)]) for addr, want in meta["expect"]}, log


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
        skipped = 0
        runs = 0
        for t in tests:
            try:
                modes = bios_modes(parse_header(t))
            except ValueError as e:
                runs += 1
                failed += 1
                print(f"FAIL {os.path.relpath(t, ROOT)}")
                print(e)
                continue
            for mode in modes:
                runs += 1
                ok, msg = run_test(necro, t, rompath, tmp, mode)
                label = os.path.relpath(t, ROOT) + (" (OpenBIOS)" if mode == "openbios" else "")
                if ok is None:
                    print(f"SKIP {label}: {msg}")
                    skipped += 1
                    continue
                print(f"{'PASS' if ok else 'FAIL'} {label}")
                if not ok:
                    print(msg)
                    failed += 1
    print(f"{runs - failed - skipped}/{runs} passed" + (f", {skipped} skipped" if skipped else ""))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
