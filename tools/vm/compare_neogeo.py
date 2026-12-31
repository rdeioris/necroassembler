#!/usr/bin/env python3
"""The Neo Geo (compare.py --target neogeo, or run directly with the same arguments):

    python3 tools/vm/compare_neogeo.py --necro target/release/necro --vm target/release/necro-vm \\
        [--model aes|mvs] [--frames 60] [--picture --out DIR] [--wav] [--keep DIR] tests/vm/neogeo/chain.s

Runs the cartridge from reset in necro-vm and in MAME (`aes` or `neogeo`), both with this project's own
system ROM, shrink table and, on the MVS, sound program and fix tiles, never SNK's: MAME takes them for bad
dumps and runs them. The cartridge goes to MAME as an entry of a software list of its own, made from
`necro --split`'s files. Compared:

- the 68000's instructions from the reset on, loops folded as for the other machines (a loop waiting for the
  beam runs another number of times), the interrupt handlers' apart from the rest;
- work RAM, the MVS's backup RAM, the memory card (blank at the start), the Z80's RAM, VRAM and both palette
  banks, word by word;
- with --picture, the last frame, pixel by pixel; with --wav, the audio, a video frame at a time (reported only).

A tests/vm/neogeo program fails on any difference that KNOWN_NEOGEO_DIFFERENCES doesn't list; an example's
are reported. MAME doesn't time VRAM accesses or the sprites' slots, and gives the 68000 no wait clocks
beyond its own, so cycles are reported, never compared.
"""

import argparse
import contextlib
import hashlib
import os
import subprocess
import shutil
import sys
import tempfile
import wave
import zipfile
import zlib

from compare import (HERE, ROOT, compare_pictures, compare_traces, correlation, known_words, parse_vm_trace,
                     png_read, png_write, ppm_read, run, trace_ok, trace_verdict,
                     word_differences)

NEOGEO_FRAMES = 60
# A sample each 144 clocks of the YM2610. MAME gives the AES the MVS's 24 MHz, not its crystal's 24.167829, so
# both sides have as many samples in a video frame: 202752 clocks of the 68000 of 216 a sample
NEOGEO_RATE = 55556
NEOGEO_FRAME_SAMPLES = 202752 / 216
# The cartridge header's jump to its program
NEOGEO_USER = 0x122
# MAME's driver, the BIOS option it needs named and that option's file
NEOGEO_DRIVERS = {"aes": ("aes", "asia", "neo-epo.bin"), "mvs": ("neogeo", "us-e", "sp-e.sp1")}
# (memory, the address its first byte has for the 68000 or in VRAM's bytes)
NEOGEO_MEMORIES = [("ram", 0x100000), ("backup", 0xD00000), ("card", 0), ("z80", 0xF800), ("vram", 0),
                   ("palette", 0x400000)]

# Where MAME is known to differ, by program ("" for all): (source file name, memory, ranges (end excluded),
# the number of words that differ there or None for any number, why and what decides it).
KNOWN_NEOGEO_DIFFERENCES = [
    ("", "vram", [(0x10C00, 0x10E00)], None,
     "the lists of the lines' sprites ($8600-$86FF): no document says if the chip goes on making them during the "
     "vertical blank, as it does here (ESTIMATE); MAME leaves the last picture lines' there"),
    ("", "ram", [(0x10F200, 0x10F300)], None,
     "the stack: what an interrupt left there depends on the instruction it came at"),
    ("", "z80", [(0xFFE0, 0x10000)], None, "the Z80's stack: the flags as a command's NMI came, some instructions apart"),
    ("bios_calls.s", "ram", [(0x10FE88, 0x10FE8C)], None, "BIOS_FRAME_COUNTER: the program ends a frame apart"),
    *((p, "z80", [(0xF800, 0x10000)], None,
       "it has no Z80 program: the empty ROM is RST $38 over and over, stopped somewhere in its stack")
      for p in ("watchdog.s", "mvs_io.s")),
    ("mvs_io.s", "ram", [(0x100010, 0x100012)], None,
     "the lines in four cycles of the clock's 64 Hz: 976.6 of them, so one more or less"),
    *(("ym_timers.s", memory, [(at, at + 2)], 1,
       "timer A's wait in the program's turns: here the timer counts on the chip's samples, so where in one it starts "
       "makes it 1113 or 1114; MAME's was 1113 in eight starts apart")
      for memory, at in (("ram", 0x100010), ("z80", 0xF810))),
    ("pads.s", "ram", [(0x100012, 0x100016)], 2,
     "REG_STATUS_A, REG_SYSTYPE and REG_DIPSW on the AES, which has none: $FF here, 0 in MAME (no document says)"),
]
# Traces: (name, program) to (index, PC, why), as compare.py's.
_SECOND = ("MAME's first second after the time is set is over within 2 ms (the next ones are whole); the uPD4990A's data "
           "sheet restarts the second, so the program waits all of it here")
