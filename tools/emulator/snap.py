#!/usr/bin/env python3
"""Runs a program in its emulator for a few seconds, pressing buttons if asked, and saves
screenshots, the sound and how loud it was: how the examples in examples/ are checked.

    python3 tools/emulator/snap.py --necro target/release/necro examples/nes/input.s \\
        -o out/nes-input --seconds 6 --at 1,3,5 --press "P1 Right@2-4"

writes out/nes-input/shot-1.png, shot-3.png, shot-5.png, movie.avi, sound.wav, and prints the
mean and peak volume of the sound ("silent" when there is none).

Each platform runs as the emulator tests run it (MAME with the stand-in system ROMs of
tests/emulator/support, Dolphin for the GameCube and the Wii, DOSBox for MS-DOS); a source can
override that with the same header lines as the tests (DRIVER, BOOT, BIOS).

--press NAME@START-END holds an input from START to END seconds (repeatable):
  * MAME: an input's name as MAME calls it ("P1 Right", "P1 Button 1", "P1 Start"...), or
    its port and name as --list-inputs prints them (":ctrl1:joypad:JOYPAD P1 A") when two
    controllers have an input of the same name.
  * DOSBox: an xdotool key name ("Right", "space", "Return", "a").
  * Dolphin: not supported.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(__file__))
from run_tests import EXT, build_roms, build_support, parse_header as parse_test_header  # noqa: E402
from record import record_dolphin  # noqa: E402

# how each platform runs when the source does not say: driver, BOOT and BIOS as in the tests
PLATFORMS = {
    "nes": {"driver": "nes"},
    "snes": {"driver": "snes", "bios": "spc700 snes_ipl.s snes/spc700.rom"},
    "sms": {"driver": "sg1000m3"},
    "gameboy": {"driver": "gameboy"},
    # the Mega Drive starts in the 256-pixel mode, and MAME's movie keeps the first frame's size
    "genesis": {"driver": "genesis", "snapsize": "320x224"},
    "amiga": {"driver": "a500 -bios kick13", "boot": "68000 amiga_boot.s a500/315093-02.u2"},
    "gba": {"driver": "gba", "bios": "arm gba_bios.s gba/gba.bin"},
    "psx": {"driver": "psu", "boot": "mips psx_bios.s psu/ps-20a.bin"},
    "saturn": {"driver": "saturn", "bios": "sh2 saturn_bios.s saturn/mpr-17933.bin"},
    "gamecube": {"driver": "dolphin"},
    "wii": {"driver": "dolphin"},
    "dos": {"driver": "dosbox"},
}

LUA = """
local presses = {PRESSES}
local listed = false
local function field(name)
    -- ":port:tag Name" (as --list-inputs prints it) picks one port's input
    local tag, fname = name:match("^(:%S+) (.+)$")
    if tag then
        local port = manager.machine.ioport.ports[tag]
        return port and port.fields[fname]
    end
    for _, port in pairs(manager.machine.ioport.ports) do
        for fname, f in pairs(port.fields) do
            if fname == name then return f end
        end
    end