KNOWN_NEOGEO_TRACES = {("MAME", "mvs_io.s"): (3522, 0xC0117A, _SECOND)}
# Geolith: its name for our system ROM, how far its colours are from the resistors' (0-255), and the first line of
# the picture in its frame
GEOLITH_BIOS = {"aes": "neo-epo.bin", "mvs": "sp-u2.sp1"}
GEOLITH_COLOURS = 12
GEOLITH_TOP = 24
# A check that fails there ends the program: its result and the number of the check, then what it left undone
_ENDED = [(0x100000, 0x100002), (0x10FE00, 0x10FE02)]
_BYTES = "it writes a byte to one half of a palette word; the wiki: to both, their write lines are tied together"
KNOWN_GEOLITH_DIFFERENCES = [
    ("", "vram", [(0x10C00, 0x10E00)], None, "the lists of the lines' sprites ($8600-$86FF): it keeps none"),
    ("", "ram", [(0x10F200, 0x10F300)], None,
     "the stack: what an interrupt left there depends on the instruction it came at"),
    ("", "z80", [(0xFFE0, 0x10000)], None, "the Z80's stack"),
    ("palette.s", "ram", _ENDED, 2, _BYTES),
    ("palette.s", "palette", [(0x400020, 0x400022), (0x401FFE, 0x402000)], 2, _BYTES),
    ("raster.s", "ram", [(0x100000, 0x100002), (0x100012, 0x100014)], 2,
     "its blank's interrupt comes on the line $1F1, a line after the counter's $1F0, where MAME's and ours do"),
    ("pads.s", "ram", [(0x100012, 0x100016)], None,
     "REG_STATUS_A's and REG_SYSTYPE's bits that an AES hasn't: $FF here (no document says)"),
    *((p, mem, ranges, None, why) for p, why in (
        ("sound_cmd.s", "REG_SOUND only near $320000; the wiki: its decode mask is $FE0001, so up to $33FFFE"),
        ("z80_banks.s", "a bank port only at its own address; the wiki: a read decodes the port's bits 3 and 2 alone"),
        ("vram.s", "nothing past $87FF; here, as in MAME, the fast 2 KB repeat up to $FFFF (no document says)"))
      for mem, ranges in (("ram", _ENDED), ("z80", [(0xF800, 0xFFE0)]),
                          ("vram", [(0, 2), (0xFFFE, 0x10000), (0x10FFE, 0x11000)]))),
    *(("edges.s", mem, [(at, at + 4)], None,
       "how many of seven reads after a write are busy: a read or two apart (no document gives the busy time)")
      for mem, at in (("ram", 0x100018), ("z80", 0xF816))),
]
# The same for the pictures
KNOWN_GEOLITH_PICTURES = {
    "palette.s": "the program ends at that check, in its colour for a failure",
    "examples/raster.s": "a band's colour comes a line later: it draws the whole line before the timer's interrupt",
}
# Programs the watchdog restarts. MAME's script, and so its trace, starts over there: necro-vm's is compared
# from its last start on
NEOGEO_RESTARTS = {"watchdog.s"}
# Programs that get a blank memory card
NEOGEO_CARDS = {"card.s"}
# Buttons, by program and model: (frame, necro-vm's port and bits, MAME's port tag, its field, 1 or 0).
NEOGEO_INPUTS = {
    # a coin in the demo, then Start in the title
    ("bios_calls.s", "mvs"): [
        (30, 2, 1, ":AUDIO_COIN", "Coin 1", 1),
        (33, 2, 0, ":AUDIO_COIN", "Coin 1", 0),
        (36, 0, 256, ":edge:joy:START", "1 Player Start", 1),
        (39, 0, 0, ":edge:joy:START", "1 Player Start", 0),
    ],
}