end
sub = emu.add_machine_frame_notifier(function()
    local t = manager.machine.time:as_double()
    if {LIST} and not listed then
        listed = true
        for tag, port in pairs(manager.machine.ioport.ports) do
            for fname, _ in pairs(port.fields) do print("INPUT " .. tag .. " " .. fname) end
        end
        manager.machine:exit()
    end
    for _, p in ipairs(presses) do
        local f = field(p[1])
        if not f then
            print("NO INPUT " .. p[1])
        else
            f:set_value((t >= p[2] and t < p[3]) and 1 or 0)
        end
    end
end)
"""


def parse_header(path):
    """The test header lines (DRIVER, BOOT, BIOS...) of the comment block at the top of a source
    only: in an example, a comment further down may start with one of those words."""
    head = []
    for line in open(path, encoding="utf8", errors="replace"):
        if line.strip() and not re.match(r"\s*[;#*@]", line):
            break
        head.append(line)
    with tempfile.NamedTemporaryFile("w", suffix=".s", delete=False, encoding="utf8") as f:
        f.writelines(head)
    try:
        return parse_test_header(f.name)
    finally:
        os.unlink(f.name)


def lua_string(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def parse_presses(specs):
    out = []
    for spec in specs:
        m = re.fullmatch(r"(.+)@([\d.]+)-([\d.]+)", spec)
        if not m:
            sys.exit(f"--press {spec}: expected NAME@START-END")
        out.append((m.group(1), float(m.group(2)), float(m.group(3))))
    return out


def run_mame(necro, source, meta, args, out, tmp):
    rompath = os.path.join(tmp, "roms")
    build_roms(necro, rompath)
    boot = meta.get("boot", "").split()
    if boot:
        program = os.path.join(tmp, "program.exe")
    else:
        program = os.path.join(tmp, "program" + EXT.get(meta["platform"], ".bin"))
    subprocess.run([necro, "-t", meta["platform"], "-o", program, source], check=True)
    if boot:
        target, src, dest = boot
        r = build_support(necro, target, src, os.path.join(rompath, dest), include=tmp)
        if r.returncode:
            sys.exit(r.stderr)
    bios = meta.get("bios", "").split()
    if bios:
        target, src, dest = bios
        r = build_support(necro, target, src, os.path.join(rompath, dest))
        if r.returncode:
            sys.exit(r.stderr)
    presses = ", ".join(f"{{{lua_string(n)}, {a}, {b}}}" for n, a, b in parse_presses(args.press))
    lua = os.path.join(tmp, "snap.lua")
    with open(lua, "w") as f:
        f.write(LUA.replace("{PRESSES}", "{" + presses + "}").replace("{LIST}", "true" if args.list_inputs else "false"))
    snap = os.path.join(tmp, "snap")
    media = [] if boot else ["-cart", program]
    cmd = ["mame", *meta["driver"].split(), "-rompath", rompath, *media, "-video", "none", "-sound", "none",
           "-nothrottle", "-skip_gameinfo", "-seconds_to_run", str(args.seconds), "-autoboot_script", lua,
           "-snapshot_directory", snap, "-aviwrite", "movie.avi",
           *(["-snapsize", meta["snapsize"]] if meta.get("snapsize") else [])]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
    if args.list_inputs:
        print("\n".join(sorted(l[6:] for l in r.stdout.splitlines() if l.startswith("INPUT "))))
        sys.exit(0)
    missing = sorted({l for l in r.stdout.splitlines() if l.startswith("NO INPUT ")})
    if missing:
        sys.exit("\n".join(missing) + "\n(--list-inputs shows the machine's inputs)")
    movie = os.path.join(snap, "movie.avi")
    if not os.path.exists(movie):
        sys.exit("MAME wrote no movie:\n" + (r.stdout + r.stderr)[-2000:])
    shutil.copy(movie, os.path.join(out, "movie.avi"))


DOSBOX_CONF = """
[sdl]
output=surface
fullresolution=original
windowresolution=original
[render]
frameskip=0
aspect=false
scaler=normal2x
[cpu]
core=normal
cycles=fixed 20000
[mixer]
nosound=false
rate=44100
blocksize=1024
[speaker]
pcspeaker=true
pcrate=44100
[sblaster]
sbtype=sb16
sbbase=220
irq=7
dma=1
hdma=5
oplrate=44100
[midi]
mpu401=none
[gus]
gus=false
"""


def run_dosbox(necro, source, args, out, tmp):
    drive = os.path.join(tmp, "c")
    os.makedirs(drive)
    subprocess.run([necro, "-t", "dos", "-o", os.path.join(drive, "PROGRAM.COM"), source], check=True)
    conf = os.path.join(tmp, "dosbox.conf")
    with open(conf, "w") as f:
        f.write(DOSBOX_CONF)
    xvfb = subprocess.Popen(["Xvfb", "-displayfd", "1", "-screen", "0", "800x600x24", "-nolisten", "tcp"],
                            stdout=subprocess.PIPE, text=True)
    display = ":" + xvfb.stdout.readline().strip()
    raw = os.path.join(tmp, "sound.raw")
    # SDL's disk driver writes what DOSBox plays to a file (44100 Hz, 16-bit stereo); the window
    # goes in the corner, where the capture reads 720x400 (text modes; graphics modes are 640x400)
    env = dict(os.environ, DISPLAY=display, HOME=tmp, SDL_AUDIODRIVER="disk", SDL_DISKAUDIOFILE=raw,
               SDL_VIDEO_WINDOW_POS="0,0")
    p = subprocess.Popen(["dosbox", "-conf", conf, "-c", f"mount c {drive}", "-c", "c:", "-c", "PROGRAM.COM"],
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    grab = None
    try:
        # the window appears once DOSBox has started
        deadline = time.time() + 30
        window = ""
        while time.time() < deadline and not window:
            r = subprocess.run(["xdotool", "search", "--class", "dosbox"], capture_output=True, text=True, env=env)
            window = r.stdout.split()[0] if r.stdout.split() else ""
            time.sleep(0.2)
        if not window:
            sys.exit("DOSBox opened no window")
        subprocess.run(["xdotool", "windowfocus", "--sync", window], env=env)
        grab = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-framerate", "30", "-video_size", "720x400",
                                 "-i", display + "+0,0", "-t", str(args.seconds), "-c:v", "libx264", "-preset",
                                 "ultrafast", "-pix_fmt", "yuv420p", os.path.join(tmp, "video.mkv")], env=env)
        start = time.time()
        events = sorted([(a, "keydown", n) for n, a, b in parse_presses(args.press)] +
                        [(b, "keyup", n) for n, a, b in parse_presses(args.press)])
        for at, action, key in events:
            time.sleep(max(0, start + at - time.time()))
            subprocess.run(["xdotool", action, key], env=env)
        grab.wait(timeout=args.seconds + 60)
    finally:
        if grab and grab.poll() is None:
            grab.kill()
        p.kill()
        xvfb.kill()
    sound = []
    if os.path.exists(raw) and os.path.getsize(raw):
        sound = ["-f", "s16le", "-ar", "44100", "-ac", "2", "-i", raw]
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", os.path.join(tmp, "video.mkv"), *sound,
                    "-c:v", "copy", *(["-c:a", "pcm_s16le"] if sound else []), "-t", str(args.seconds),
                    os.path.join(out, "movie.mkv")], check=True)


def shots_and_sound(out, movie, times, seconds):
    for t in times:
        shot = os.path.join(out, f"shot-{t:g}.png")
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", str(t), "-i", movie, "-frames:v", "1", shot], check=True)
        if not os.path.exists(shot):
            # the movie ends before t (Dolphin writes no new frames while the picture stays the
            # same): take its last frame
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-sseof", "-1", "-i", movie, "-update", "1", shot], check=True)
    wav = os.path.join(out, "sound.wav")
    has_audio = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "a", "-show_entries", "stream=index",
                                "-of", "csv=p=0", movie], capture_output=True, text=True).stdout.strip()
    if not has_audio:
        print("sound: none recorded")
        return
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", movie, "-vn", "-t", str(seconds), wav], check=True)
    r = subprocess.run(["ffmpeg", "-i", wav, "-af", "volumedetect", "-f", "null", "-"], capture_output=True, text=True)
    mean = re.search(r"mean_volume: (\S+) dB", r.stderr)
    peak = re.search(r"max_volume: (\S+) dB", r.stderr)
    if not peak or float(peak.group(1)) <= -90:
        print("sound: silent")
    else:
        print(f"sound: mean {mean.group(1)} dB, peak {peak.group(1)} dB")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--necro", required=True)
    ap.add_argument("-t", "--target", help="the platform (default: the source's PLATFORM line or its folder)")
    ap.add_argument("-o", "--output", required=True, help="folder for the screenshots, movie and sound")
    ap.add_argument("--seconds", type=float, default=5, help="emulated seconds to run")
    ap.add_argument("--at", default="", help="seconds to take screenshots at, comma separated (default: the last)")
    ap.add_argument("--press", action="append", default=[], help="NAME@START-END: hold an input")
    ap.add_argument("--list-inputs", action="store_true", help="print the MAME machine's inputs and stop")
    ap.add_argument("source")
    args = ap.parse_args()
    necro = os.path.abspath(args.necro)
    source = os.path.abspath(args.source)
    meta = parse_header(source)
    platform = args.target or meta.get("platform") or os.path.basename(os.path.dirname(source))
    if platform not in PLATFORMS:
        sys.exit(f"unknown platform {platform}: give -t")
    meta = {**PLATFORMS[platform], **meta, "platform": platform}
    out = os.path.abspath(args.output)
    os.makedirs(out, exist_ok=True)
    times = [float(t) for t in args.at.split(",") if t] or [max(0, args.seconds - 0.5)]
    os.environ.setdefault("HOME", tempfile.gettempdir())
    with tempfile.TemporaryDirectory() as tmp:
        if meta["driver"] == "dolphin":
            if args.press:
                sys.exit("--press is not supported in Dolphin")
            dol = os.path.join(tmp, "program.dol")
            subprocess.run([necro, "-t", platform, "-o", dol, source], check=True)
            record_dolphin(dol, int(args.seconds + 0.999), os.path.join(out, "movie.avi"), tmp)
            movie = os.path.join(out, "movie.avi")
        elif meta["driver"] == "dosbox":
            run_dosbox(necro, source, args, out, tmp)
            movie = os.path.join(out, "movie.mkv")
        else:
            run_mame(necro, source, meta, args, out, tmp)
            movie = os.path.join(out, "movie.avi")
    shots_and_sound(out, movie, times, args.seconds)
    print(f"wrote {out}")


if __name__ == "__main__":
    main()