def wav_sides(path):
    """A 16-bit stereo WAV file's left and right channels."""
    if not os.path.exists(path) or os.path.getsize(path) <= 44:
        return [], []
    with wave.open(path, "rb") as w:
        pcm = memoryview(w.readframes(w.getnframes())).cast("h")
    return list(pcm[::2]), list(pcm[1::2])


def audio_windows(ours, theirs, frame=NEOGEO_FRAME_SAMPLES, max_lag=100):
    """Two channels a video frame at a time: [(frame, correlation, level of theirs over ours)], each frame's
    constant taken away; None for the correlation when one of them is silent there and the other isn't.
    Frames where both are silent are left out."""
    out = []
    for f in range(int(min(len(ours), len(theirs)) / frame)):
        a = ours[int(f * frame):int((f + 1) * frame)]
        b = theirs[int(f * frame):int((f + 1) * frame)]
        a, b = ([v - sum(x) / len(x) for v in x] for x in (a, b))
        ra, rb = ((sum(v * v for v in x) / len(x)) ** 0.5 for x in (a, b))
        if max(ra, rb) < 8:
            continue
        if min(ra, rb) < 1:
            out.append((f, None, rb / ra if ra else 0.0))
        else:
            out.append((f, abs(correlation(a, b, max_lag)[0]), rb / ra))
    return out


def report_neogeo_audio(vm_wav, mame_wav, name="MAME"):
    """Prints how the audio of each video frame correlates with the reference's, and its level; never a failure."""
    ours, theirs = wav_sides(vm_wav), wav_sides(mame_wav)
    if not theirs[0]:
        print(f"audio: {name} wrote none (report only)")
        return
    for side, a, b in zip(("left", "right"), ours, theirs):
        frames = audio_windows(a, b)
        if not frames:
            print(f"audio, {side}: both silent (report only)")
            continue
        c = sorted(x or 0.0 for _, x, _ in frames)
        low = [f"{f} ({'silent in one' if x is None else format(x, '.2f')})" for f, x, _ in frames if (x or 0) < 0.9]
        levels = sorted(r for _, _, r in frames)
        print(f"audio, {side}: {len(frames)} frames that sound, correlation {c[len(c) // 2]:.3f} in the middle one, "
              f"{name}'s level {levels[len(levels) // 2]:.2f} of necro-vm's (report only)"
              + ("; below 0.9: " + ", ".join(low) if low else ""))


def split_files(folder):
    """The cartridge's files by kind, in order: {"p": [name, ...], ...}."""
    files = {}
    for f in sorted(os.listdir(folder)):
        files.setdefault(f.lower().split(".")[0][-2] if f[0].isdigit() else f[0].lower(), []).append(f)
    return files


def rom_line(folder, name, offset, flag=None):
    data = open(os.path.join(folder, name), "rb").read()
    load = f' loadflag="{flag}"' if flag else ""
    return (f'<rom{load} name="{name}" offset="0x{offset:x}" size="0x{len(data):x}" crc="{zlib.crc32(data):08x}" '
            f'sha1="{hashlib.sha1(data).hexdigest()}" />')


def softlist(folder):
    """MAME's software list with the split files in `folder` as "necro"."""
    files, areas = split_files(folder), []
    size = lambda n: os.path.getsize(os.path.join(folder, n))

    def area(name, lines, total, extra=""):
        areas.append(f'<dataarea name="{name}"{extra} size="0x{total:x}">' + "".join(lines) + "</dataarea>")

    p, at = [], 0
    for n in files["p"]:
        p.append(rom_line(folder, n, at, "load16_word_swap"))
        at += size(n)
    area("maincpu", p, max(at, 0x100000), ' width="16" endianness="big"')
    area("fixed", [rom_line(folder, files["s"][0], 0)], size(files["s"][0]))
    area("audiocpu", [rom_line(folder, files["m"][0], 0)], size(files["m"][0]))
    v, at = [], 0
    for n in files.get("v", []):
        v.append(rom_line(folder, n, at))
        at += size(n)
    if v:
        area("ymsnd:adpcma", v, at)
    c, at = [], 0
    for a, b in zip(files["c"][::2], files["c"][1::2]):
        c += [rom_line(folder, a, at, "load16_byte"), rom_line(folder, b, at + 1, "load16_byte")]
        at += 2 * size(a)
    area("sprites", c, at)
    return ('<?xml version="1.0"?>\n<!DOCTYPE softwarelist SYSTEM "softwarelist.dtd">\n'
            '<softwarelist name="neogeo" description="necro-vm\'s comparison"><software name="necro">'
            '<description>necro</description><year>2026</year><publisher>necro</publisher>'
            '<sharedfeat name="release" value="MVS,AES" /><sharedfeat name="compatibility" value="MVS,AES" />'
            '<part name="cart" interface="neo_cart">' + "".join(areas) + "</part></software></softwarelist>\n")


def shrink_table():
    """Our shrink table, as crates/necro-vm/src/neogeo/system/mod.rs makes it."""
    rev = [int(f"{n:04b}"[::-1], 2) for n in range(16)]
    kept, out = [], bytearray()
    for s in range(256):
        kept = sorted(kept + [rev[s & 15] << 4 | rev[s >> 4] ^ 8])
        out += bytes(kept) + b"\xff" * (255 - s)
    return bytes(out)


def system_files(folder, model):
    """MAME's ROM path with our system files under the names it wants."""
    source = os.path.join(ROOT, "crates", "necro-vm", "src", "neogeo", "system")
    driver, _, bios = NEOGEO_DRIVERS[model]
    os.makedirs(os.path.join(folder, driver), exist_ok=True)

    def write(name, data, size):
        with open(os.path.join(folder, driver, name), "wb") as f:
            f.write(data + b"\xff" * (size - len(data)))

    rom = bytearray(open(os.path.join(source, "system.bin"), "rb").read().ljust(0x20000, b"\xff"))
    rom[0x400] = 0x80 if model == "mvs" else 0
    rom[0x401] = 1
    rom[0::2], rom[1::2] = rom[1::2], rom[0::2]
    write(bios, bytes(rom), 0x20000)
    write("000-lo.lo", shrink_table(), 0x20000)
    if model == "mvs":
        write("sm1.sm1", open(os.path.join(source, "sound.bin"), "rb").read(), 0x20000)
        font = os.path.join(ROOT, "crates", "necroassembler", "src", "platform", "neogeo_font.bin")
        data = open(font, "rb").read()
        write("sfix.sfix", data + bytes(0x20000 - len(data)), 0x20000)


def drop_last_turn(trace):
    """Drops the last turn of the loop a trace ends in, from the last step back on: how far an interrupt that
    never returns let it go is chance."""
    for k in range(len(trace) - 1, max(len(trace) - 100, 0), -1):
        if trace[k][1] < trace[k - 1][1]:
            del trace[k:]
            return


def split_interrupts(trace, handlers, returns, replaced=False):
    """A trace without its interrupt handlers' instructions, and those alone: an interrupt that comes some
    instructions sooner or later in a loop changes neither. A handler runs from its first instruction to
    an RTE (`returns`: their addresses), or until the system ROM starts the game anew from it, at the header's
    USER (the interrupted loop's unfinished turn is dropped then). `replaced`: the trace may have the instruction an interrupt came
    in place of twice, before the handler and after it (MAME's); the first is dropped."""
    program, inside = [], []
    stack, back = [], None                      # who was interrupted: (list, its length then)
    for e in trace:
        if e[1] == NEOGEO_USER:
            if stack:
                drop_last_turn(program)
            stack, back = [], None
        if e[1] in handlers:
            now = inside if stack else program
            stack.append((now, len(now)))
        elif back:
            now, n = back
            if replaced and 0 < n == len(now) and now[n - 1][1] == e[1]:
                now.pop()
        back = None
        (inside if stack else program).append(e)
        if stack and e[1] in returns:
            back = stack.pop()
    return program, inside


def rte_addresses(path):
    if not os.path.exists(path):
        return set()
    with open(path, errors="replace") as f:
        return {int(l.split()[1].rstrip(":"), 16) for l in f if l.rstrip().endswith("rte")}


def parse_mame(path):
    """[(cycle, pc)] of a trace whose lines are "CYCLE PC: instruction"."""
    out = []
    if os.path.exists(path):
        for line in open(path, errors="replace"):
            head, sep, _ = line.partition(":")
            words = head.split()
            if sep and len(words) == 2:
                try:
                    out.append((int(words[0]), int(words[1], 16)))
                except ValueError:
                    pass
    return out


def interrupt_handlers(neo):
    """Where the vectors 25-27 lead: the cartridge's, and the system ROM's."""
    system = open(os.path.join(ROOT, "crates", "necro-vm", "src", "neogeo", "system", "system.bin"), "rb").read()
    p = open(neo, "rb").read()[0x1064:0x1070]
    p = bytes(p[k ^ 1] for k in range(12))
    return {int.from_bytes(rom[k:k + 4], "big") & 0xFFFFFF for rom in (p, system[0x64:0x70]) for k in (0, 4, 8)}


def compare_memories(program, vm_dir, mame_dir, model, strict, name="MAME", known=KNOWN_NEOGEO_DIFFERENCES):
    ok = True
    for mem, base in NEOGEO_MEMORIES:
        if mem == "backup" and model == "aes" or mem == "card" and program not in NEOGEO_CARDS:
            continue
        a = open(os.path.join(vm_dir, mem + ".bin"), "rb").read()
        path = os.path.join(mame_dir, mem + ".bin")
        b = open(path, "rb").read() if os.path.exists(path) else b""
        if len(a) != len(b):
            print(f"{name}: its {mem} dump is {len(b)} bytes, not {len(a)}")
            ok = ok and not strict
            continue
        diffs = word_differences(a, b)
        entries = []
        for p, m, ranges, count, why in known:
            if p in ("", program) and m == mem:
                here = sum(any(s <= base + i < e for s, e in ranges) for i in diffs)
                if here or count:
                    entries.append((ranges, here if count is None else count, why))
        diffs, held = known_words(diffs, entries, base, f"{name}: known difference in {mem} (not a failure)",
                                  f"{name}: known difference in {mem} changed")
        ok = ok and (held or not strict)
        if diffs:
            print(f"{name}: {mem} differs in {len(diffs)} words: " + ", ".join(
                f"{base + i:06X} {a[i:i + 2].hex().upper()}/{b[i:i + 2].hex().upper()}" for i in diffs[:12]))
            ok = ok and not strict
        else:
            print(f"{name}: {mem} matches")
    return ok


def geolith_system(folder, model):
    """Our system files in a zip, under the names Geolith wants for an American machine."""
    system_files(folder, model)
    driver, _, bios = NEOGEO_DRIVERS[model]
    path = os.path.join(folder, "geolith.zip")
    with zipfile.ZipFile(path, "w") as z:
        for f in os.listdir(os.path.join(folder, driver)):
            z.write(os.path.join(folder, driver, f), GEOLITH_BIOS[model] if f == bios else f)
    return path


def geolith_memories(folder):
    """Geolith's memories as necro-vm dumps them: words high byte first, palette bank 0 first."""
    for mem in ("ram", "vram", "palette"):
        path = os.path.join(folder, mem + ".bin")
        d = bytearray(open(path, "rb").read())
        if mem != "ram":
            d[0::2], d[1::2] = d[1::2], d[0::2]
        if mem == "palette":
            d = d[len(d) // 2:] + d[:len(d) // 2]
        open(path, "wb").write(d)


def far_pixels(ours, theirs):
    """How many pixels differ by more than Geolith's colour levels do."""
    return sum(max(abs(a - b) for a, b in zip(p, q)) > GEOLITH_COLOURS
               for x, y in zip(ours, theirs) if x != y for p, q in zip(x, y))


def compare_geolith(args, program, strict, at, neo, inputs):
    """The memories, the picture and the sound against Geolith's; it gives no trace of the instructions."""
    os.makedirs(at("geolith"), exist_ok=True)
    cmd = ["geolith_run", geolith_system(at("roms"), args.model), neo, args.model, str(args.frames), at("geolith"), "-"]
    if program in NEOGEO_CARDS:
        open(at("geolith.mcd"), "wb").write(bytes(2048))
        cmd[-1] = at("geolith.mcd")
    if inputs:
        cmd.append(",".join(f"{f}:{port}:{bits}" for f, port, bits, *_ in inputs))
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    if r.returncode:
        print("Geolith failed:\n" + r.stderr)
        return 1
    geolith_memories(at("geolith"))
    if not strict:
        program = "examples/" + program     # some have a test's name
    ok = compare_memories(program, at("vm"), at("geolith"), args.model, strict, "Geolith", KNOWN_GEOLITH_DIFFERENCES)
    if args.wav:
        report_neogeo_audio(at("vm.wav"), at("geolith", "audio.wav"), "Geolith")
    if args.picture:
        _, _, ours = ppm_read(at("vm.ppm"))
        # its frames may be cut at another moment: the best of those near
        shots = []
        for f in range(args.frames - 2, args.frames + 3):
            _, _, rows = ppm_read(at("geolith", f"frame-{f}.ppm"))
            shots.append((far_pixels(ours, rows[GEOLITH_TOP:GEOLITH_TOP + 224]), abs(f - args.frames), f - args.frames))
        n, _, frame = min(shots)
        print(f"picture: {n} of 71680 pixels differ from Geolith's (its frame {frame:+d}), its colour levels apart")
        why = KNOWN_GEOLITH_PICTURES.get(program) if n else None
        if why:
            print(f"Geolith: known difference in the picture (not a failure): {why}")
        ok = ok and (n == 0 or bool(why) or not strict)
    return 0 if ok else 1


def neogeo_main(args):
    program = os.path.basename(args.program)
    strict = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with (contextlib.nullcontext(args.keep) if args.keep else tempfile.TemporaryDirectory()) as tmp:
        tmp = os.path.abspath(tmp)
        at = lambda *names: os.path.join(tmp, *names)
        neo, cart = at("program.neo"), at("roms", "necro")
        os.makedirs(cart, exist_ok=True)
        run([os.path.abspath(args.necro), "-t", "neogeo", "-o", neo, "--split", cart, args.program])
        inputs = NEOGEO_INPUTS.get((program, args.model), [])
        print(f"{program}: {args.model}, {args.frames} frames")

        cmd = [os.path.abspath(args.vm), "--target", "neogeo", neo, "--model", args.model, "--region", "us", "--frames",
               str(args.frames), "--trace", at("vm.txt"), "--dump", at("vm"), "--picture", at("vm.ppm")]
        if inputs:
            cmd += ["--input", ",".join(f"{f}:{port}:{bits}" for f, port, bits, *_ in inputs)]
        card = []
        if program in NEOGEO_CARDS:
            for name in ("card.bin", "mame.mcd"):
                open(at(name), "wb").write(bytes(2048))
            cmd += ["--card", at("card.bin")]
            card = ["-memcard", at("mame.mcd")]
        r = run(cmd + (["--wav", at("vm.wav")] if args.wav else []))
        if r.stderr:
            print(r.stderr.strip())

        if args.ref == "geolith":
            return compare_geolith(args, program, strict, at, neo, inputs)
        system_files(at("roms"), args.model)
        os.makedirs(at("hash"), exist_ok=True)
        os.makedirs(at("mame"), exist_ok=True)
        shutil.rmtree(at("nvram"), ignore_errors=True)    # the backup RAM of the run before, with --keep
        open(at("hash", "neogeo.xml"), "w").write(softlist(cart))
        driver, bios, _ = NEOGEO_DRIVERS[args.model]
        script = open(os.path.join(HERE, "neogeo_mame.lua")).read()
        presses = "{" + ", ".join(f'{{{f}, "{tag}", "{field}", {v}}}' for f, _, _, tag, field, v in inputs) + "}"
        for name, value in [("TRACE", at("mame.txt")), ("Z80TRACE", ""), ("FRAMES", str(args.frames)),
                            ("OUT", at("mame")), ("SNAPSHOT", str(args.picture).lower()), ("INPUTS", presses)]:
            script = script.replace("{" + name + "}", value)
        open(at("neogeo.lua"), "w").write(script)
        sound = ["-wavwrite", at("mame.wav"), "-samplerate", str(NEOGEO_RATE)] if args.wav else []
        r = subprocess.run(["mame", driver, "-bios", bios, "necro", *card, "-rompath", at("roms"), "-hashpath", at("hash"),
                            "-debug", "-debugger", "none", "-video", "none", "-sound", "none", *sound, "-nothrottle",
                            "-skip_gameinfo", "-seconds_to_run", str(args.frames // 59 + 30), "-snapshot_directory",
                            at("snap"), "-nvram_directory", at("nvram"), "-cfg_directory", at("cfg"),
                            "-autoboot_script", at("neogeo.lua")],
                           capture_output=True, text=True, timeout=600)
        open(at("mame.log"), "w").write(r.stdout + r.stderr)

        vm = parse_vm_trace(open(at("vm.txt")).read().splitlines())
        mame = parse_mame(at("mame.txt"))
        if not mame:
            print("MAME wrote no trace:\n" + "\n".join((r.stdout + r.stderr).splitlines()[-8:]))
            return 1
        if program in NEOGEO_RESTARTS:
            vm = vm[max(k for k, (_, pc) in enumerate(vm) if pc == 0xC00402):]
        handlers, returns = interrupt_handlers(neo), rte_addresses(at("mame.txt"))
        vm, vm_inside = split_interrupts(vm, handlers, returns)
        mame, mame_inside = split_interrupts(mame, handlers, returns, True)
        ok = trace_ok("MAME", program, compare_traces("MAME", vm, mame), strict, KNOWN_NEOGEO_TRACES)
        if vm_inside or mame_inside:
            n = min(len(vm_inside), len(mame_inside))
            verdict = trace_verdict(vm_inside[:n], mame_inside[:n], "MAME", "MAME, interrupt handlers: ", 6)
            ok = trace_ok("MAME", program + " (interrupts)", verdict, strict, KNOWN_NEOGEO_TRACES) and ok
        ok = compare_memories(program, at("vm"), at("mame"), args.model, strict) and ok

        if args.wav:
            report_neogeo_audio(at("vm.wav"), at("mame.wav"))
        if args.picture:
            shots = sorted(os.path.join(d, f) for d, _, fs in os.walk(at("snap")) for f in fs if f.endswith(".png"))
            if not shots:
                print("picture: MAME wrote no snapshot")
                return 1
            w, h, theirs = png_read(shots[-1])
            _, _, ours = ppm_read(at("vm.ppm"))
            n, diff = compare_pictures(ours, theirs)
            out = args.out or tmp
            os.makedirs(out, exist_ok=True)
            for name, rows in (("necro-vm", ours), ("mame", theirs), ("difference", diff)):
                png_write(os.path.join(out, f"{name}.png"), rows)
            print(f"picture: {n} of {w * h} pixels differ from MAME's {w}x{h} (PNGs in {out})")
            ok = ok and (n == 0 or not strict)
    return 0 if ok else 1


def cli(argv=None):
    ap = argparse.ArgumentParser(description="necro-vm's Neo Geo against MAME's")
    ap.add_argument("--target", choices=["neogeo"])
    ap.add_argument("--necro", required=True)
    ap.add_argument("--vm", required=True)
    ap.add_argument("--model", choices=["aes", "mvs"], default="aes")
    ap.add_argument("--frames", type=int, default=NEOGEO_FRAMES)
    ap.add_argument("--ref", choices=["mame", "geolith"], default="mame", help="the reference emulator (geolith: the "
                    "memories, the picture and the sound, without a trace)")
    ap.add_argument("--picture", action="store_true", help="compare the last frame too")
    ap.add_argument("--wav", action="store_true", help="correlate the audio too (reported)")
    ap.add_argument("--out", help="where --picture writes its PNGs")
    ap.add_argument("--keep", help="work in this directory and keep it")
    ap.add_argument("program")
    return neogeo_main(ap.parse_args(argv))


if __name__ == "__main__":
    sys.exit(cli())
