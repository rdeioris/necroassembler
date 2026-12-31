#!/usr/bin/env python3
"""Runs a PlayStation program in necro-vm and in MAME and compares them: the instructions
executed, from the entry point on, and the RAM at the end. Cycle counts are compared too, but
only reported: MAME's timing is not exact either. Runs in the necro-tools Docker image:

    python3 tools/vm/compare.py --necro target/release/necro --vm target/release/necro-vm \\
        tests/vm/psx/cpu.s [--frames 2] [--bios build/bios/openbios.bin]

Without --bios, MAME boots the stand-in BIOS (tests/emulator/support/psx_bios.s) with the
program built in, and necro-vm loads the program directly. With --bios (OpenBIOS), both boot it
and side-load the program at the shell; 180 frames are added for the boot. MAME's quickload
doesn't fire under OpenBIOS, so MAME side-loads from a Lua script at the first frame boundary with
OpenBIOS in its shell, while necro-vm side-loads at the exact shell entry: that is the source of
the constant cycle drift, and of RAM differences in the BIOS's area, which under --bios are
reported but not compared: the kernel, the shell and the stack (BIOS_RAM). Loops are folded
before comparing (a block of up to 8 instructions repeated is kept once), since a loop waiting
for hardware runs a different number of times when timing differs. Exits 1 if the instructions
differ, or the RAM does for a tests/vm program, except in the KNOWN_MAME_DIFFERENCES: RAM where
MAME is known to be wrong, which is reported but doesn't fail.

With --wav both sides record their audio: necro-vm's SPU samples (`necro-vm trace --wav`) and
MAME's mixer (`-wavwrite`, with `-samplerate 44100`; it writes the WAV with `-sound none` too, no
output device needed). The normalised cross-correlation of the two left channels at the best lag
within +-4096 samples (at most half the recording) is printed, for information only.

--target genesis compares the Mega Drive with MAME and BlastEm, --target nes the NES with MAME or
(--ref mesen) Mesen2: see their sections below.

On the Mega Drive (--target genesis), --wav records three: necro-vm's mix (`necro-vm --target
genesis --wav`, 53 267 Hz), MAME's (`-wavwrite` at `-samplerate 53267`, the YM2612's rate) and
BlastEm's, from a third BlastEm run without the debugger, whose output SDL's disk audio driver
writes to a file (16-bit stereo, 48 kHz; BlastEm has no WAV output of its own for the mix, only
`-y`'s per-channel YM2612 logs). Each is taken from its first sound (they start at different
times: BlastEm's after its boot) with its constant removed, and correlated with necro-vm's within
+-1024 samples at 44 100 Hz, over the first 65 536 samples only (about 1.5 s from the first
sound; a longer program's later sounds don't count); each reference's level (RMS) against
necro-vm's is printed too, for information only. A software-timed sound drifts against necro-vm's
where a reference runs the loop in other times (MAME 0.276 has no DRAM refresh), lowering the
figure (tests/vm/genesis/sound_levels.s: −0.16 against MAME, 0.98 against BlastEm). And
examples/genesis/z80.s, the PSG alone, correlates at about −0.88 against BlastEm 1.0: its PSG's
output has the other polarity (0.88 against MAME 0.276).
"""

import argparse
import collections
import contextlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
FRAME = 571212
BOOT_FRAMES = 180
# under --bios, the RAM OpenBIOS uses (physical, end excluded): the kernel below the programs, the
# shell at 80030000h and its data, and the stack at the top of RAM. The rest is the program's.
BIOS_RAM = [(0x00000, 0x10000), (0x30000, 0x50000), (0x1FF000, 0x200000)]
CLOCK = 33868800
# Where the CPU goes on an exception: with SR's BEV bit clear, then set.
VECTORS = (0x80000080, 0xBFC00180)


def cells(ks, rows=range(32), cols=range(32)):
    """The RAM ranges of cells of tests/vm/psx/gpu.s's read-back (32x32 pixel cells of the 512x64 VRAM
    area at (0,256), 16 to a row, read into RAM at 80100000h, 1024 bytes a line): the given rows and
    columns of each cell (columns in whole words: even start and stop)."""
    return [(a + cols.start * 2, a + cols.stop * 2)
            for k in ks for r in rows
            for a in [0x80100000 + ((k // 16 * 32 + r) * 512 + k % 16 * 32) * 2]]


# tests/vm/psx/spu.s's read-back at 80100000h (see the layout at the top of the file): voice n's
# ENVX and LSAX word, and its current volume L and R word.
SPU_OUT = 0x80100000


def spu_voice_words(voices, vol):
    return [(a, a + 4) for n in voices for a in [SPU_OUT + 4 + 8 * n + (4 if vol else 0)]]


SPU_MAME_DIFFERENCES = [
    ("spu.s", [(SPU_OUT, SPU_OUT + 4)], 1, "ENDX: MAME doesn't set voice 3's bit at block C's loop end without "
     "repeat; psx-spx (\"SPU Voice Flags\": loop end sets ENDX, without repeat it also releases at level 0)"),
    ("spu.s", spu_voice_words([1, 2, 4, 5], False), 4, "ENVX and LSAX: MAME reads back the LSAX written (208h) for "
     "voices 1 and 2, whose block A has loop start: psx-spx says that copies the block's address (200h) into LSAX. "
     "ENVX of voices 1, 2, 4, 5 differs by one or two samples of attack or release: undetermined, the key on and off "
     "land a sample or two apart relative to timer 2 (MAME's CPU timing), which psx-spx doesn't settle"),
    ("spu.s", spu_voice_words([1, 2, 3, 4, 5], True), 4, "current voice volumes (1E00h + 4n) of voices 1-4 read 0 "
     "under MAME; psx-spx (\"Voice Volume\": VOLXL, the current volume, 1F801E00h). Voice 5's exponential "
     "sweep has reached 0 on both"),
    ("spu.s", [(SPU_OUT + 0x34, SPU_OUT + 0x38)], 1, "SPUSTAT reads 0 under MAME: here bit 6, the IRQ flag, which "
     "psx-spx's STATX has set after the SPU IRQ (bits 0-5, SPUCNT's, are 0 in this program)"),
    ("spu.s", [(SPU_OUT + 0x38, SPU_OUT + 0x3C)], 1, "I_STAT bit 9: MAME raises no SPU IRQ when voice 3 fetches the "
     "IRQ address; psx-spx (\"SPU Interrupt\": a voice reading ADPCM data from the IRQ address)"),
    ("spu.s", [(SPU_OUT + 0x900, SPU_OUT + 0xD00)], 256, "voice 1's capture buffer: MAME leaves it 0; psx-spx "
     "(\"Capture Buffers\": voice capture always active). The CD buffers and voice 3's, silent on both by the "
     "read-back, are compared"),
    ("spu.s", [(SPU_OUT + 0x1100, SPU_OUT + 0x1900)], 512, "reverb work area: MAME leaves it 0; psx-spx's reverb "
     "writes it while SPUCNT bit 7 is set (here without the 39-tap FIR, a known gap)"),
    ("spu.s", [(0x801F0000, 0x801F0004)], 1, "RESULT: checks 1 and 2 (ENDX bit 3, the SPU IRQ) give 1 under MAME; "
     "they are made without a branch so the instructions still match"),
]

# RAM where MAME is known to be wrong, or where the two CPUs' timings make it legitimately differ,
# by program: (source file name, RAM ranges (end excluded),
# the number of words that differ there, why and the reference that decides it). Those words are
# listed but don't fail; a different number of them does, so a change inside an excused area is
# seen. The ps1-tests references (tests/gpu_hardware.rs) are captures of real hardware.
KNOWN_MAME_DIFFERENCES = [
    ("gpu.s", cells([1, 3]), 542, "Gouraud colours and triangle edges: ps1-tests gpu/triangle (bit-exact Gouraud "
     "triangles, edges), gpu/uv-interpolation (its Gouraud quads, 38h) and gpu/quad (quad edges)"),
    ("gpu.s", cells([2]), 48, "triangle edges, at a quad's sides and its diagonal: ps1-tests gpu/quad and gpu/triangle"),
    ("gpu.s", cells([4, 5, 6, 7]), 1191, "texture coordinates across polygons: ps1-tests gpu/uv-interpolation decides "
     "how u steps along x (one-pixel-high 15-bit quads), gpu/triangle and gpu/quad the edges; v stepping and skewed "
     "quads are pinned by no reference (they use the same gradients). The texel lookup itself is compared strictly: 4-bit in cells 14, 15, "
     "19, 24 and 25, 8-bit in cell 25"),
    ("gpu.s", cells([24], rows=range(17)), 188, "texture coordinates across a semi-transparent 15-bit quad: as in "
     "cells 4-7 (the blending of bit-15 texels is compared strictly in the rectangle below it)"),
    ("gpu.s", cells([8, 9, 10, 11], rows=range(7, 32)), 927, "Gouraud colours under the four blend modes (the blended "
     "rectangles above them match): ps1-tests gpu/triangle, and gpu/uv-interpolation's Gouraud quads"),
    ("gpu.s", cells([12]), 335, "MAME doesn't dither: ps1-tests gpu/triangle's dithered triangle decides it for "
     "Gouraud polygons; that modulated textured polygons are dithered too is psx-spx's"),
    ("gpu.s", cells([16, 17]), 140, "line rounding: MAME truncates the minor axis and leaves out the last point; "
     "ps1-tests gpu/lines decides both (the line drawn backwards differs in the same way)"),
    ("gpu.s", cells([21], rows=range(18)) + cells([21], rows=range(18, 29), cols=range(20)) + cells([21], rows=[30]),
     48, "with the drawing offset: triangle edges (ps1-tests gpu/triangle) and the line's last point (ps1-tests "
     "gpu/lines); the offset rectangle is compared strictly"),
    ("gpu.s", cells([22]), 31, "MAME draws a triangle 600 tall and a line 1200 wide; the hardware leaves out "
     "primitives wider than 1023 or taller than 511 (psx-spx; no ps1-tests reference)"),
    *SPU_MAME_DIFFERENCES,
    ("gpu.s", [(0x801F0000, 0x801F0004)], 1, "RESULT: check 5 (cell 22's too-big primitives left out) gives 5 "
     "under MAME, which draws them; it is made without a branch so the instructions still match"),
]

# MAME's own quickload hook never fires under OpenBIOS (it waits for the Sony BIOS's way into the
# shell), so the program is side-loaded here, at the first frame that ends with OpenBIOS in its
# shell (80030000h and up), as the kernel's Exec would: the EXE goes into RAM and the CPU jumps to it.
LOADER = """
local f = assert(io.open("{EXE}", "rb"))
local exe = f:read("a")
f:close()
assert(exe:sub(1, 8) == "PS-X EXE", "not a PS-X EXE")
local entry, gp, load, size = string.unpack("<I4I4I4I4", exe, 0x11)
size = math.min(size, #exe - 0x800)
local base, off = string.unpack("<I4I4", exe, 0x31)
local loaded = false
local function sideload()
    local cpu = manager.machine.devices[":maincpu"]
    local pc = cpu.state["pc"].value
    if loaded or pc < 0x80030000 or pc >= 0x80100000 then return end
    loaded = true
    local mem = cpu.spaces["program"]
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
"""

LUA = """
local dbg = manager.machine.debugger
dbg:command('bpset {ENTRY},1,{trace {TRACE},0,noloop,{tracelog "%d ",totalcycles};bpclear;g}')
dbg:command('g')
-- stop at the first frame that ends after necro-vm's last cycle: under the debugger the frame
-- notifier runs once more than the frames shown, so count the time, not the calls
{LOADER}
sub = emu.add_machine_frame_notifier(function()
    {SIDELOAD}
    if manager.machine.time:as_double() * {CLOCK} >= {CYCLES} then
        dbg:command('trace off')
        local mem = manager.machine.devices[":maincpu"].spaces["program"]
        local f = io.open("{RAM}", "wb")
        for a = 0x80000000, 0x801FFFFC, 4 do
            f:write(string.pack("<I4", mem:read_u32(a)))
        end
        f:close()
        manager.machine:exit()
    end
end)
"""


def parse_mame_trace(lines):
    """(cycle or None, pc) per instruction. MAME writes "PC: disassembly"; the tracelog action
    writes the cycle count before it, on the same line or the one before."""
    out, pending = [], None
    for line in lines:
        m = re.match(r"\s*(?:(\d+)\s+)?([0-9A-Fa-f]{8}):", line)
        if m:
            cycle = int(m.group(1)) if m.group(1) else pending
            out.append((cycle, int(m.group(2), 16)))
            pending = None
        elif re.fullmatch(r"\s*\d+\s*", line):
            pending = int(line)
    return out


def parse_vm_trace(lines):
    out = []
    for line in lines:
        f = line.split()
        if len(f) == 2:
            out.append((int(f[0]), int(f[1], 16)))
    return out


def align(vm, mame):
    """MAME's trace starts in the action of a breakpoint on the entry point, and MAME logs an
    instruction before checking its breakpoints, so the entry itself is missing: drop necro-vm's
    first instruction when MAME's trace starts with its second."""
    if len(vm) > 1 and mame and vm[0][1] != mame[0][1] and vm[1][1] == mame[0][1]:
        return vm[1:]
    return vm


def drop_replaced(mame):
    """MAME logs an instruction before running it, so one that an exception or interrupt replaces
    is logged too; necro-vm only lists instructions that finish. Drops MAME's entries that are
    followed by an exception vector."""
    return [e for k, e in enumerate(mame) if k + 1 == len(mame) or mame[k + 1][1] not in VECTORS]


def collapse(pcs, max_block=8):
    """Folds a block of up to max_block PCs repeated back to back into one copy."""
    out = []
    for pc in pcs:
        out.append(pc)
        for n in range(1, max_block + 1):
            if len(out) >= 2 * n and out[-n:] == out[-2 * n:-n]:
                del out[-n:]
                break
    return out


def first_difference(a, b):
    """The first index where a and b differ, or None if one is a prefix of the other."""
    for k, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return k
    return None


def ends_mid_loop(pcs, k, max_block=8):
    """True when pcs, from index k to its end, is the start of the block of up to max_block PCs
    just before k: the trace ended partway through one more time round a loop."""
    tail = pcs[k:]
    return 0 < len(tail) <= max_block and any(
        len(tail) <= n <= k and pcs[k - n:k - n + len(tail)] == tail for n in range(1, max_block + 1))


def drift(vm, mame):
    """Lines comparing the cycles each took to reach the same instructions."""
    out = []
    if not vm or not mame:
        return ["no cycles to compare: " + ("necro-vm's" if not vm else "MAME's") + " trace is empty"]
    v0, m0 = vm[0][0], mame[0][0]
    if m0 is None:
        return ["MAME's trace has no cycle counts"]
    step = max(1, min(len(vm), len(mame)) // 10)
    for k in range(0, min(len(vm), len(mame)), step):
        (vc, vpc), (mc, mpc) = vm[k], mame[k]
        if vpc != mpc or mc is None:
            break
        out.append(f"  instruction {k:>8} at {vpc:08X}: necro-vm {vc - v0:>10}  MAME {mc - m0:>10}")
    return out


def correlation(a, b, max_lag=4096, window=1 << 15):
    """The normalised cross-correlation of sample lists a and b at the lag (-max_lag..max_lag) where
    its magnitude is greatest, as (correlation, lag): at lag L, a[i] is compared with b[i + L], so a
    positive lag means b is late. Each lag is normalised over the samples the two overlap in, and only
    lags that keep at least half of the shorter list are tried; the smallest lag wins a tie. Only the
    first `window` samples are used, so a long run (--bios) stays a matter of seconds."""
    a, b = a[:window], b[:window]
    n = min(len(a), len(b))
    max_lag = min(max_lag, n // 2)
    sa, sb = [0], [0]           # running sums of squares, so each lag's energies are a subtraction
    for p in a:
        sa.append(sa[-1] + p * p)
    for q in b:
        sb.append(sb[-1] + q * q)
    best = (0.0, 0)
    for lag in sorted(range(-max_lag, max_lag + 1), key=abs):
        i, j = max(0, -lag), max(0, lag)    # a[i:], b[j:] overlap
        m = min(len(a) - i, len(b) - j)
        sxy = sum(p * q for p, q in zip(a[i:i + m], b[j:j + m]))
        sxx, syy = sa[i + m] - sa[i], sb[j + m] - sb[j]
        c = sxy / (sxx * syy) ** 0.5 if sxx and syy else 0.0
        if abs(c) > abs(best[0]) + 1e-12:
            best = (c, lag)
    return best


def wav_left(path):
    """The left channel of a 16-bit WAV file, resampled to 44 100 Hz by nearest sample if needed."""
    import wave
    with wave.open(path, "rb") as w:
        ch, rate, frames = w.getnchannels(), w.getframerate(), w.readframes(w.getnframes())
    pcm = memoryview(frames).cast("h")
    left = list(pcm[::ch])
    if rate != 44100 and left:
        left = [left[min(len(left) - 1, k * rate // 44100)] for k in range(len(left) * 44100 // rate)]
    return left


def raw_left(path, seconds=None, rate=48000):
    """The left channel of a headerless 16-bit stereo recording at `rate` (BlastEm's through SDL's
    disk audio driver), only its first `seconds` if given, resampled to 44 100 Hz by nearest
    sample as wav_left does."""
    import array
    with open(path, "rb") as f:
        data = f.read(-1 if seconds is None else int(seconds * rate) * 4)
    pcm = array.array("h", data[:len(data) // 4 * 4])
    left = list(pcm[::2])
    return [left[k * rate // 44100] for k in range(len(left) * 44100 // rate)]


def from_first_sound(x, threshold=100):
    """`x` from its first sample that moves more than `threshold`, or a quarter of the most it
    moves, from the recording's first, with the mean taken away: the recordings start at different
    times and sit on different constants (BlastEm's steps to its own when the YM2612 starts)."""
    if not x:
        return []
    threshold = max(threshold, max(abs(v - x[0]) for v in x) // 4)
    start = next((k for k, v in enumerate(x) if abs(v - x[0]) > threshold), None)
    if start is None:
        return []
    x = x[start:]
    mean = sum(x) // len(x)
    return [v - mean for v in x]


def report_genesis_audio(vm, refs, max_lag=1024, window=1 << 16):
    """Prints how each reference's left channel (`refs`, name: samples at 44 100 Hz) correlates
    with necro-vm's, each taken from its first sound with its constant away, and its level (RMS)
    against necro-vm's; never a failure."""
    a = from_first_sound(vm)
    rms = lambda x: (sum(v * v for v in x[:window]) / max(1, len(x[:window]))) ** 0.5
    print("audio (report only; each recording from its first sound, its constant taken away):")
    for name, b in refs.items():
        b = from_first_sound(b)
        if not a or not b:
            print(f"  {name}: no audio" if not b else f"  {name}: necro-vm made no sound")
            continue
        c, lag = correlation(a, b, max_lag, window)
        level = rms(b) / rms(a) if rms(a) else 0.0
        print(f"  {name}: {c:.2f} at lag {lag}, level {level:.2f} of necro-vm's "
              f"(necro-vm {len(a)} samples, {name} {len(b)})")


def run(cmd, **kw):
    r = subprocess.run(cmd, capture_output=True, text=True, **kw)
    if r.returncode != 0:
        sys.exit(f"{' '.join(cmd)} failed:\n{r.stdout}\n{r.stderr}")
    return r


def parse_args(argv=None):
    """The command line, --frames given its default for the target."""
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("--vm", required=True)
    ap.add_argument("--frames", type=int, help="frames of time to run (default: 2 on the PlayStation, 8 on the Mega "
                    "Drive, as far as KNOWN_GENESIS_TRACE_DIFFERENCES were counted, 98 on the Amiga: two of "
                    "vAmiga's seconds, to which the Amiga's is rounded up)")
    ap.add_argument("--bios", help="OpenBIOS's openbios.bin (with openbios.sym next to it)")
    ap.add_argument("--wav", action="store_true", help="also record both sides' audio and report their correlation")
    ap.add_argument("--target", choices=["psx", "genesis", "amiga", "sms", "nes"], default="psx")
    ap.add_argument("--picture", action="store_true", help="genesis, amiga, sms, nes: also compare the "
                    "references' pictures with necro-vm's")
    ap.add_argument("--out", help="genesis, amiga, sms, nes: where --picture writes its PNGs (default: next to "
                    "nothing, a temporary directory)")
    ap.add_argument("--keep", help="genesis, amiga, sms, nes: work in this directory and keep it (the ROM, the "
                    "dumps, the traces, the scripts)")
    ap.add_argument("--ref", choices=["mame", "mesen"], default="mame", help="nes: the reference emulator, MAME "
                    "(the default) or Mesen2")
    ap.add_argument("--model", choices=["sms1", "sms2", "gg"], help="sms: the model (default: the ROM header's)")
    ap.add_argument("--video", choices=["ntsc", "pal"], help="sms: the video standard (default: ntsc)")
    ap.add_argument("--region", choices=["export", "japan"], help="sms: the region (default: the ROM header's)")
    ap.add_argument("--fm", action=argparse.BooleanOptionalAction, help="sms: the FM unit (default: the ROM "
                    "header's, a Japanese Master System)")
    ap.add_argument("--no-blastem", action="store_true", help="sms: compare with MAME only")
    ap.add_argument("program")
    args = ap.parse_args(argv)
    if args.frames is None:
        sms = SMS_PROGRAM_FRAMES.get(os.path.basename(args.program), SMS_FRAMES)
        frames = {"genesis": GENESIS_FRAMES, "amiga": AMIGA_FRAMES, "nes": NES_FRAMES, "sms": sms}
        args.frames = frames.get(args.target, 2)
    return args


def main():
    if dict(zip(sys.argv, sys.argv[1:])).get("--target") == "atari2600":  # the Atari 2600 lives apart
        sys.exit(__import__("compare_a2600").cli())
    if dict(zip(sys.argv, sys.argv[1:])).get("--target") == "neogeo":  # and so does the Neo Geo
        sys.exit(__import__("compare_neogeo").cli())
    args = parse_args()
    if args.target == "genesis":
        sys.exit(genesis_main(args))
    if args.target == "amiga":
        sys.exit(amiga_main(args))
    if args.target == "nes":
        sys.exit(nes_main(args))
    if args.target == "sms":
        sys.exit(sms_main(args))
    strict_ram = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    frames = args.frames + (BOOT_FRAMES if args.bios else 0)
    with tempfile.TemporaryDirectory() as tmp:
        exe = os.path.join(tmp, "program.exe")
        run([os.path.abspath(args.necro), "-t", "psx", "-o", exe, args.program])
        entry = int.from_bytes(open(exe, "rb").read()[0x10:0x14], "little")

        vm_trace, vm_ram = os.path.join(tmp, "vm.txt"), os.path.join(tmp, "vm.bin")
        cmd = [os.path.abspath(args.vm), "trace", exe, "--cycles", str(frames * FRAME), "--out", vm_trace, "--ram", vm_ram]
        if args.bios:
            cmd += ["--bios", args.bios, "--symbols", os.path.splitext(args.bios)[0] + ".sym"]
        vm_wav, mame_wav = os.path.join(tmp, "vm.wav"), os.path.join(tmp, "mame.wav")
        if args.wav:
            cmd += ["--wav", vm_wav]
        r = run(cmd)
        if r.stderr:
            print(r.stderr.strip())

        roms = os.path.join(tmp, "roms")
        os.makedirs(os.path.join(roms, "psu"))
        os.makedirs(os.path.join(roms, "psx_cd"))
        for d, name, size in [("psu", "ram.ic304", 1024), ("psu", "scea.ic304", 16384), ("psu", "test.ic304", 512),
                              ("psx_cd", "424660.bin", 16896)]:
            with open(os.path.join(roms, d, name), "wb") as f:
                f.write(bytes(size))
        if args.bios:
            shutil.copy(args.bios, os.path.join(roms, "psu", "ps-20a.bin"))
            media = []
        else:
            run([os.path.abspath(args.necro), "-t", "mips", "-I", tmp, "-o", os.path.join(roms, "psu", "ps-20a.bin"),
                 os.path.join(ROOT, "tests", "emulator", "support", "psx_bios.s")])
            media = []
        mame_trace, mame_ram = os.path.join(tmp, "mame.txt"), os.path.join(tmp, "mame.bin")
        lua = os.path.join(tmp, "compare.lua")
        with open(lua, "w") as f:
            f.write(LUA.replace("{LOADER}", LOADER.replace("{EXE}", exe) if args.bios else "")
                    .replace("{SIDELOAD}", "sideload()" if args.bios else "")
                    .replace("{ENTRY}", f"{entry:X}").replace("{TRACE}", mame_trace)
                    .replace("{CLOCK}", str(CLOCK))
                    .replace("{CYCLES}", str(frames * FRAME)).replace("{RAM}", mame_ram))
        sound = ["-wavwrite", mame_wav, "-samplerate", "44100"] if args.wav else []
        subprocess.run(["mame", "psu", "-rompath", roms, *media, "-debug", "-debugger", "none",
                        "-video", "none", "-sound", "none", *sound, "-nothrottle", "-skip_gameinfo",
                        "-seconds_to_run", str(frames // 60 + 30), "-autoboot_script", lua],
                       capture_output=True, text=True, timeout=600)

        vm = parse_vm_trace(open(vm_trace).read().splitlines())
        mame = parse_mame_trace(open(mame_trace).read().splitlines()) if os.path.exists(mame_trace) else []
        if not mame:
            sys.exit("MAME wrote no trace: check the Lua script's debugger commands with `mame psu -debug`")
        kept = drop_replaced(mame)
        if len(kept) != len(mame):
            print(f"dropped {len(mame) - len(kept)} MAME entries replaced by an exception or interrupt", file=sys.stderr)
        mame = kept
        vm = align(vm, mame)
        # a PSX trace difference always fails: there are no known ones
        ok = trace_ok("MAME", "", trace_verdict(vm, mame), True, {})
        print("cycles to reach the same instructions:")
        print("\n".join(drift(vm, mame)))

        ra, rb = open(vm_ram, "rb").read(), open(mame_ram, "rb").read()
        diffs = [i for i in range(0, min(len(ra), len(rb)), 4) if ra[i:i + 4] != rb[i:i + 4]]
        outside = []
        if args.bios:
            # under OpenBIOS the BIOS's own RAM isn't compared: it differs because MAME side-loads
            # at a frame boundary. The program's image is always compared, even where it overlaps
            hdr = open(exe, "rb").read()
            load = int.from_bytes(hdr[0x18:0x1C], "little") & 0x1FFFFFFF
            size = min(int.from_bytes(hdr[0x1C:0x20], "little"), len(hdr) - 0x800)
            bios = lambda i: not load <= i < load + size and any(s <= i < e for s, e in BIOS_RAM)
            outside = [i for i in diffs if bios(i)]
            diffs = [i for i in diffs if not bios(i)]
        if outside:
            print(f"{len(outside)} words differ outside the program, in the BIOS's area (not a failure)")
        program = os.path.basename(args.program)
        entries = [(r, count, why) for p, r, count, why in KNOWN_MAME_DIFFERENCES if p == program]
        diffs, held = known_words(diffs, entries, 0x80000000, "known MAME difference (not a failure)",
                                  "known difference changed")
        ok = ok and held
        if diffs:
            print(f"RAM differs in {len(diffs)} words, first at: " + ", ".join(f"{0x80000000 + i:08X}" for i in diffs[:8]))
            ok = ok and not strict_ram
        else:
            print("RAM matches")
        if args.wav:
            report_audio(vm_wav, mame_wav)
    sys.exit(0 if ok else 1)


def report_audio(vm_wav, mame_wav):
    """Prints how well the two left channels correlate; never a failure."""
    if not os.path.exists(mame_wav) or os.path.getsize(mame_wav) <= 44:
        print("audio correlation: MAME wrote no audio (report only)")
        return
    a, b = wav_left(vm_wav), wav_left(mame_wav)
    c, lag = correlation(a, b)
    print(f"audio correlation: {c:.2f} at lag {lag} (report only; necro-vm {len(a)} samples, MAME {len(b)})")


# --- The Mega Drive (--target genesis) --------------------------------------------------------
#
#     python3 tools/vm/compare.py --target genesis --necro target/release/necro \
#         --vm target/release/necro-vm [--frames 8] [--picture --out DIR] tests/vm/genesis/cpu.s
#
# Runs the ROM for --frames frames of time from reset in necro-vm (`necro-vm --target genesis`),
# MAME's genesis driver (tools/vm/genesis_mame.lua) and BlastEm 1.0's debugger
# (tools/vm/genesis_blastem.txt, run as a console with TMSS: tests/emulator/support/genesis_tmss.s
# stands in for its boot ROM). Compares the instruction traces (loops folded as for the
# PlayStation; BlastEm's only lists the PCs necro-vm reached, see the script) and the memories at
# the end: work RAM, VRAM, CRAM and VSRAM. Cycles are reported, not compared. A memory that
# differs fails for a tests/vm program, except in the KNOWN_*_DIFFERENCES; an example's are
# reported. Where BlastEm and MAME disagree on the VDP's timing, BlastEm is followed (the spec's
# rule), and MAME's difference is a KNOWN_MAME_DIFFERENCES entry.

GENESIS_MCLK = 53693175
GENESIS_FRAME_MCLK = 262 * 3420
# --frames by default on the Mega Drive: the KNOWN_GENESIS_TRACE_DIFFERENCES were counted over 8.
GENESIS_FRAMES = 8
GENESIS_MEMORIES = [("ram", 0xFF0000), ("vram", 0), ("cram", 0), ("vsram", 0)]

# Memory where MAME or BlastEm is known to differ from necro-vm, by program: (source file name,
# memory, ranges of addresses (end excluded), the number of 16-bit words that differ there, why
# and the reference that decides it). As for the PlayStation: listed, not a failure, but a
# different number of words is.
STACKED_PC = ("the PC an address error stacks: the MOVE's own here, as SingleStepTests' vectors have it; "
              "{} stacks the next word's (+2)")
VINT_HV = ("the HV counter around the VINT: the polling loop reads it every 38 clocks and each "
           "machine's beam starts a little off the others' (BlastEm's after the TMSS stand-in)")
Z80_RESET_AF = ("AF as the Z80's reset left it: FFFFh here, as Young's \"The Undocumented Z80 Documented\" "
                "gives it after a reset; {} has {}")
KNOWN_GENESIS_MAME_DIFFERENCES = [
    ("exceptions.s", "ram", [(0xFF002C, 0xFF002E), (0xFF004C, 0xFF004E)], 2, STACKED_PC.format("MAME 0.276")),
    ("exceptions.s", "ram", [(0xFF0040, 0xFF0044)], 2, VINT_HV),
    ("refresh.s", "ram", [(0xFF0010, 0xFF0020), (0xFF0100, 0xFF0300)], 264,
     "MAME 0.276 has no DRAM refresh wait and its beam starts elsewhere: the loops' HV readings and the "
     "sweeps differ (BlastEm's loop times are followed)"),
    ("vdp_dma.s", "ram", [(0xFF0000, 0xFF0002), (0xFFFDFE, 0xFFFE00)], 2,
     "MAME 0.276 fails check 4, the VRAM fill's bytes (BlastEm 1.0's pattern is followed, as wherever the two "
     "disagree on the VDP)"),
    ("vdp_dma.s", "vram", [(0x2000, 0x2002), (0x3000, 0x3010)], 9,
     "MAME 0.276 fills VRAM with the data word's bytes as they are, and stops before check 5's copy"),
    ("vdp_dma.s", "cram", [(0, 0x80)], 64, "MAME 0.276 keeps CRAM's unused bits, from its start-up"),
    ("vdp_dma.s", "vsram", [(0, 0x50)], 39, "MAME 0.276 keeps VSRAM's unused bits, from its start-up"),
    ("vdp_fifo.s", "ram", [(0xFF0000, 0xFF0002), (0xFF0010, 0xFF0020)], 9,
     "MAME 0.276 has no FIFO timing: its active and vblank bursts take the same time, so check 3 fails "
     "(BlastEm 1.0 passes it)"),
    ("vdp_ports.s", "ram", [(0xFF0000, 0xFF0002), (0xFF0010, 0xFF0014), (0xFFFDFA, 0xFFFE00)], 5,
     "MAME 0.276 fails check 6: reading the status doesn't clear a pending first word there (BlastEm 1.0 "
     "and necro-vm clear it: BlastEm is followed on the VDP); the program stops before the interrupts"),
    ("vdp_ports.s", "vram", [(0, 2), (0x42, 0x46)], 3, "MAME 0.276 stops at check 6, before check 7's write"),
    ("vdp_ports.s", "cram", [(2, 4)], 1, "MAME 0.276 keeps CRAM's unused bits"),
    ("z80_bus.s", "ram", [(0xFF0000, 0xFF0002)], 1,
     "MAME 0.276 fails check 3, the Z80's RAM written and read back (BlastEm 1.0 passes it)"),
    ("z80_cpu.s", "ram", [(0xFF0E00, 0xFF0E02)], 1, Z80_RESET_AF.format("MAME 0.276", "0040h")),
    ("z80_bank.s", "ram", [(0xFF0012, 0xFF0030)], 15,
     "MAME 0.276 charges a Z80 access to the 68000's bus nothing on either side (its counts are the Z80 RAM "
     "loop's), and has no DRAM refresh (larger 68000 counts); BlastEm 1.0's costs are followed (timing.rs)"),
    ("z80_int.s", "ram", [(0xFF0000, 0xFF0002), (0xFF0010, 0xFF0018), (0xFF0020, 0xFF0022)], 6,
     "MAME 0.276 takes one interrupt an INT whatever the handler (1 in every check), and its Z80 has not "
     "recorded check 7 when the 68000 looks, so check 1 fails; BlastEm 1.0's INT length is followed (timing.rs)"),
    ("ym_timers.s", "ram", [(0xFF0070, 0xFF0078), (0xFF00D0, 0xFF00DA)], 9,
     "MAME 0.276 reads the YM2612's status only at $A04000 and $4000 (0 at the other three addresses: "
     "BlastEm 1.0 is followed), and its Z80 counts timer A's 24 samples as 54 loops to 52 here"),
    ("ym_timers.s", "ram", [(0xFF0080, 0xFF00AA), (0xFF00DA, 0xFF00DC)], 12,
     "timer A's and B's counts in polling loops: MAME 0.276 has no DRAM refresh, so its loops are shorter "
     "and its counts a little larger (2 to 4%), and its Z80's PSG writes cost what RAM writes do (44 and 44 "
     "to 43 and 42); the timers' periods and B's free-running divider agree (timing.rs)"),
    ("ym_timers.s", "ram", [(0xFF012C, 0xFF012E)], 1,
     "the busy flag with two NOPs: MAME 0.276 ends it up to 4 clocks later, so one more read sees it busy "
     "(timing::YM_BUSY_TICKS)"),
]
KNOWN_GENESIS_BLASTEM_DIFFERENCES = [
    ("exceptions.s", "ram", [(0xFF002C, 0xFF002E), (0xFF004C, 0xFF004E)], 2, STACKED_PC.format("BlastEm 1.0")),
    ("exceptions.s", "ram", [(0xFF0040, 0xFF0044)], 2, VINT_HV),
    ("exceptions.s", "ram", [(0xFF0000, 0xFF0002), (0xFF0034, 0xFF003C), (0xFFFDFA, 0xFFFE00)], 5,
     "BlastEm 1.0 fails check 9, the trace exception: its second and third traced PCs are 03E0h and 0424h, "
     "not 03DEh and 03E0h (it skips an instruction); necro-vm follows the vectors"),
    ("refresh.s", "ram", [(0xFF0010, 0xFF0020), (0xFF0100, 0xFF0300)], 264,
     "the loops take the same clocks in both traces (44720, 36594, 44756/44758, 69102), but BlastEm's beam "
     "starts a few clocks off necro-vm's, so the HV readings and the sweeps' phase differ"),
    ("vdp_fifo.s", "ram", [(0xFF0010, 0xFF001A)], 5,
     "the bursts start 5 H counter steps apart (each machine's beam starts off the other's) and take 193 and "
     "104 clocks there to 185 and 106 here: the slot positions are not settled"),
    ("vdp_ports.s", "ram", [(0xFF0012, 0xFF0014), (0xFFFDFE, 0xFFFE00)], 2,
     "HINTs taken while waiting for the first: 1 there, 2 here, as the beam's phase against the program "
     "differs by a few clocks"),
    ("z80_cpu.s", "ram", [(0xFF0E00, 0xFF0E56)], 24,
     Z80_RESET_AF.format("BlastEm 1.0", "0000h") + "; and BlastEm 1.0's Z80 has no MEMPTR (BIT n,(HL)'s X and Y), "
     "no Q (SCF and CCF take X and Y from A alone) and other X and Y for LD A,I and LD A,R: necro-vm follows "
     "SingleStepTests' vectors and the MEMPTR notes, as MAME 0.276 does (its words agree)"),
    ("z80_bank.s", "ram", [(0xFF0012, 0xFF0030)], 13,
     "the Z80's counts differ by one or two and the busy 68000's by 1%: BlastEm 1.0 charges each access a "
     "fixed time, necro-vm arbitrates (the Z80 waits for the 68000's bus cycle, the 68000 only when it wants "
     "its bus, so the quiet 68000 loses less), and a VDP read through the window costs more there (205/900); "
     "timing.rs has the table"),
    ("ym_timers.s", "ram", [(0xFF0080, 0xFF00AA), (0xFF00D4, 0xFF00D6), (0xFF00DA, 0xFF00DC)], 13,
     "timer A's and B's counts in polling loops: BlastEm 1.0 charges each $A04000 access about 1.5 clocks "
     "(27.5-clock loops to 26 here) and its timer A first overflows a sample later; its Z80 loops count 54 "
     "and 45/44 to 52 and 43/42; the periods and B's free-running divider agree (timing.rs)"),
    ("ym_timers.s", "ram", [(0xFF010C, 0xFF010E)], 1,
     "the busy flag with one NOP: BlastEm 1.0 ends it up to 4 clocks sooner, so one read fewer sees it busy "
     "(timing::YM_BUSY_TICKS)"),
]

# Traces known to part, by (reference, source file name): (where, necro-vm's PC there, why), where
# counted after folding loops (tools/vm/compare.py --target genesis on the box, 8 frames). A
# tests/vm program's trace may part only there, or later at that PC (a loop before it ran other
# counts); an example's may part anyway (it polls the beam, and the references' beams start a
# little off necro-vm's).
KNOWN_GENESIS_TRACE_DIFFERENCES = {
    ("MAME", "refresh.s"): (353, 0x2F2, "the sync loops run other counts: MAME 0.276 has no refresh and its beam "
                                        "starts elsewhere"),
    ("MAME", "sound_levels.s"): (23, 0x554, "the wait loop at $50E-$514 runs another count: MAME 0.276 has no "
                                            "refresh, so the VINT lands elsewhere in it (memories match both)"),
    ("MAME", "vdp_dma.s"): (83, 0x2FE, "MAME 0.276 fails check 4 (the VRAM fill)"),
    ("MAME", "vdp_fifo.s"): (94, 0x29A, "MAME 0.276 fails check 3 (no FIFO timing)"),
    ("MAME", "vdp_ports.s"): (96, 0x458, "MAME 0.276 fails check 6 (a status read doesn't clear a pending first "
                                         "word)"),
    ("MAME", "z80_bus.s"): (27, 0x274, "MAME 0.276 fails check 3 (the Z80's RAM)"),
    ("MAME", "z80_bank.s"): (134, 0x38C, "the first sync loop runs another count: MAME 0.276's beam starts "
                                         "elsewhere"),
    ("MAME", "z80_int.s"): (44, 0x2D4, "MAME 0.276 fails check 1 (its Z80 is an interrupt behind)"),
    ("BlastEm", "vdp_ports.s"): (138, 0x460, "BlastEm 1.0 takes no interrupt while its debugger has a breakpoint on "
                                             "every instruction, so its traced run never enters the VINT handler"),
}

DIRECTIVES = {"dc.b", "dc.w", "dc.l", "dcb.b", "dcb.w", "dcb.l", "ds.b", "ds.w", "ds.l", "incbin", "equ"}


def assembly_of(program, tmp):
    """The options that make necro keep the assembly of a Ghoul program: its listing's lines are the assembly's."""
    return ["--asm", os.path.join(tmp, "program.s")] if program.endswith(".ghoul") else []


def code_addresses(listing, root):
    """The address of every instruction of a ROM, from necro's --listing ("ADDR  BYTES  file:line"
    for each line that made bytes): lines whose source is a directive (dc, dcb, ds, incbin, or
    one starting with a dot) are data. A Ghoul program's have the assembly's line first. Source paths are taken from `root`."""
    sources, out = {}, set()
    for line in listing:
        m = re.match(r"([0-9A-F]{6})  ([0-9A-F]{2}(?: [0-9A-F]{2})*)\s+(\S+):(\d+)(?: <- .*)?$", line.strip())
        if not m:
            continue
        path = m.group(3)
        if path not in sources:
            full = path if os.path.isabs(path) else os.path.join(root, path)
            sources[path] = []
            if os.path.exists(full):
                with open(full, encoding="utf8", errors="replace") as f:
                    sources[path] = f.read().splitlines()
        text = sources[path][int(m.group(4)) - 1] if int(m.group(4)) <= len(sources[path]) else ""
        text = re.sub(r"^\s*[A-Za-z_.][\w.]*:", "", text.split(";")[0]).split()
        if text and not text[0].startswith(".") and text[0].lower() not in DIRECTIVES and \
                (len(text) < 2 or text[1].lower() != "equ"):
            out.add(int(m.group(1), 16))
    return out


def parse_genesis_mame_trace(lines):
    """MAME's 68000 trace: "CYCLES PPPPPP: disassembly" (6-digit PCs), the cycle count from tracelog
    on the same line or the one before, as parse_mame_trace."""
    out, pending = [], None
    for line in lines:
        m = re.match(r"\s*(?:(\d+)\s+)?([0-9A-Fa-f]{6}):", line)
        if m:
            out.append((int(m.group(1)) if m.group(1) else pending, int(m.group(2), 16)))
            pending = None
        elif re.fullmatch(r"\s*\d+\s*", line):
            pending = int(line)
    return out


def parse_blastem_trace(lines, divider=7):
    """The "T PC CYCLE" lines of the BlastEm script's breakpoints: (CPU clock, pc). CYCLE is
    master clocks, printed as a signed 32-bit number at the instruction's start: it is unwrapped,
    turned into CPU clocks (`divider` master clocks each: 7 for the 68000, 15 for the Master
    System's Z80), and moved to the instruction's end (the next one's start), as necro-vm counts;
    the last line, with no end, is dropped."""
    starts, base, last = [], 0, None
    for line in lines:
        # the debugger's prompts ("> ") may come first on the line
        m = re.search(r"(?:^|\s)T ([0-9A-Fa-f]+) (-?\d+)\s*$", line)
        if not m:
            continue
        pc, c = int(m.group(1), 16), int(m.group(2)) & 0xFFFFFFFF
        if last is not None and c + base < last:
            base += 1 << 32
        last = c + base
        starts.append((last // divider, pc))
    return [(starts[k + 1][0], pc) for k, (_, pc) in enumerate(starts[:-1])]


def swap_words(b):
    """Bytes of 16-bit words swapped in pairs (little-endian words to address order)."""
    out = bytearray(b)
    out[0::2], out[1::2] = b[1::2], b[0::2]
    return bytes(out)


def word_differences(a, b):
    """Byte offsets of the 16-bit words where a and b differ (over the shorter of the two)."""
    return [i for i in range(0, min(len(a), len(b)) - 1, 2) if a[i:i + 2] != b[i:i + 2]]


def blastem_sections(template):
    """The template's sections (see tools/vm/genesis_blastem.txt), comments dropped."""
    sec, cur = {}, None
    for line in template.splitlines():
        if line.startswith("#"):
            continue
        if line.startswith("@"):
            cur = line[1:].strip()
            sec[cur] = []
        elif cur:
            sec[cur].append(line)
    return sec


def blastem_filler(sec, **values):
    """A function that fills a section's lines in, a {clear} line standing for the @clear section."""
    def fill(lines, **kw):
        out = []
        for line in lines:
            out += fill(sec.get("clear", [])) if line == "{clear}" else [line.format(**values, **kw)]
        return out
    return fill


def blastem_script(template, pcs, entry, frames, offset, out, frame_mclk=GENESIS_FRAME_MCLK):
    """The traced run's BlastEm debugger script: a breakpoint on each of `pcs`."""
    sec = blastem_sections(template)
    fill = blastem_filler(sec, frames=frames, limit=frames * frame_mclk - offset, out=out)
    script = fill(sec["start"])
    for n, pc in enumerate(pcs):
        script += fill(sec["each"], n=n, pc=f"{pc:X}")
        if pc == entry:
            script += fill(sec["entry"])
        script += fill(sec["stop"]) + fill(sec["save"]) + fill(sec["next"])
    return "\n".join(script + fill(sec["end"])) + "\n"


def blastem_memory_script(template, entry, frames, out):
    """The second run's script: no trace, the memories saved after `frames` frames."""
    sec = blastem_sections(template)
    return "\n".join(blastem_filler(sec, frames=frames, entry=f"{entry:X}", out=out)(sec["memory"])) + "\n"


def trace_verdict(vm, other, name="MAME", prefix="", digits=8):
    """Prints how `other`'s instruction trace compares with necro-vm's (both already aligned), PCs
    in `digits` hex digits, each line after `prefix`. Returns (same, k, pc): whether they match
    (a trace that ends partway round a loop the other goes on with still does), and where they
    part, after folding loops, with necro-vm's PC there; when they match, k is how many entries
    were compared after folding loops, and pc None."""
    a, b = collapse([pc for _, pc in vm]), collapse([pc for _, pc in other])
    k = first_difference(a, b)
    ended = k is not None and next((n for n, x in [("necro-vm", a), (name, b)] if ends_mid_loop(x, k)), None)
    if ended:
        short, longer = (a, b) if ended == "necro-vm" else (b, a)
        print(f"{prefix}instructions match: {k} after folding loops, then {ended}'s trace ends partway round a loop "
              f"(necro-vm ran {len(vm)}, {name} {len(other)})")
        print(f"  at {k}: {ended}'s trace ended at {short[-1]:0{digits}X}, partway round the loop; "
              f"the other trace goes on to {longer[k]:0{digits}X}")
        return True, k, None
    if k is None:
        print(f"{prefix}instructions match: {min(len(a), len(b))} after folding loops "
              f"(necro-vm ran {len(vm)}, {name} {len(other)})")
        return True, min(len(a), len(b)), None
    print(f"{prefix}instructions differ at {k} (after folding loops):")
    for j in range(max(0, k - 5), min(k + 6, len(a), len(b))):
        print(f"  {'>' if j == k else ' '} necro-vm {a[j]:0{digits}X}   {name} {b[j]:0{digits}X}")
    return False, k, a[k] if k < len(a) else None


def compare_traces(name, vm, other, digits=6, clocks="68000 clocks"):
    """Prints how `other`'s trace compares with necro-vm's; returns trace_verdict's (same, k, pc)."""
    if not other:
        print(f"{name}: no trace")
        return False, 0, None
    vm = align(vm, other)
    verdict = trace_verdict(vm, other, name, f"{name}: ", digits)
    print(f"  cycles to reach the same instructions ({clocks}), necro-vm vs {name}:")
    print("\n".join(l.replace("MAME", name) for l in drift(vm, other)))
    return verdict


def trace_ok(name, program, verdict, strict, known=None):
    """Whether a trace comparison passes, given trace_verdict's (same, k, pc): a difference fails
    only a tests/vm program, and not when `known` (KNOWN_GENESIS_TRACE_DIFFERENCES by default)
    expects it, unless it comes earlier than the entry says or at another of necro-vm's PCs. A
    known difference that is gone fails too, so that its entry is dropped; but traces that match
    only as far as they go, not reaching the entry's index, don't tell, and pass."""
    known = KNOWN_GENESIS_TRACE_DIFFERENCES if known is None else known
    same, k, pc = verdict
    entry = known.get((name, program))
    if entry is None:
        return same or not strict
    at, at_pc, why = entry
    where = f"at {at}, necro-vm at {at_pc:06X}"
    if same and k is not None and k <= at:
        print(f"{name}: known trace difference not reached: the traces match for the {k} entries they have "
              f"(expected {where}; run more --frames): {why}")
        return True
    if same:
        print(f"{name}: known trace difference gone (expected {where}): {why}")
        return not strict
    if k < at or pc != at_pc:
        pc = "past its end" if pc is None else f"{pc:06X}"
        print(f"{name}: known trace difference moved: expected {where}, got at {k}, necro-vm at {pc}: {why}")
        return not strict
    print(f"{name}: known trace difference (not a failure), {where}: {why}")
    return True


def known_words(diffs, entries, base, said, changed, unit="word"):
    """Takes the words `entries` ((ranges, count, why) each) expect out of `diffs` (byte offsets
    from `base`), printing each entry after `said`, or after `changed` when it no longer finds
    its count. Returns the words left and whether every entry held."""
    found, ok = set(), True
    for ranges, count, why in entries:
        words = [i for i in diffs if any(s <= base + i < e for s, e in ranges)]
        found.update(words)
        if len(words) == count:
            print(f"{said}: {count} {unit}{'s' if count != 1 else ''}: {why}")
        else:
            ok = False
            print(f"{changed}: expected {count}, got {len(words)}: {why}")
    return [i for i in diffs if i not in found], ok


def compare_memories(name, program, vm_dir, other_dir, known, strict):
    """Compares the four memories; prints the differences, returns False on an unexcused one when strict."""
    ok = True
    for mem, base in GENESIS_MEMORIES:
        pa, pb = os.path.join(vm_dir, mem + ".bin"), os.path.join(other_dir, mem + ".bin")
        if not os.path.exists(pb) or os.path.getsize(pb) != os.path.getsize(pa):
            print(f"{name}: no {mem} dump" if not os.path.exists(pb) else
                  f"{name}: its {mem} dump is {os.path.getsize(pb)} bytes, not {os.path.getsize(pa)}")
            ok = ok and not strict
            continue
        a, b = open(pa, "rb").read(), open(pb, "rb").read()
        entries = [(ranges, count, why) for p, m, ranges, count, why in known if p == program and m == mem]
        diffs, held = known_words(word_differences(a, b), entries, base,
                                  f"{name}: known difference in {mem} (not a failure)",
                                  f"{name}: known difference in {mem} changed")
        ok = ok and held
        if diffs:
            print(f"{name}: {mem} differs in {len(diffs)} words: " + ", ".join(
                f"{base + i:06X} {a[i:i + 2].hex().upper()}/{b[i:i + 2].hex().upper()}" for i in diffs[:8]))
            ok = ok and not strict
        else:
            print(f"{name}: {mem} matches")
    return ok


def png_read(path):
    """(width, height, rows of (r, g, b)) of an 8-bit RGB or RGBA PNG, as MAME writes its snapshots."""
    import struct
    import zlib
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos, idat = 8, b""
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            w, h, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
            assert depth == 8 and ctype in (2, 6) and not interlace, "only 8-bit RGB(A), not interlaced"
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    bpp = 3 if ctype == 2 else 4
    raw, stride, prev, rows, i = zlib.decompress(idat), w * bpp, bytearray(w * bpp), [], 0
    for _ in range(h):
        f, line = raw[i], bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b, c = prev[x], prev[x - bpp] if x >= bpp else 0
            if f == 1:
                line[x] = (line[x] + a) & 255
            elif f == 2:
                line[x] = (line[x] + b) & 255
            elif f == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append([tuple(line[x:x + 3]) for x in range(0, stride, bpp)])
        prev = line
    return w, h, rows


def png_write(path, rows):
    """Writes rows of (r, g, b) as an 8-bit RGB PNG."""
    import struct
    import zlib
    h, w = len(rows), len(rows[0])
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    raw = b"".join(b"\0" + bytes(v for p in row for v in p) for row in rows)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def md_level(v, shade=0):
    """A 3-bit colour component as 0-255, shaded, as web/md-view.js's level()."""
    return v * 18 if shade == 1 else 126 + v * 18 if shade == 2 else v * 36


def frame_rows(fb, w, h):
    """necro-vm's frame buffer (320x240 big-endian words: bits 8-0 BGR, bits 10-9 the shade) as
    rows of (r, g, b), with md-view.js's colour levels."""
    rows = []
    for y in range(h):
        row = []
        for x in range(w):
            p = fb[(y * 320 + x) * 2] << 8 | fb[(y * 320 + x) * 2 + 1]
            sh = (p >> 9) & 3
            sh = 0 if sh == 3 else sh
            row.append((md_level(p & 7, sh), md_level(p >> 3 & 7, sh), md_level(p >> 6 & 7, sh)))
        rows.append(row)
    return rows


def compare_pictures(ours, mame):
    """The number of pixels that differ between two pictures of the same size, and a difference image.
    MAME's colour levels are not md-view.js's (its DAC isn't linear), so colours are not compared by
    value: each of necro-vm's colours is matched with the MAME colour most of its pixels have, and a
    pixel differs when MAME has another colour there (or when two of ours share one of MAME's)."""
    pairs = collections.Counter((pa, pb) for ra, rb in zip(ours, mame) for pa, pb in zip(ra, rb))
    match, taken = {}, set()
    for (pa, pb), _ in pairs.most_common():
        if pa not in match and pb not in taken:
            match[pa] = pb
            taken.add(pb)
    diff, n = [], 0
    for ra, rb in zip(ours, mame):
        row = []
        for pa, pb in zip(ra, rb):
            same = match.get(pa) == pb
            n += not same
            row.append((40, 40, 40) if same else (255, 0, 255))
        diff.append(row)
    return n, diff


def pad_rom(rom):
    """MAME takes a cartridge whose size is a power of two (at least 128 KB): padded with FFh."""
    n = 1 << 17
    while n < len(rom):
        n *= 2
    return rom + b"\xff" * (n - len(rom))


def replace_once(text, old, new):
    """text with `old` replaced by `new`, which must happen exactly once."""
    if text.count(old) != 1:
        sys.exit(f"expected one {old!r} in BlastEm's default.cfg, found {text.count(old)}")
    return text.replace(old, new)


def vm_start(lines):
    """The 68000 clock necro-vm's first instruction started at, from its trace's
    "# first instruction starts at cycle N" line (0 without one)."""
    for line in lines:
        m = re.fullmatch(r"# first instruction starts at cycle (\d+)", line.strip())
        if m:
            return int(m.group(1))
    return 0


def genesis_main(args):
    program = os.path.basename(args.program)
    strict = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with (contextlib.nullcontext(args.keep) if args.keep else tempfile.TemporaryDirectory()) as tmp:
        tmp = os.path.abspath(tmp)
        rom = os.path.join(tmp, "program.bin")
        listing = os.path.join(tmp, "program.lst")
        run([os.path.abspath(args.necro), "-t", "genesis", "-o", rom, "--listing", listing, *assembly_of(args.program, tmp),
             args.program])
        data = pad_rom(open(rom, "rb").read())
        open(rom, "wb").write(data)
        entry = int.from_bytes(data[4:8], "big")

        vm_dir, vm_trace = os.path.join(tmp, "vm"), os.path.join(tmp, "vm.txt")
        vm_wav, mame_wav, bl_wav = (os.path.join(tmp, n) for n in ("vm.wav", "mame.wav", "blastem.raw"))
        r = run([os.path.abspath(args.vm), "--target", "genesis", rom, "--frames", str(args.frames),
                 "--trace", vm_trace, "--dump", vm_dir] + (["--wav", vm_wav] if args.wav else []))
        if r.stderr:
            print(r.stderr.strip())
        vm_lines = open(vm_trace).read().splitlines()
        vm = parse_vm_trace(vm_lines)

        # MAME
        mame_dir, mame_trace = os.path.join(tmp, "mame"), os.path.join(tmp, "mame.txt")
        os.makedirs(mame_dir, exist_ok=True)
        lua = os.path.join(tmp, "genesis.lua")
        snap = os.path.join(tmp, "snap")
        script = open(os.path.join(HERE, "genesis_mame.lua")).read()
        script = (script.replace("{ENTRY}", f"{entry:X}").replace("{TRACE}", mame_trace)
                  .replace("{CLOCK}", str(GENESIS_MCLK / 7)).replace("{OUT}", mame_dir)
                  .replace("{CYCLES}", str(args.frames * GENESIS_FRAME_MCLK / 7))
                  .replace("{SNAPSHOT}", "true" if args.picture else "false"))
        open(lua, "w").write(script)
        sound = ["-wavwrite", mame_wav, "-samplerate", "53267"] if args.wav else []
        subprocess.run(["mame", "genesis", "-cart", rom, "-debug", "-debugger", "none", "-video", "none",
                        "-sound", "none", *sound, "-nothrottle", "-skip_gameinfo", "-seconds_to_run",
                        str(args.frames // 60 + 30), "-snapshot_directory", snap, "-autoboot_script", lua],
                       capture_output=True, text=True, timeout=1800)
        mame = parse_genesis_mame_trace(open(mame_trace).read().splitlines()) if os.path.exists(mame_trace) else []

        # BlastEm, as a console with TMSS (genesis_tmss.s for its boot ROM)
        bl_dir = os.path.join(tmp, "blastem")
        home = os.path.join(tmp, "home")
        os.makedirs(bl_dir, exist_ok=True)
        os.makedirs(os.path.join(home, ".config", "blastem"), exist_ok=True)
        tmss = os.path.join(tmp, "tmss.md")
        run([os.path.abspath(args.necro), "-t", "68000", "-o", tmss,
             os.path.join(ROOT, "tests", "emulator", "support", "genesis_tmss.s")])
        cfg = open(os.path.join(os.path.dirname(shutil.which("blastem")), "default.cfg")).read()
        cfg = replace_once(cfg, "\tmodel md1va3\n}", f"\tmodel md1va6\n\ttmss_path {tmss}\n}}")
        # a 3-button pad in port 1 and nothing in port 2, as necro-vm's machine has
        cfg = replace_once(cfg, "\tdevices {\n\t\t1 gamepad6.1\n\t\t2 gamepad6.2\n",
                           "\tdevices {\n\t\t1 gamepad3.1\n\t\t2 none\n")
        # for --wav's recording: 16-bit samples, and BlastEm's low-pass filter (its model of the
        # console's output stage) out of the way, as necro-vm and MAME have none
        cfg = replace_once(cfg, "\tformat f32\n", "\tformat s16\n")
        cfg = replace_once(cfg, "\tlowpass_cutoff 3390\n", "\tlowpass_cutoff 24000\n")
        open(os.path.join(home, ".config", "blastem", "blastem.cfg"), "w").write(cfg)
        # BlastEm's script counts from the start of the cartridge's first instruction: less the
        # clocks necro-vm ran before its own first instruction started, it stops when necro-vm does
        offset = vm_start(vm_lines) * 7
        # a breakpoint on every instruction of the ROM, and on every PC necro-vm ran (RAM too)
        pcs = sorted({pc for _, pc in vm} | code_addresses(open(listing).read().splitlines(), os.getcwd()))
        bl_script = os.path.join(tmp, "blastem.txt")
        open(bl_script, "w").write(blastem_script(open(os.path.join(HERE, "genesis_blastem.txt")).read(), pcs,
                                                  entry, args.frames, offset, bl_dir))
        bl_memory = os.path.join(tmp, "blastem-memory.txt")
        open(bl_memory, "w").write(blastem_memory_script(open(os.path.join(HERE, "genesis_blastem.txt")).read(),
                                                         entry, args.frames, bl_dir))
        bl_log, bl_memory_log = os.path.join(tmp, "blastem.log"), os.path.join(tmp, "blastem-memory.log")
        for script_path, log_path in ((bl_script, bl_log), (bl_memory, bl_memory_log)):
            with open(script_path) as stdin, open(log_path, "w") as log:
                try:
                    subprocess.run(["xvfb-run", "-a", "blastem", "-t", "-d", rom], stdin=stdin, stdout=log,
                                   stderr=subprocess.STDOUT, timeout=120 + 30 * args.frames,
                                   env=dict(os.environ, HOME=home, SDL_AUDIODRIVER="dummy"))
                except subprocess.TimeoutExpired:
                    print(f"BlastEm: timed out ({os.path.basename(script_path)})")
        if args.wav:
            # a third run, without the debugger, its sound to a file through SDL's disk driver; it
            # runs faster than real time (no delay), and is stopped after enough of it
            seconds = args.frames / 60
            with open(os.path.join(tmp, "blastem-audio.log"), "w") as log:
                subprocess.run(["timeout", str(int(20 + seconds)), "xvfb-run", "-a", "blastem", rom], stdout=log,
                               stderr=subprocess.STDOUT,
                               env=dict(os.environ, HOME=home, SDL_AUDIODRIVER="disk", SDL_DISKAUDIOFILE=bl_wav,
                                        SDL_DISKAUDIODELAY="0"))
        for mem in ("cram", "vsram"):    # BlastEm's save/w writes the host's little-endian words
            p = os.path.join(bl_dir, mem + ".bin")
            if os.path.exists(p):
                open(p, "wb").write(swap_words(open(p, "rb").read()))
        bl_lines = open(bl_log, errors="replace").read().splitlines()
        blastem = parse_blastem_trace(bl_lines)
        bl_memory_lines = open(bl_memory_log, errors="replace").read().splitlines()
        regs = [l for l in bl_memory_lines if re.match(r"^>?\s*(d[0-7]|a[0-7]|sr|pc): ", l)]
        if regs:
            print("BlastEm's registers at the end: " + " ".join(l.lstrip("> ").replace(": ", "=") for l in regs))

        ok = True
        if not mame:
            print("MAME wrote no trace: check tools/vm/genesis_mame.lua with `mame genesis -debug`")
            ok = False
        else:
            ok &= trace_ok("MAME", program, compare_traces("MAME", vm, mame), strict)
        ok &= trace_ok("BlastEm", program, compare_traces("BlastEm", vm, blastem), strict)
        ok &= compare_memories("MAME", program, vm_dir, mame_dir, KNOWN_GENESIS_MAME_DIFFERENCES, strict)
        ok &= compare_memories("BlastEm", program, vm_dir, bl_dir, KNOWN_GENESIS_BLASTEM_DIFFERENCES, strict)

        if args.wav:
            # BlastEm's recording starts with its boot (the TMSS stand-in's) in silence: up to 8 s
            refs = {"MAME": wav_left(mame_wav) if os.path.exists(mame_wav) and os.path.getsize(mame_wav) > 44 else [],
                    "BlastEm": raw_left(bl_wav, 8 + args.frames / 60) if os.path.exists(bl_wav) else []}
            report_genesis_audio(wav_left(vm_wav), refs)

        if args.picture:
            out = args.out or tmp
            os.makedirs(out, exist_ok=True)
            shots = sorted(os.path.join(dp, f) for dp, _, fs in os.walk(snap) for f in fs if f.endswith(".png"))
            if not shots:
                print("picture: MAME wrote no snapshot")
            else:
                w, h, theirs = png_read(shots[-1])
                ours = frame_rows(open(os.path.join(vm_dir, "frame.bin"), "rb").read(), min(w, 320), min(h, 240))
                n, diff = compare_pictures(ours, theirs)
                png_write(os.path.join(out, "necro-vm.png"), ours)
                png_write(os.path.join(out, "mame.png"), theirs)
                png_write(os.path.join(out, "difference.png"), diff)
                print(f"picture: {n} of {len(ours) * len(ours[0])} pixels differ from MAME's {w}x{h} snapshot "
                      f"(report only; PNGs in {out})")
    return 0 if ok else 1


# --- The NES (--target nes) -------------------------------------------------------------------
#
#     python3 tools/vm/compare.py --target nes --necro target/release/necro \
#         --vm target/release/necro-vm [--frames 1200] [--picture --out DIR] [--wav] tests/vm/nes/race.s
#
# Runs the cartridge for --frames frames from power-on in necro-vm (`necro-vm nes`) and in MAME's
# nes driver (tools/vm/nes_mame.lua), and compares the 2 KB of RAM. The tests/vm/nes programs store
# their measurements in RAM and end in a loop with $A5 at $07FF (common.inc), so the frame they are
# stopped on doesn't matter; for them a RAM difference fails, except the KNOWN_NES_MAME_DIFFERENCES,
# and so does a side that didn't finish. An example's differences are reported. --picture compares
# the last frame (MAME's snapshot with necro-vm's --dump-frame, colour for colour as for the Mega
# Drive: MAME's palette is not necro-vm's); --wav correlates the two sides' audio. Both are reports.
#
# --ref mesen runs Mesen2 instead (tools/vm/nes_mesen.lua under its test runner, through the image's
# `mesen` wrapper): cycle-accurate where MAME is line-granular, it is the reference for the timings
# in crates/necro-vm/src/nes/timing.rs. Its test runner has no audio, so --wav only reports that;
# --picture compares its last frame (Mesen2's palette, colour for colour again).

NES_FRAMES = 1200
NES_DONE = 0x7FF

# RAM where MAME 0.276 is known to differ from necro-vm, by program: (source file name, ranges of
# addresses (end excluded), the number of bytes that differ there, why and the reference that
# decides it). Listed, not a failure; but a different number of bytes is.
KNOWN_NES_MAME_DIFFERENCES = [
    ("power.s", [(0x7F1, 0x7F2), (0x7F4, 0x7F5)], 2,
     "MAME 0.276 starts with X = $80 and Z set (P = $36 as PHP pushes it); the wiki's \"CPU power up state\": "
     "A, X, Y = 0, Z = C = 0, I = 1 (P = $34)"),
    ("power.s", [(0x7F5, 0x7F6)], 1,
     "the first $2002 read: MAME 0.276 has $00; the wiki's \"PPU power up state\": \"+0+x xxxx\", the vertical "
     "blank and overflow flags often set ($A0 here)"),
    ("power.s", [(0x7F7, 0x7FA)], 3,
     "the first vertical blank: MAME 0.276's comes about 2,500 cycles after the wiki's \"around 27384\" (2487 "
     "polls of 12 cycles to 2277); the second count is a poll less from the phase that leaves"),
    ("race.s", [(0x300, 0x348)], 4,
     "MAME 0.276 has no $2002 race: a read a dot before the flag rises reads it set and the NMI comes, a read on "
     "its dot or the next doesn't stop the NMI; the wiki's \"PPU frame timing\" and \"NMI\" (followed here)"),
    ("nmi.s", [(0x301, 0x302)], 1,
     "the NMI's round for j = 1: MAME 0.276 takes it after the next instruction (a cycle later); here the flag "
     "rises on the last dot of the JMP's second cycle and the NMI is polled at the end of its third, as the "
     "wiki's NMI (\"at the same point\" as the flag) and the 6502's penultimate-cycle polling give"),
    ("nmi.s", [(0x004, 0x005), (0x1FE, 0x1FF), (0x308, 0x30E)], 8,
     "the intervals between NMIs: the same 5926/5927 counts of 29780 2/3 cycles a frame, in the other phase, "
     "after the arrival a cycle later (and a byte of the count and the stacked return with them)"),
    ("sprite0.s", [(0x300, 0x31B)], 27,
     "MAME 0.276 sets sprite 0 hit 91 cycles later and at the same time for X = 40, 41 and 42: once a line, not "
     "at the pixel; the wiki's \"PPU rendering\" (the hit at the pixel, x = 0 as if at cycle 2) is followed"),
    ("overflow.s", [(0x300, 0x309)], 9,
     "MAME 0.276 sets sprite overflow 185 cycles (555 dots) later, at the start of line 101; the wiki's \"PPU "
     "sprite evaluation\" sets it during line 99's evaluation (dots 65-256), here on dot 130"),
    ("frameirq.s", [(0x300, 0x312)], 3,
     "MAME 0.276's frame IRQ flag reads set 29830 cycles after the $4017 write, whatever the write's parity; here "
     "29832 after a write on a get cycle, 29831 on a put cycle: the reset on the first get cycle 3 or more cycles "
     "after the write (the wiki's \"APU Frame Counter\"), the flag on 29828 of the sequence (APU cycle 14914), "
     "seen by that cycle's read (as Mesen2 2.1.1 has it)"),
    ("oamdma.s", [(0x312, 0x31B)], 1,
     "MAME 0.276's OAM DMA takes 513 cycles at either parity; the wiki's \"DMA\": 513 or 514, with an alignment "
     "cycle when the first get would fall on a put cycle (514 here for the odd write)"),
    ("dmcdma.s", [(0x309, 0x324)], 15,
     "MAME 0.276 doesn't halt the CPU for the DMC's fetches; the wiki's \"DMA\": a load DMA takes 3 cycles, a "
     "reload 4 (3 and 3 + 16 x 4 = 67 here)"),
    ("oddframe.s", [(0x300, 0x309)], 1,
     "the reference poll whose read lands a dot before the flag rises: here the flag doesn't rise that frame and "
     "the poll goes round a frame more (race.s's case); MAME 0.276 has no race"),
]


# The same for Mesen2 (--ref mesen; the version in tools/docker/Dockerfile).
KNOWN_NES_MESEN_DIFFERENCES = [
    ("power.s", [(0x7F5, 0x7F6)], 1,
     "the first $2002 read: Mesen2 2.1.1 has $00; the wiki's \"PPU power up state\": \"+0+x xxxx\", the vertical "
     "blank and overflow flags often set ($A0 here)"),
    ("power.s", [(0x7F7, 0x7FA)], 2,
     "the first vertical blank: Mesen2 2.1.1's PPU starts 27 dots behind this one (on line 0 dot 25 at the first "
     "instruction, here dot 52), so its flag reads set a poll later (2278 polls of 12 cycles to 2277; the second "
     "count a poll less); the wiki's \"around 27384\" is followed (timing::POWER_ON_DOT)"),
    ("sprite0.s", [(0x300, 0x31B)], 1,
     "Mesen2 2.1.1's sprite 0 hit comes a dot earlier than this one's (as if on the pixel's own dot x + 1, not "
     "x + 2): read a cycle earlier for X = 40 only; the wiki's \"PPU OAM\" (hits \"act as if the image starts at cycle 2\") is "
     "followed (timing::SPRITE0_HIT_LAG)"),
]


def byte_differences(a, b):
    """The offsets where two memories differ (over the shorter one)."""
    return [i for i in range(min(len(a), len(b))) if a[i] != b[i]]


def ppm_read(path):
    """(width, height, rows of (r, g, b)) of a binary PPM (P6, maxval 255), as `necro-vm nes --dump-frame`
    writes it."""
    data = open(path, "rb").read()
    fields, pos = [], 0
    while len(fields) < 4:
        while data[pos:pos + 1].isspace():
            pos += 1
        if data[pos:pos + 1] == b"#":
            pos = data.index(b"\n", pos)
            continue
        end = pos
        while not data[end:end + 1].isspace():
            end += 1
        fields.append(data[pos:end])
        pos = end
    assert fields[0] == b"P6" and fields[3] == b"255", "only binary PPMs with maxval 255"
    w, h = int(fields[1]), int(fields[2])
    pix = data[pos + 1:pos + 1 + w * h * 3]
    return w, h, [[tuple(pix[(y * w + x) * 3:(y * w + x) * 3 + 3]) for x in range(w)] for y in range(h)]


def nes_report(vm, mame, diffs, limit=48):
    """The bytes at offsets `diffs` (the first `limit`) as lines of "addr necro-vm/MAME" pairs, 8 to a line."""
    diffs = diffs[:limit]
    return ["  " + "  ".join(f"{i:04X} {vm[i]:02X}/{mame[i]:02X}" for i in diffs[k:k + 8])
            for k in range(0, len(diffs), 8)]


def nes_finished(ram):
    """The program reached common.inc's finish: $A5 at $07FF."""
    return len(ram) > NES_DONE and ram[NES_DONE] == 0xA5


def mesen_script(template, frames, out, picture=""):
    """tools/vm/nes_mesen.lua with its placeholders filled in."""
    return template.replace("{FRAMES}", str(frames)).replace("{OUT}", out).replace("{PICTURE}", picture)


def mesen_command(lua, rom, frames):
    """The image's `mesen` wrapper running Mesen2's test runner on `rom` with `lua`, its timeout (in seconds of
    wall clock) a generous bound for `frames` frames."""
    return ["mesen", "--testRunner", f"--timeout={frames // 30 + 120}", lua, rom]


def nes_mame(args, rom, tmp):
    """Runs MAME; returns the RAM dump's path, the picture (rows of (r, g, b)) or None, and the WAV's path."""
    mame_ram, mame_wav, snap = (os.path.join(tmp, n) for n in ("mame.bin", "mame.wav", "snap"))
    lua = os.path.join(tmp, "nes.lua")
    script = open(os.path.join(HERE, "nes_mame.lua")).read()
    open(lua, "w").write(script.replace("{FRAMES}", str(args.frames)).replace("{OUT}", mame_ram)
                         .replace("{SNAPSHOT}", "true" if args.picture else "false"))
    sound = ["-wavwrite", mame_wav, "-samplerate", "44100"] if args.wav else []
    subprocess.run(["mame", "nes", "-cart", rom, "-video", "none", "-sound", "none", *sound, "-nothrottle",
                    "-skip_gameinfo", "-seconds_to_run", str(args.frames // 60 + 30), "-snapshot_directory",
                    snap, "-autoboot_script", lua], capture_output=True, text=True, timeout=1800)
    if not os.path.exists(mame_ram):
        print("MAME wrote no RAM: check tools/vm/nes_mame.lua with `mame nes -cart ROM -autoboot_script`")
        return None, None, None
    picture = None
    if args.picture:
        shots = sorted(os.path.join(dp, f) for dp, _, fs in os.walk(snap) for f in fs if f.endswith(".png"))
        if shots:
            picture = png_read(shots[-1])[2]
        else:
            print("picture: MAME wrote no snapshot")
    return mame_ram, picture, mame_wav if args.wav else None


def nes_mesen(args, rom, tmp):
    """Runs Mesen2's test runner; returns the RAM dump's path, the picture or None, and no WAV (the test runner
    runs without audio)."""
    ram, ppm = os.path.join(tmp, "mesen.bin"), os.path.join(tmp, "mesen.ppm")
    lua = os.path.join(tmp, "nes_mesen.lua")
    open(lua, "w").write(mesen_script(open(os.path.join(HERE, "nes_mesen.lua")).read(), args.frames, ram,
                                      ppm if args.picture else ""))
    r = subprocess.run(mesen_command(lua, rom, args.frames), capture_output=True, text=True, timeout=1800)
    if not os.path.exists(ram):
        print(f"Mesen2 wrote no RAM (exit {r.returncode}): check tools/vm/nes_mesen.lua with `mesen --testRunner "
              f"LUA ROM`\n{r.stdout}{r.stderr}".rstrip())
        return None, None, None
    if args.wav:
        print("audio: Mesen2's test runner runs without audio (no WAV to compare)")
    picture = ppm_read(ppm)[2] if args.picture and os.path.exists(ppm) else None
    if args.picture and picture is None:
        print("picture: Mesen2 wrote no frame")
    return ram, picture, None


def nes_main(args):
    program = os.path.basename(args.program)
    strict = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    name, known, reference = {"mame": ("MAME", KNOWN_NES_MAME_DIFFERENCES, nes_mame),
                              "mesen": ("Mesen2", KNOWN_NES_MESEN_DIFFERENCES, nes_mesen)}[args.ref]
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with (contextlib.nullcontext(args.keep) if args.keep else tempfile.TemporaryDirectory()) as tmp:
        tmp = os.path.abspath(tmp)
        rom = os.path.join(tmp, "program.nes")
        run([os.path.abspath(args.necro), "-t", "nes", "-o", rom, args.program])

        vm_ram, vm_ppm, vm_wav = (os.path.join(tmp, n) for n in ("vm.bin", "vm.ppm", "vm.wav"))
        cmd = [os.path.abspath(args.vm), "nes", rom, "--frames", str(args.frames), "--ram", vm_ram]
        if args.picture:
            cmd += ["--dump-frame", vm_ppm]
        if args.wav:
            cmd += ["--wav", vm_wav]
        r = run(cmd)
        if r.stderr:
            print(r.stderr.strip())

        ref_ram, theirs, ref_wav = reference(args, rom, tmp)
        if ref_ram is None:
            return 1

        a, b = open(vm_ram, "rb").read(), open(ref_ram, "rb").read()
        ok = True
        if strict:
            for side, ram in (("necro-vm", a), (name, b)):
                if not nes_finished(ram):
                    print(f"{side}: the program didn't finish in {args.frames} frames ($07FF is not A5)")
                    ok = False
        entries = [(ranges, count, why) for p, ranges, count, why in known if p == program]
        diffs, held = known_words(byte_differences(a, b), entries, 0, f"known {name} difference (not a failure)",
                                  f"known {name} difference changed", unit="byte")
        ok = ok and held
        if diffs:
            print(f"RAM differs in {len(diffs)} bytes (necro-vm/{name}):")
            print("\n".join(nes_report(a, b, diffs)))
            ok = ok and not strict
        else:
            print("RAM matches")

        if theirs is not None:
            out = args.out or tmp
            os.makedirs(out, exist_ok=True)
            h, w = len(theirs), len(theirs[0])
            _, _, ours = ppm_read(vm_ppm)
            ours = [row[:w] for row in ours[:h]]
            theirs = [row[:len(ours[0])] for row in theirs[:len(ours)]]
            n, diff = compare_pictures(ours, theirs)
            png_write(os.path.join(out, "necro-vm.png"), ours)
            png_write(os.path.join(out, f"{args.ref}.png"), theirs)
            png_write(os.path.join(out, "difference.png"), diff)
            print(f"picture: {n} of {len(ours) * len(ours[0])} pixels differ from {name}'s {w}x{h} frame "
                  f"(report only; PNGs in {out})")
        if ref_wav:
            report_audio(vm_wav, ref_wav)
    return 0 if ok else 1


# --- The Master System and the Game Gear (--target sms) -----------------------------------------
#
#     python3 tools/vm/compare.py --target sms --necro target/release/necro --vm target/release/necro-vm \
#         [--model sms1|sms2|gg] [--video ntsc|pal] [--region export|japan] [--fm|--no-fm] [--frames N] \
#         [--picture --out DIR] [--wav] [--keep DIR] [--no-blastem] tests/vm/sms/vdp_int.s
#
# Runs the ROM for --frames frames from the cartridge's first instruction in necro-vm (`necro-vm
# --target sms`, with the options given, the others from the ROM's header as necro-vm takes them),
# in the MAME driver for those options (sms_driver: sms1, sms, sms1pal, smspal, smsj, gamegear,
# gamegeaj) with the stand-in BIOS (tests/emulator/support/sms_bios.s) installed under the
# driver's BIOS file name, padded to its size (MAME warns about the checksum and runs it), and in
# BlastEm 1.0 (`-m sms` with its sms1 or sms2 model, `-m gg`; NTSC only: it has no PAL Master
# System). MAME runs tools/vm/sms_mame.lua;
# smsj's YM2413 wants its instrument ROM, ym2413_instruments.bin: necro-vm's own table goes there
# (`necro-vm --dump-opll-patches`, MAME's 144-byte layout), never the real file, so smsj's FM is
# necro-vm's instruments played by MAME's YM2413, and a check of the table itself is not possible.
# BlastEm has no BIOS for these machines: its run starts at the cartridge's first instruction from
# its own reset, and tools/vm/sms_blastem.txt's @clear section sets the registers and RAM to the
# stand-in BIOS's end state there (the VDP's registers can't be set from its debugger). Its Z80
# debugger has no `bindown`, so BlastEm runs without SMS_INPUTS' buttons.
#
# Compared: the start state (the registers MAME's Z80 and VDP have at the cartridge's first
# instruction against necro-vm's, the module doc of crates/necro-vm/src/sms/mod.rs), the
# instruction traces (loops folded), RAM, VRAM and CRAM at the end, --picture (MAME's snapshot
# against the frame buffer's active area, the Game Gear's 160 x 144 window there), --wav (MAME's
# -wavwrite and BlastEm's SDL recording against necro-vm's mix: correlation and level, a report).
# A memory or trace difference fails a tests/vm program, except where SMS_KNOWN_* say why; an
# example's are reported. Where MAME and BlastEm disagree on the VDP's timing, BlastEm is followed
# (the spec's rule): its VDP times mode 4's access slots, MAME's doesn't.

SMS_HEADER = 0x7FF0
SMS_FRAME_TICKS = {"ntsc": 228 * 262, "pal": 228 * 313}
SMS_CPU_HZ = {"ntsc": 53693175 / 15, "pal": 53203424 / 15}
SMS_FRAME_MCLK = {v: t * 15 for v, t in SMS_FRAME_TICKS.items()}
SMS_AUDIO_RATE = {"ntsc": 49716, "pal": 49262}
# --frames by default: what crates/necro-vm/tests/sms_programs.rs runs each program for, else 8
SMS_FRAMES = 8
SMS_PROGRAM_FRAMES = {"start.s": 10, "mapper.s": 2, "ports.s": 2, "pad.s": 2, "pause.s": 12, "vdp_ports.s": 2,
                      "vdp_counters.s": 8, "vdp_int.s": 30, "vdp_access.s": 40, "vdp_render.s": 4,
                      "vdp_legacy.s": 40, "gg.s": 4, "fm.s": 30}

# MAME's driver per (model, video, region): its BIOS option, the file that BIOS loads and its size.
SMS_BIOS = {
    "sms1": ("bios13", "mpr-10052.rom", 8192),
    "sms1pal": ("bios13", "mpr-10052.rom", 8192),
    "sms": ("alexkidd", "mpr-12808.ic2", 131072),
    "smspal": ("alexkidd", "mpr-12808.ic2", 131072),
    "smsj": ("jbios21", "mpr-11124.ic2", 8192),
    "gamegear": ("majesco", "majbios.rom", 1024),
    "gamegeaj": ("majesco", "majbios.rom", 1024),
}

# The start state: necro-vm's Sms::new (crates/necro-vm/src/sms/mod.rs), what sms_bios.s leaves.
SMS_START = {"PC": 0, "SP": 0xDFF0, "AF": 0xAB44, "BC": 0, "DE": 0, "HL": 0, "IX": 0, "IY": 0, "AF2": 0, "BC2": 0,
             "DE2": 0, "HL2": 0, "I": 0, "R": 4, "IM": 0, "IFF1": 0, "IFF2": 0,
             **{f"VDP{k}": v for k, v in enumerate([0x04, 0x80, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0, 0, 0, 0xFF])}}

# The inputs a program needs (crates/necro-vm/tests/sms_programs.rs): (frame from the cartridge's
# start, input, bits) as `necro-vm --input` takes them: input 0 pad 1, 1 pad 2 (bits 0 Up, 1 Down,
# 2 Left, 3 Right, 4 button 1, 5 button 2), 2 the console (bit 0 Pause, Start on the Game Gear;
# bit 1 Reset). Frame 0's are held from power on in MAME (before its BIOS runs).
SMS_INPUTS = {
    "ports.s": [(0, 0, 0b000001)],
    "pad.s": [(0, 0, 0b010001), (0, 1, 0b101010), (0, 2, 0b10)],
    "pause.s": [(2, 2, 1), (5, 2, 0), (7, 2, 1), (10, 2, 0)],
}
SMS_PAD_FIELDS = ["Up", "Down", "Left", "Right", "Button 1", "Button 2"]

SMS_MEMORIES = [("ram", 0xC000), ("vram", 0), ("cram", 0)]

# Memory where MAME or BlastEm is known to differ from necro-vm: (program, memory, ranges of
# addresses (end excluded), the number of bytes that differ there, why and the reference that
# decides it). The program is a source file name, alone (every run of it) or followed by the
# words of the runs it applies to (sms_case_words: a model, a video standard, a region, fm or
# nofm), e.g. "vdp_int.s pal". Listed, not a failure, but a different number of bytes is.
_RESULT = (0xC000, 0xC002)          # a tests/vm program's $600D, or its failed check's number
_MAPPER = ("$FFFC bit 4, the cartridge RAM's first 16 KB over $C000-$FFFF (smstech.txt, Charles "
           "MacDonald's Sega Master System technical information): neither MAME 0.276 nor BlastEm 1.0 "
           "maps it, so check 6 fails there and the later checks don't run; the document decides")
_ACCESS = ("the second data port write of a close pair is lost where no CPU slot comes between "
           "(sms/timing.rs's ACCESS_SETUP_PIXELS and the slot map from a hardware capture): MAME "
           "0.276 and BlastEm 1.0 time no Master System access slots and land every write")
_LEGACY = ("the TMS9918 modes' status after each mode's frames: the fifth sprite's number is 4 here, "
           "as TI's TMS9918A manual has it (the fifth sprite found on the line), where MAME 0.276 and "
           "BlastEm 1.0 both read 8, and the collision and the low bits before a fifth sprite differ "
           "between them too (MAME $C0/$9F/$BF, BlastEm $88/$A8); the manual decides the number, the "
           "rest is sms/timing.rs's STATUS_LOW_START, an ESTIMATE")
_RENDER = ("the status after the frame: necro-vm $FF (frame, overflow, collision, STATUS_LOW_START's "
           "$1F); MAME 0.276 $BF on the Master Systems and $E4 on the Game Gear, BlastEm 1.0 $C8 (no "
           "collision): the references disagree with each other; msvdp.txt's flags decide bits 7-5, "
           "bits 4-0 stay an ESTIMATE")
_COUNTERS_H = ("the H counter samples: MAME 0.276 latches no H counter (reads $00), and the odd V "
               "sample it takes a line apart (the V counter's step against the latch, an ESTIMATE in "
               "sms/timing.rs's LINE_START_PIXEL)")
_COUNTERS_240 = ("the 240-line V sequence on NTSC: msvdp.txt's $00-$FF, $00-$06 table, which necro-vm "
                 "follows, where MAME 0.276 jumps $F2 to $ED")
_INT_MAME = ("the handlers' records: MAME 0.276 latches no H counter ($00) and has the sprite "
             "overflow flag ($40) with the display off, which neither msvdp.txt nor BlastEm 1.0 has; "
             "the V counters agree")
_INT_BLASTEM = ("the handlers' records: the status's low bits are $08 in BlastEm 1.0, $1F here "
                "(STATUS_LOW_START, an ESTIMATE; MAME reads $1F or $00), its H latch a few units off "
                "necro-vm's after a line interrupt and about 13 later after the frame interrupt "
                "(FRAME_INT_PIXEL, an ESTIMATE kept: MAME takes it where necro-vm does)")
_NO_INPUT = ("BlastEm 1.0's Z80 debugger has no `bindown`, so the program's buttons are never "
             "pressed there and its first check fails")
_GG_PORTS = ("the Game Gear's ports: Charles MacDonald's Game Gear documentation gives $01-$06's "
             "power-on values ($7F $FF $00 $FF $00 $FF) and port $3F's TH outputs read back as on the "
             "export Master System")

SMS_KNOWN_MAME_DIFFERENCES = [
    ("mapper.s", "ram", [_RESULT, (0xC100, 0xC101), (0xC200, 0xC201), (0xDE00, 0xDE01)], 5, _MAPPER),
    ("pause.s sms1", "ram", [(0xDFEE, 0xDFF0)], 1, "the NMI's return address: MAME's Pause is pressed "
     "by tools/vm/sms_mame.lua's frame callback, an instruction away from necro-vm's frame start"),
    ("pause.s sms2", "ram", [(0xDFEE, 0xDFF0)], 1, "the NMI's return address: MAME's Pause is pressed "
     "by tools/vm/sms_mame.lua's frame callback, an instruction away from necro-vm's frame start"),
    ("ports.s gg export", "ram", [(0xC003, 0xC006), (0xC00A, 0xC010)], 4, "MAME 0.276's gamegear has "
     "no TH outputs on port $3F (TH low reads $C0, so the nationalisation check says Japanese) and "
     "powers $01 and $04 on as $FF and $00; " + _GG_PORTS),
    ("ports.s gg japan", "ram", [(0xC002, 0xC006), (0xC00A, 0xC010)], 4, "MAME 0.276's gamegeaj reads "
     "TH as $C0 whatever port $3F sets (necro-vm's Japanese Game Gear reads it as the Japanese "
     "Master System does; BlastEm 1.0 as an export one: the references disagree) and powers $01 "
     "and $04 on as $FF and $00; " + _GG_PORTS),
    ("ports.s sms2 japan", "ram", [(0xC002, 0xC006)], 2, "MAME has no Japanese Master System II: the "
     "run is on its export sms; its smsj, a Japanese Master System, reads as necro-vm"),
    ("gg.s", "ram", [(0xC004, 0xC010), (0xDFEC, 0xDFF0)], 10, "MAME 0.276's gamegear takes OUT to "
     "$01-$06 as the memory and I/O control ports ($3E/$3F's mirrors), so the BIOS comes back in "
     "and the program runs off; " + _GG_PORTS),
    ("gg.s", "vram", [(0x0000, 0x4000)], 61, "the program runs off after the writes to $01-$06 (above)"),
    ("gg.s", "cram", [(0x0000, 0x0040)], 59, "the program runs off after the writes to $01-$06 (above)"),
    ("vdp_access.s", "ram", [(0xC100, 0xC380)], 35, _ACCESS),
    ("vdp_access.s", "vram", [(0x2000, 0x2280)], 35, _ACCESS),
    ("vdp_render.s", "ram", [(0xC002, 0xC003)], 1, _RENDER),
    ("vdp_legacy.s", "ram", [(0xC010, 0xC018)], 8, _LEGACY),
    ("vdp_counters.s sms2 ntsc", "ram", [(0xC500, 0xC639)], 19, _COUNTERS_240),
    ("vdp_counters.s gg", "ram", [(0xC500, 0xC639)], 19, _COUNTERS_240),
    ("vdp_counters.s sms2 ntsc", "ram", [(0xC700, 0xC720)], 17, _COUNTERS_H),
    ("vdp_counters.s gg", "ram", [(0xC700, 0xC720)], 16, _COUNTERS_H),
    ("vdp_counters.s sms1 ntsc", "ram", [(0xC700, 0xC720)], 17, _COUNTERS_H),
    ("vdp_counters.s pal", "ram", [(0xC700, 0xC720)], 18, _COUNTERS_H),
    ("vdp_int.s sms1", "ram", [(0xC100, 0xC13F)], 35, _INT_MAME),
    ("vdp_int.s sms2", "ram", [(0xC100, 0xC13F)], 34, _INT_MAME),
    ("vdp_int.s gg", "ram", [(0xC100, 0xC13F)], 34, _INT_MAME),
]
SMS_KNOWN_BLASTEM_DIFFERENCES = [
    ("mapper.s", "ram", [_RESULT, (0xC100, 0xC101), (0xC200, 0xC201), (0xDE00, 0xDE01)], 5, _MAPPER),
    ("pad.s", "ram", [(0xC000, 0xC004)], 4, _NO_INPUT),
    ("pause.s sms1", "ram", [(0xC000, 0xC003), (0xDFEC, 0xDFEF)], 6, _NO_INPUT),
    ("pause.s sms2", "ram", [(0xC000, 0xC003), (0xDFEC, 0xDFEF)], 6, _NO_INPUT),
    ("ports.s sms1 export", "ram", [_RESULT, (0xC004, 0xC005), (0xC009, 0xC00A)], 4, "BlastEm 1.0 reads "
     "$DD bit 5 as 0 (msvdp.txt and MAME 0.276: 1), and pad 1's Up isn't held there: " + _NO_INPUT),
    ("ports.s sms2 export", "ram", [_RESULT, (0xC004, 0xC005), (0xC009, 0xC00A)], 4, "BlastEm 1.0 reads "
     "$DD bit 5 as 0 (msvdp.txt and MAME 0.276: 1), and pad 1's Up isn't held there: " + _NO_INPUT),
    ("ports.s sms1 japan", "ram", [(0xC000, 0xC006), (0xC009, 0xC00A)], 6, "BlastEm 1.0's Japanese consoles "
     "read TH back as the export ones (MAME 0.276's smsj reads as necro-vm) and $DD bit 5 as 0, and "
     "pad 1's Up isn't held there: " + _NO_INPUT),
    ("ports.s sms2 japan", "ram", [(0xC000, 0xC006), (0xC009, 0xC00A)], 6, "BlastEm 1.0's Japanese consoles "
     "read TH back as the export ones (MAME 0.276's smsj reads as necro-vm) and $DD bit 5 as 0, and "
     "pad 1's Up isn't held there: " + _NO_INPUT),
    ("ports.s gg export", "ram", [_RESULT, (0xC004, 0xC005), (0xC008, 0xC00F)], 8, "BlastEm 1.0 reads "
     "$DD bit 5 as 0 and $01-$06 as $FF, and pad 1's Up isn't held there (" + _NO_INPUT + "); " + _GG_PORTS),
    ("ports.s gg japan", "ram", [(0xC000, 0xC00F)], 11, "BlastEm 1.0's Japanese Game Gear reads TH as "
     "an export one, $DD bit 5 as 0 and $01-$06 as $FF, and pad 1's Up isn't held there (" + _NO_INPUT +
     "); " + _GG_PORTS),
    ("gg.s", "ram", [(0xC004, 0xC010)], 9, "BlastEm 1.0 reads $01-$06 as $FF before and after the "
     "writes; " + _GG_PORTS),
    ("vdp_ports.s", "ram", [_RESULT, (0xDFEE, 0xDFF0)], 4, "check 3: a data port write loads the read "
     "buffer with the byte written (msvdp.txt; MAME 0.276 has it), which BlastEm 1.0 doesn't"),
    ("vdp_access.s", "ram", [(0xC100, 0xC380)], 35, _ACCESS),
    ("vdp_render.s", "ram", [(0xC002, 0xC003)], 1, _RENDER),
    ("vdp_legacy.s", "ram", [(0xC010, 0xC018)], 8, _LEGACY),
    ("vdp_counters.s sms1", "ram", [(0xC700, 0xC720)], 17, "the H counter samples: BlastEm 1.0's latch "
     "reads 11 below necro-vm's (where in the beam TH latches it, an ESTIMATE)"),
    ("vdp_counters.s sms2", "ram", [(0xC700, 0xC720)], 17, "the H counter samples: BlastEm 1.0's latch "
     "reads 11 below necro-vm's (where in the beam TH latches it, an ESTIMATE)"),
    ("vdp_counters.s gg", "ram", [(0xC700, 0xC720)], 17, "the H counter samples: BlastEm 1.0's latch "
     "reads 11 below necro-vm's (where in the beam TH latches it, an ESTIMATE)"),
    ("vdp_counters.s sms2", "ram", [(0xC300, 0xC439), (0xC500, 0xC639)], 59, "BlastEm 1.0 has no 224- "
     "and 240-line modes: its V counter runs the 192-line sequence there (msvdp.txt's tables decide)"),
    ("vdp_counters.s gg", "ram", [(0xC300, 0xC439), (0xC500, 0xC639)], 59, "BlastEm 1.0 has no 224- "
     "and 240-line modes: its V counter runs the 192-line sequence there (msvdp.txt's tables decide)"),
    ("vdp_int.s sms1", "ram", [(0xC100, 0xC13F)], 39, _INT_BLASTEM),
    ("vdp_int.s sms2", "ram", [(0xC100, 0xC13F)], 40, _INT_BLASTEM + "; and its 224-line frame "
     "interrupt reads $C1 for msvdp.txt's $E1, as it has no 224-line mode"),
    ("vdp_int.s gg", "ram", [(0xC100, 0xC13F)], 40, _INT_BLASTEM + "; and its 224-line frame "
     "interrupt reads $C1 for msvdp.txt's $E1, as it has no 224-line mode"),
    ("fm.s japan fm", "ram", [(0xC002, 0xC004), (0xDFED, 0xDFEF)], 4, "BlastEm 1.0 has no FM unit: $F2 "
     "doesn't answer"),
]
# Traces known to part, by (reference, program as above): (where, necro-vm's PC there, why), where
# counted after folding loops; as KNOWN_GENESIS_TRACE_DIFFERENCES.
_WAIT = ("the wait for a line in the active display sees the V counter step an instruction apart "
         "(where in a line it steps: sms/timing.rs's LINE_START_PIXEL, an ESTIMATE)")
SMS_KNOWN_TRACE_DIFFERENCES = {
    ("MAME", "mapper.s"): (1425, 0x00FE, _MAPPER),
    ("BlastEm", "mapper.s"): (1425, 0x00FE, _MAPPER),
    ("BlastEm", "pad.s"): (11, 0x0019, _NO_INPUT),
    ("MAME", "pause.s sms1"): (6, 0x0066, "MAME's Pause lands an instruction away (see the RAM entry)"),
    ("MAME", "pause.s sms2"): (6, 0x0066, "MAME's Pause lands an instruction away (see the RAM entry)"),
    ("MAME", "ports.s gg export"): (30, 0x00F4, "MAME 0.276's gamegear has no TH outputs"),
    ("MAME", "ports.s gg japan"): (25, 0x00FA, "MAME 0.276's gamegeaj reads TH as $C0"),
    ("MAME", "ports.s sms2 japan"): (25, 0x00FA, "MAME has no Japanese Master System II"),
    ("BlastEm", "ports.s export"): (65, 0x00CC, _NO_INPUT),
    ("BlastEm", "ports.s japan"): (25, 0x00FA, "BlastEm 1.0's Japanese consoles read TH back as the "
                                   "export ones"),
    ("MAME", "gg.s"): (28, 0x005B, "MAME 0.276's gamegear takes OUT to $01-$06 as $3E/$3F's mirrors"),
    ("BlastEm", "vdp_ports.s"): (61, 0x00B5, "check 3: BlastEm 1.0's data port write doesn't load the "
                                 "read buffer"),
    ("MAME", "vdp_access.s sms1"): (35, 0x0109, _WAIT),
    ("MAME", "vdp_access.s sms2"): (35, 0x0109, _WAIT),
    ("MAME", "vdp_access.s gg"): (645, 0x0109, _WAIT),
    ("BlastEm", "vdp_access.s"): (3609, 0x00F9, _WAIT),
    ("BlastEm", "fm.s japan fm"): (18, 0x00E0, "BlastEm 1.0 has no FM unit"),
}


def sms_header_options(rom):
    """(model, region, fm) from the ROM's header, as necro-vm's Options::from_header reads it."""
    h = rom[SMS_HEADER:SMS_HEADER + 16]
    if len(h) < 16 or h[:8] != b"TMR SEGA":
        return "sms2", "export", False
    code = h[15] >> 4
    model, region = {3: ("sms1", "japan"), 5: ("gg", "japan"), 6: ("gg", "export"),
                     7: ("gg", "export")}.get(code, ("sms2", "export"))
    return model, region, code == 3


def sms_driver(model, video, region, fm):
    """MAME's driver for the options, and notes on where it isn't the same machine."""
    notes = []
    if model == "gg":
        return ("gamegeaj" if region == "japan" else "gamegear"), notes
    if region == "japan":
        if model == "sms2" or video == "pal":
            notes.append("MAME has no Japanese " + ("Master System II" if model == "sms2" else "PAL Master System") +
                         ": compared against the export one, whose region reads back otherwise")
        else:
            if not fm:
                notes.append("MAME's smsj always has its YM2413: necro-vm runs without the FM unit, so a program "
                             "that looks for it differs")
            return "smsj", notes
    elif fm:
        notes.append("MAME's export Master Systems have no FM unit: necro-vm's has one")
    pal = video == "pal"
    return ("sms" if model == "sms2" else "sms1") + ("pal" if pal else ""), notes


def sms_case_words(model, video, region, fm):
    """The words SMS_KNOWN_* entries pick a run by."""
    return {model, video, region, "fm" if fm else "nofm"}


def sms_entry_applies(spec, program, words):
    """Whether a known list's program spec ("name.s" and words) applies to this run."""
    name, *need = spec.split()
    return name == program and set(need) <= words


def sms_known_memory(entries, program, words):
    """The entries of a known memory list for this run, by memory: (memory, ranges, count, why)."""
    return [(m, r, n, why) for p, m, r, n, why in entries if sms_entry_applies(p, program, words)]


def sms_known_traces(program, words):
    """SMS_KNOWN_TRACE_DIFFERENCES for this run, keyed (reference, program) as trace_ok wants."""
    return {(name, program): v for (name, spec), v in SMS_KNOWN_TRACE_DIFFERENCES.items()
            if sms_entry_applies(spec, program, words)}


def parse_sms_mame_trace(lines):
    """MAME's Z80 trace: "CYCLES PPPP: disassembly" (4-digit PCs), as parse_mame_trace."""
    out, pending = [], None
    for line in lines:
        m = re.match(r"\s*(?:(\d+)\s+)?([0-9A-Fa-f]{4}):", line)
        if m:
            out.append((int(m.group(1)) if m.group(1) else pending, int(m.group(2), 16)))
            pending = None
        elif re.fullmatch(r"\s*\d+\s*", line):
            pending = int(line)
    return out


def parse_start(lines):
    """MAME's start.txt (sms_mame.lua): NAME=HEX per line."""
    out = {}
    for line in lines:
        m = re.fullmatch(r"(\w+)=([0-9A-Fa-f]+)", line.strip())
        if m:
            out[m.group(1)] = int(m.group(2), 16)
    return out


def start_differences(mame):
    """The registers where MAME's start (parse_start) isn't necro-vm's, as "NAME ours/MAME's"."""
    return [f"{k} {v:X}/{mame[k]:X}" if k in mame else f"{k} {v:X}/missing" for k, v in SMS_START.items()
            if mame.get(k) != v]


def sms_lua_inputs(program, model):
    """SMS_INPUTS for MAME's Lua script: a Lua table of {frame, port tag, field name, value}."""
    gg, out = model == "gg", []
    for frame, n, bits in SMS_INPUTS.get(program, []):
        if n < 2:
            if gg and n == 1:
                continue
            tag = ":GG_PORT_DC" if gg else f":ctrl{n + 1}:mspad:JOYPAD"
            fields = [(f"P{n + 1} {f}", bits >> k & 1) for k, f in enumerate(SMS_PAD_FIELDS)]
        else:
            fields = [(":START" if gg else ":PAUSE", "Start" if gg else "Pause", bits & 1)]
            if model == "sms1":  # the Master System II and the Game Gear have no Reset button
                fields.append((":RESET", "Reset Button", bits >> 1 & 1))
            out += [f'{{{frame}, "{t}", "{f}", {v}}}' for t, f, v in fields]
            continue
        out += [f'{{{frame}, "{tag}", "{f}", {v}}}' for f, v in fields]
    return "{" + ", ".join(out) + "}"


def sms_vm_inputs(program):
    """SMS_INPUTS as `necro-vm --input`'s list, or None."""
    items = SMS_INPUTS.get(program)
    return ",".join(f"{f}:{n}:{b}" for f, n, b in items) if items else None


def sms_fb_word(fb, x, y):
    """necro-vm's frame buffer word at (x, y): 342 little-endian words a row."""
    return fb[(y * 342 + x) * 2] | fb[(y * 342 + x) * 2 + 1] << 8


def sms_frame_rows(fb, x0, y0, w, h):
    """w x h pixels of necro-vm's frame buffer from (x0, y0) as rows of (r, g, b): bits 11-0 BGR,
    4 bits each, 0-15 to 0-255 as web/sms-view.js does."""
    rows = []
    for y in range(y0, y0 + h):
        row = []
        for x in range(x0, x0 + w):
            p = sms_fb_word(fb, x, y)
            row.append(((p & 15) * 17, (p >> 4 & 15) * 17, (p >> 8 & 15) * 17))
        rows.append(row)
    return rows


def sms_active_lines(fb):
    """The active display's height in necro-vm's last frame: the rows whose first active pixel
    (column 13) is an active one (bits 13-12 = 2)."""
    return sum(1 for y in range(313) if sms_fb_word(fb, 13, y) >> 12 & 3 == 2)


def sms_picture_window(model, width, height, lines):
    """Where MAME's snapshot (width x height) and necro-vm's frame buffer have the same pixels: (x0,
    y0 in the frame buffer, dx, dy in the snapshot, w, h). The Game Gear's snapshot is its window,
    the frame buffer's (61, 24); a Master System's shows 2 pixels of left border before the active
    display and centres it vertically (found by matching examples/sms/video.s's picture at every
    offset: one gives no difference)."""
    if model == "gg":
        return 13 + 48, 24, 0, 0, 160, 144
    lines = min(lines, height)
    return 13, 0, 2, (height - lines) // 2, min(256, width - 2), lines


def sms_blastem_config(cfg, model):
    """BlastEm's default.cfg for the Master System runs: the model, 16-bit audio without its
    low-pass filter (as for the Mega Drive)."""
    if model != "gg":
        cfg = replace_once(cfg, "sms {\n\tsystem {\n\t\tmodel md1va3\n",
                           "sms {\n\tsystem {\n\t\tmodel " + ("sms1" if model == "sms1" else "sms2") + "\n")
    cfg = replace_once(cfg, "\tformat f32\n", "\tformat s16\n")
    return replace_once(cfg, "\tlowpass_cutoff 3390\n", "\tlowpass_cutoff 24000\n")


def sms_softlist(rom, name, interface):
    """A software list (MAME's hash file) with the one program, "necro", in a cartridge of the
    plain Sega mapper with 32 KB of cartridge RAM: MAME runs a loose -cart file with the mapper its
    heuristics guess, and takes tests/vm/sms/mapper.s's 512 KB ROM for a Codemasters cartridge."""
    import hashlib
    import zlib
    return f"""<?xml version="1.0"?>
<!DOCTYPE softwarelist SYSTEM "softwarelist.dtd">
<softwarelist name="{name}" description="necro-vm's comparison">
\t<software name="necro">
\t\t<description>necro</description>
\t\t<year>2026</year>
\t\t<publisher>necro</publisher>
\t\t<part name="cart" interface="{interface}">
\t\t\t<feature name="slot" value="rom" />
\t\t\t<dataarea name="rom" size="{len(rom)}">
\t\t\t\t<rom name="program.sms" size="{len(rom)}" crc="{zlib.crc32(rom):08x}" \
sha1="{hashlib.sha1(rom).hexdigest()}" offset="0" />
\t\t\t</dataarea>
\t\t\t<dataarea name="ram" size="32768">
\t\t\t</dataarea>
\t\t</part>
\t</software>
</softwarelist>
"""


def compare_sms_memories(name, vm_dir, other_dir, known, strict, mems):
    """Compares the memories `mems` byte by byte; prints the differences, returns False on an
    unexcused one when strict. `known`: sms_known_memory's entries."""
    ok = True
    for mem, base in SMS_MEMORIES:
        if mem not in mems:
            continue
        pa, pb = os.path.join(vm_dir, mem + ".bin"), os.path.join(other_dir, mem + ".bin")
        if not os.path.exists(pb) or os.path.getsize(pb) != os.path.getsize(pa):
            print(f"{name}: no {mem} dump" if not os.path.exists(pb) else
                  f"{name}: its {mem} dump is {os.path.getsize(pb)} bytes, not {os.path.getsize(pa)}")
            ok = ok and not strict
            continue
        a, b = open(pa, "rb").read(), open(pb, "rb").read()
        diffs = [i for i in range(min(len(a), len(b))) if a[i] != b[i]]
        entries = [(r, n, why) for m, r, n, why in known if m == mem]
        diffs, held = known_words(diffs, entries, base, f"{name}: known difference in {mem} (not a failure)",
                                  f"{name}: known difference in {mem} changed")
        ok = ok and held
        if diffs:
            print(f"{name}: {mem} differs in {len(diffs)} bytes: " + ", ".join(
                f"{base + i:04X} {a[i]:02X}/{b[i]:02X}" for i in diffs[:8]))
            ok = ok and not strict
        else:
            print(f"{name}: {mem} matches")
    return ok


def sms_main(args):
    program = os.path.basename(args.program)
    strict = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with (contextlib.nullcontext(args.keep) if args.keep else tempfile.TemporaryDirectory()) as tmp:
        tmp = os.path.abspath(tmp)
        rom, listing = os.path.join(tmp, "program.sms"), os.path.join(tmp, "program.lst")
        necro = os.path.abspath(args.necro)
        run([necro, "-t", "sms", "-o", rom, "--listing", listing, args.program])
        model, region, fm = sms_header_options(open(rom, "rb").read())
        model, region = args.model or model, args.region or region
        fm = fm if args.fm is None else args.fm
        video = args.video or "ntsc"
        driver, notes = sms_driver(model, video, region, fm)
        words = sms_case_words(model, video, region, fm)
        print(f"{program}: {model}, {video}, {region}, {'FM' if fm else 'no FM'}; MAME's {driver}, "
              f"{args.frames} frames")
        for n in notes:
            print(f"note: {n}")

        # necro-vm
        vm_dir, vm_trace, vm_wav = os.path.join(tmp, "vm"), os.path.join(tmp, "vm.txt"), os.path.join(tmp, "vm.wav")
        cmd = [os.path.abspath(args.vm), "--target", "sms", rom, "--model", model, "--video", video, "--region",
               region, "--fm" if fm else "--no-fm", "--frames", str(args.frames), "--trace", vm_trace, "--dump", vm_dir]
        if sms_vm_inputs(program):
            cmd += ["--input", sms_vm_inputs(program)]
        r = run(cmd + (["--wav", vm_wav] if args.wav else []))
        if r.stderr:
            print(r.stderr.strip())
        vm = parse_vm_trace(open(vm_trace).read().splitlines())

        # MAME, with the stand-in BIOS (and necro-vm's instrument table for smsj's YM2413)
        roms = os.path.join(tmp, "roms")
        bios_name, bios_file, bios_size = SMS_BIOS[driver]
        run([necro, "-t", "sms", "-o", os.path.join(tmp, "sms_bios.bin"),
             os.path.join(ROOT, "tests", "emulator", "support", "sms_bios.s")])
        bios = open(os.path.join(tmp, "sms_bios.bin"), "rb").read()
        os.makedirs(os.path.join(roms, driver), exist_ok=True)
        open(os.path.join(roms, driver, bios_file), "wb").write(bios + b"\xff" * (bios_size - len(bios)))
        if driver == "smsj":
            for d in ("smsj", "ym2413"):
                os.makedirs(os.path.join(roms, d), exist_ok=True)
                run([os.path.abspath(args.vm), "--target", "sms", "--dump-opll-patches",
                     os.path.join(roms, d, "ym2413_instruments.bin")])
        # the cartridge from a software list of its own, so that MAME takes its mapper for Sega's
        softlist, interface = ("gamegear", "gamegear_cart") if model == "gg" else ("sms", "sms_cart")
        os.makedirs(os.path.join(roms, softlist, "necro"), exist_ok=True)
        os.makedirs(os.path.join(tmp, "hash"), exist_ok=True)
        cart = open(rom, "rb").read()
        open(os.path.join(roms, softlist, "necro", "program.sms"), "wb").write(cart)
        open(os.path.join(tmp, "hash", softlist + ".xml"), "w").write(sms_softlist(cart, softlist, interface))
        mame_dir, mame_trace = os.path.join(tmp, "mame"), os.path.join(tmp, "mame.txt")
        mame_wav, snap = os.path.join(tmp, "mame.wav"), os.path.join(tmp, "snap")
        os.makedirs(mame_dir, exist_ok=True)
        seconds = args.frames * SMS_FRAME_TICKS[video] / SMS_CPU_HZ[video]
        lua = os.path.join(tmp, "sms.lua")
        script = open(os.path.join(HERE, "sms_mame.lua")).read()
        script = (script.replace("{TRACE}", mame_trace).replace("{OUT}", mame_dir)
                  .replace("{SECONDS}", repr(seconds)).replace("{SNAPSHOT}", "true" if args.picture else "false")
                  .replace("{CRAM}", "64" if model == "gg" else "32")
                  .replace("{FRAME_SECONDS}", repr(SMS_FRAME_TICKS[video] / SMS_CPU_HZ[video]))
                  .replace("{INPUTS}", sms_lua_inputs(program, model)))
        open(lua, "w").write(script)
        sound = ["-wavwrite", mame_wav, "-samplerate", str(SMS_AUDIO_RATE[video])] if args.wav else []
        r = subprocess.run(["mame", driver, "-bios", bios_name, "-rompath", roms, "-hashpath",
                            os.path.join(tmp, "hash"), "-cart", "necro", "-debug", "-debugger",
                            "none", "-video", "none", "-sound", "none", *sound, "-nothrottle", "-skip_gameinfo",
                            "-seconds_to_run", str(int(seconds) + 30), "-snapshot_directory", snap,
                            "-autoboot_script", lua], capture_output=True, text=True, timeout=1800)
        open(os.path.join(tmp, "mame.log"), "w").write(r.stdout + r.stderr)
        mame = parse_sms_mame_trace(open(mame_trace).read().splitlines()) if os.path.exists(mame_trace) else []

        # BlastEm: a traced run, a breakpoint on every instruction, and a run for the memories. It
        # runs the Master System at NTSC's timing whatever -r says (its V counter runs NTSC's
        # sequence under -r E): PAL is compared with MAME only
        blastem, bl_dir = [], os.path.join(tmp, "blastem")
        bl_wav = os.path.join(tmp, "blastem.raw")
        if video == "pal" and not args.no_blastem:
            print("note: BlastEm 1.0 has no PAL Master System: compared with MAME only")
            args.no_blastem = True
        if not args.no_blastem:
            home = os.path.join(tmp, "home")
            os.makedirs(bl_dir, exist_ok=True)
            os.makedirs(os.path.join(home, ".config", "blastem"), exist_ok=True)
            cfg = open(os.path.join(os.path.dirname(shutil.which("blastem")), "default.cfg")).read()
            open(os.path.join(home, ".config", "blastem", "blastem.cfg"), "w").write(sms_blastem_config(cfg, model))
            template = open(os.path.join(HERE, "sms_blastem.txt")).read()
            pcs = sorted({pc for _, pc in vm} | {a for a in code_addresses(open(listing).read().splitlines(),
                                                                           os.getcwd()) if a < 0x10000})
            bl_script, bl_memory = os.path.join(tmp, "blastem.txt"), os.path.join(tmp, "blastem-memory.txt")
            open(bl_script, "w").write(blastem_script(template, pcs, 0, args.frames, 0, bl_dir,
                                                      SMS_FRAME_MCLK[video]))
            sec = blastem_sections(template)
            fill = blastem_filler(sec, out=bl_dir, entry="0")
            memory = []
            for line in sec["memory"]:
                memory += [f"frames {args.frames}"] if line == "{run}" else fill([line])
            open(bl_memory, "w").write("\n".join(memory) + "\n")
            flags = ["-m", "gg" if model == "gg" else "sms", "-r", "J" if region == "japan" else "U"]
            env = dict(os.environ, HOME=home, SDL_AUDIODRIVER="dummy")
            for script_path, log_path in ((bl_script, "blastem.log"), (bl_memory, "blastem-memory.log")):
                with open(script_path) as stdin, open(os.path.join(tmp, log_path), "w") as log:
                    try:
                        subprocess.run(["xvfb-run", "-a", "blastem", *flags, "-t", "-d", rom], stdin=stdin,
                                       stdout=log, stderr=subprocess.STDOUT, timeout=120 + 30 * args.frames, env=env)
                    except subprocess.TimeoutExpired:
                        print(f"BlastEm: timed out ({os.path.basename(script_path)})")
            if args.wav:
                with open(os.path.join(tmp, "blastem-audio.log"), "w") as log:
                    subprocess.run(["timeout", str(int(20 + seconds)), "xvfb-run", "-a", "blastem", *flags, rom],
                                   stdout=log, stderr=subprocess.STDOUT,
                                   env=dict(env, SDL_AUDIODRIVER="disk", SDL_DISKAUDIOFILE=bl_wav,
                                            SDL_DISKAUDIODELAY="0"))
            blastem = parse_blastem_trace(open(os.path.join(tmp, "blastem.log"), errors="replace").read()
                                          .splitlines(), 15)

        ok = True
        start = os.path.join(mame_dir, "start.txt")
        if not os.path.exists(start):
            print("MAME: no start state: the stand-in BIOS never handed over (see mame.log)")
            ok = False
        else:
            diff = start_differences(parse_start(open(start).read().splitlines()))
            print("start state: matches MAME's after the stand-in BIOS" if not diff else
                  "start state differs from MAME's after the stand-in BIOS (necro-vm/MAME): " + ", ".join(diff))
            ok &= not diff
        known = sms_known_traces(program, words)
        if not mame:
            print(f"MAME wrote no trace: check tools/vm/sms_mame.lua with `mame {driver} -debug`")
            ok = False
        else:
            ok &= trace_ok("MAME", program, compare_traces("MAME", vm, mame, 4, "Z80 T-states"), strict, known)
        if not args.no_blastem:
            ok &= trace_ok("BlastEm", program, compare_traces("BlastEm", vm, blastem, 4, "Z80 T-states"), strict,
                           known)
        ok &= compare_sms_memories("MAME", vm_dir, mame_dir,
                                   sms_known_memory(SMS_KNOWN_MAME_DIFFERENCES, program, words), strict,
                                   ("ram", "vram", "cram"))
        if not args.no_blastem:
            # RAM only: BlastEm's debugger saves its VDP's memories only for the Mega Drive's VDP
            ok &= compare_sms_memories("BlastEm", vm_dir, bl_dir,
                                       sms_known_memory(SMS_KNOWN_BLASTEM_DIFFERENCES, program, words), strict,
                                       ("ram",))

        if args.wav:
            rate = SMS_AUDIO_RATE[video]
            mame_audio = os.path.exists(mame_wav) and os.path.getsize(mame_wav) > 44
            refs = {"MAME": wav_left(mame_wav) if mame_audio else []}
            if not args.no_blastem:
                refs["BlastEm"] = raw_left(bl_wav, 8 + seconds) if os.path.exists(bl_wav) else []
            report_genesis_audio(wav_left(vm_wav), refs)
            print(f"  (necro-vm and MAME at {rate} Hz, BlastEm at 48 000 Hz, all taken to 44 100 Hz)")

        if args.picture:
            out = args.out or tmp
            os.makedirs(out, exist_ok=True)
            shots = sorted(os.path.join(dp, f) for dp, _, fs in os.walk(snap) for f in fs if f.endswith(".png"))
            if not shots:
                print("picture: MAME wrote no snapshot")
            else:
                w, h, theirs = png_read(shots[-1])
                fb = open(os.path.join(vm_dir, "frame.bin"), "rb").read()
                x0, y0, dx, dy, pw, ph = sms_picture_window(model, w, h, sms_active_lines(fb))
                ours = sms_frame_rows(fb, x0, y0, pw, ph)
                theirs = [row[dx:dx + pw] for row in theirs[dy:dy + ph]]
                n, diff = compare_pictures(ours, theirs)
                png_write(os.path.join(out, "necro-vm.png"), ours)
                png_write(os.path.join(out, "mame.png"), theirs)
                png_write(os.path.join(out, "difference.png"), diff)
                print(f"picture: {n} of {pw * ph} pixels differ from MAME's {w}x{h} snapshot's {pw}x{ph} at "
                      f"({dx}, {dy}) (report only; PNGs in {out})")
    return 0 if ok else 1


# --- The Amiga 500 (--target amiga) ------------------------------------------------------------
#
#     python3 tools/vm/compare.py --target amiga --necro target/release/necro \
#         --vm target/release/necro-vm [--frames 98] [--picture --out DIR] tests/vm/amiga/copper.s
#
# Assembles the program (`necro -t amiga`) and builds our stand-in Kickstart around it
# (tests/emulator/support/amiga_boot.s, `necro -t 68000`), then runs it from power-on in necro-vm
# (`necro-vm --target amiga`), in MAME (`a500 -bios kick13`, our ROM in the kick13 slot as
# 315093-02.u2, as tools/emulator/run_tests.py does; tools/vm/amiga_mame.lua), in vAmiga v6.0b2
# (VAHeadless with tools/vm/amiga_vamiga.retrosh: an A500 OCS PAL with 512 KB of chip RAM, its
# collision detection on) and in FS-UAE 3.1.66 (an A500 with 512 KB of chip RAM under Xvfb,
# tools/vm/amiga_fsuae.lua). No Kickstart is ever used: every emulator boots our ROM.
#
# vAmiga's script can only wait whole seconds of emulated time, 28,000,000 master clocks (7,000,000
# 68000 clocks, 49.26 frames): --frames is rounded up to them, and necro-vm and MAME run exactly as
# long; FS-UAE counts vertical blanks (the next whole frame). The programs must have finished and
# parked by then. Compared: chip RAM, the result block at $10000 first (printed side by side), then
# the whole 512 KB; the picture (--picture: the frame buffer, in low-res pixels and one row a line,
# against each emulator's screenshot, at the offset where they agree best; FS-UAE's screenshot is
# of the frame after the script's, vAmiga's and MAME's of the last); and MAME's instruction trace
# from the reset PC (loops folded, as for the PlayStation; cycles reported, not compared). A chip
# RAM difference fails for a tests/vm program, except in the KNOWN_*_DIFFERENCES; an example's are
# reported. vAmiga is the reference the timing follows (its ESTIMATEs in crates/necro-vm/src/amiga
# say "matches vAmiga v6.0b2"); where it and MAME disagree, FS-UAE is the third opinion.

AMIGA_CPU_HZ = 7093790
AMIGA_FRAME = 142102
# vAmiga's RetroShell second: 28,000,000 master clocks, a quarter of them 68000 clocks
VAMIGA_SECOND = 7000000
AMIGA_FRAMES = 98
AMIGA_RESULT = 0x10000
AMIGA_RESULT_LEN = 48
# the stacks: the ROM's supervisor stack below $80000 and the program's user stack below $7F000.
# What an interrupt stacks there (its PC and SR) depends on the instruction it came at, which
# depends on the emulator's timing: reported, never compared
AMIGA_STACKS = (0x7E000, 0x80000)
# Where each emulator's screenshot, in low-res pixels and one row a line (see `lores`), sits against
# necro-vm's frame buffer (pixel $3C of line $1A at 0, 0): found with the full search on
# examples/amiga/copper.s (vAmiga with its viewport tracking off, as amiga_vamiga.retrosh sets it), and
# MAME's checked on sprites.s, input.s, scroll.s and examples/ghoul/lander.amiga.ghoul too: a search of
# colour bars alone can settle anywhere along a line. The comparison searches a few pixels around it, so a
# picture placed a pixel or a line off shows as that offset. FS-UAE has none: it centres its
# screenshot on the display window, so it is searched for everywhere.
AMIGA_SHOT_OFFSETS = {"vAmiga": (-38, 0), "MAME": (-32, -2), "FS-UAE": None}

# Chip RAM where an emulator is known to differ from necro-vm, by program: (source file name,
# ranges (end excluded), the number of 16-bit words that differ there, why and the reference that
# decides it). Listed, not a failure; a different number of words is.
# The result blocks are compared as tests/vm/amiga's programs store them (crates/necro-vm/tests/
# amiga_programs.rs pins necro-vm's); MAME 0.276 has no chip-bus contention and its interrupts and
# blitter take no time that matches, so its timing figures are not evidence (vAmiga v6.0b2 is the
# reference, FS-UAE 3.1.66 the third opinion).
def _every(start, count, step):
    """`count` one-word ranges from `start`, `step` bytes apart."""
    return [(start + k * step, start + k * step + 2) for k in range(count)]


LINE_START = ("the beam the program first reads: necro-vm's 68000 starts 5 CCKs (one E period) before vAmiga's, "
              "though the star takes as long (6,546 CCKs); unsettled: no E-clock phase tried moves necro-vm's start "
              "(crates/necro-vm/src/amiga/timing.rs, CPU_START)")
COPER_ACK = ("the COPER handler's second and third start: necro-vm syncs the interrupt acknowledge to the E clock, "
             "so it starts a CCK or two later in some frames; vAmiga v6.0b2 has $8058 every time, FS-UAE 3.1.66 "
             "$8056 $8055 $8055 (unsettled: no reference agrees with another)")
CONTENTION = ("64 chip reads with 0 and 6 planes take a CCK and two more than in vAmiga v6.0b2 and FS-UAE 3.1.66 "
              "($024C, $0365): each run starts after the vertical blank's interrupt, whose acknowledge necro-vm syncs "
              "to the E clock, so the 68000's phase against the CCKs differs; 4 and 5 planes match")
POTGOR = ("POTGOR with nothing connected: necro-vm and MAME 0.276 read $5500 (the HRM: the pot pins' data bits read "
          "the pins, pulled up), vAmiga v6.0b2 $0000, FS-UAE 3.1.66 $0000 then $0500; the HRM is followed")
KNOWN_VAMIGA_DIFFERENCES = [
    ("blitter.s", [(0x10002, 0x10004)], 1,
     "DMACONR polls until a 64 x 32 clear ends: 259 in vAmiga v6.0b2, 258 in necro-vm and FS-UAE 3.1.66 "
     "(unsettled: the third opinion sides with necro-vm)"),
    ("blitter_line.s", [(0x1000C, 0x1000E), (0x10010, 0x10012)], 2, LINE_START),
    ("copper.s", [(0x10010, 0x10014)], 2, COPER_ACK),
    ("cpu_contention.s", [(0x10002, 0x10004), (0x10008, 0x1000A)], 2, CONTENTION),
    ("input.s", _every(0x1000A, 16, 8), 16, POTGOR),
]
KNOWN_MAME_AMIGA_DIFFERENCES = [
    ("blitter.s", [(0x10000, 0x10008)], 4,
     "MAME 0.276 fails check 11: its blitter's BBUSY and BLTPRI timing (vAmiga v6.0b2 and FS-UAE 3.1.66 pass)"),
    ("blitter_line.s", [(0x1000A, 0x10012)], 4,
     "the beam the program reads: MAME 0.276 reads VPOSR's LOF clear and its own beam position"),
    ("copper.s", [(0x1000E, 0x10014)], 3, "the COPER handler starts at $80A8 $80A5 $80A6 in MAME 0.276: its "
     "interrupts are late (vAmiga v6.0b2: $8058)"),
    ("cpu_contention.s", [(0x10000, 0x1000A)], 5,
     "MAME 0.276 has no chip-bus contention: every count is $01EB and check 1 fails"),
    ("input.s", _every(0x10008, 16, 8), 16,
     "CIA-A's port A with nothing pressed: MAME 0.276 reads $DA, necro-vm and vAmiga v6.0b2 $FE"),
    ("sprites.s", [(0x10002, 0x10004)], 1,
     "CLXDAT with CLXCON $00C3: MAME 0.276 counts each playfield on its own ($8206); vAmiga v6.0b2 and FS-UAE "
     "3.1.66 have the odd planes' sprite collisions need the even planes' match too ($8200)"),
]
KNOWN_FSUAE_DIFFERENCES = [
    ("blitter_line.s", [(0x1000A, 0x10012)], 4,
     "the beam the program reads: FS-UAE 3.1.66 reads VPOSR as 0 here (vAmiga v6.0b2 is followed)"),
    ("copper.s", [(0x1000E, 0x10014)], 3, COPER_ACK),
    ("cpu_contention.s", [(0x10002, 0x10004), (0x10008, 0x1000A)], 2, CONTENTION),
    ("input.s", _every(0x10008, 16, 8) + _every(0x1000A, 16, 8), 32,
     "CIA-A's port A reads $E2 in FS-UAE 3.1.66 ($FE in necro-vm and vAmiga v6.0b2); " + POTGOR),
    ("sprites.s", [(0x10004, 0x10006)], 1,
     "CLXDAT with CLXCON 0: FS-UAE 3.1.66 leaves bit 0 clear ($83FE); vAmiga v6.0b2 and MAME 0.276 set it, as "
     "the HRM's matching rule (no plane enabled: both playfields always match) does"),
]
# MAME traces known to part: (where, after folding loops; necro-vm's PC there; why).
INTERRUPT_EARLY = "an interrupt comes an instruction earlier in necro-vm than in MAME 0.276, whose interrupts are late"
KNOWN_AMIGA_TRACE_DIFFERENCES = {
    ("MAME", "audio.s"): (107, 0x200CC, "the wait for AUD0's interrupts goes round once more in necro-vm: MAME "
                                         "0.276's audio interrupts come at other times"),
    ("MAME", "blitter.s"): (278, 0x201CC, "the DMACONR poll ends elsewhere: MAME 0.276's blitter timing "
                                          "(it fails check 11)"),
    ("MAME", "copper.s"): (77, 0x200D0, INTERRUPT_EARLY),
    ("MAME", "cpu_contention.s"): (119, 0x2011E, INTERRUPT_EARLY),
    ("MAME", "denise.s"): (19420, 0x201F8, INTERRUPT_EARLY),
}


def amiga_seconds(frames):
    """vAmiga's whole seconds that cover `frames` frames."""
    return max(1, -(-frames * AMIGA_FRAME // VAMIGA_SECOND))


def parse_fsuae_chip(lines):
    """Chip RAM from amiga_fsuae.lua's "CHIP <address> <bytes>" lines (decimal; anything before
    "CHIP" on a line, such as a log prefix, is skipped), or None when a block is missing."""
    chip = bytearray(0x80000)
    seen = set()
    for line in lines:
        k = line.find("CHIP ")
        if k < 0:
            continue
        f = line[k + 5:].split()
        try:
            base, data = int(f[0]), [int(x) for x in f[1:65]]
        except ValueError:
            continue
        if len(data) == 64 and 0 <= base < len(chip):
            chip[base:base + 64] = bytes(data)
            seen.add(base)
    return bytes(chip) if len(seen) == 0x80000 // 64 else None


def amiga_frame_rows(fb):
    """necro-vm's frame buffer (800x572 little-endian 12-bit colours, two columns a low-res pixel
    and two rows a line) as 400x286 low-res rows of (r, g, b), each component 0-15 times 17."""
    rows = []
    for y in range(0, 572, 2):
        row = []
        for x in range(0, 800, 2):
            p = fb[(y * 800 + x) * 2] | fb[(y * 800 + x) * 2 + 1] << 8
            row.append(((p >> 8 & 15) * 17, (p >> 4 & 15) * 17, (p & 15) * 17))
        rows.append(row)
    return rows


def lores(rows):
    """A screenshot as low-res pixels and one row a line: every other column of one wider than
    600 (high-res), every other row of one taller than 400 (two rows a line)."""
    if len(rows) > 400:
        rows = rows[::2]
    if len(rows[0]) > 600:
        rows = [r[::2] for r in rows]
    return rows


def raw_rgb(path, w):
    """vAmiga's `screenshot save` .raw: RGB24 rows `w` pixels wide."""
    data = open(path, "rb").read()
    return [[tuple(data[(y * w + x) * 3:(y * w + x) * 3 + 3]) for x in range(w)] for y in range(len(data) // (w * 3))]


def best_offset(ours, theirs, near=None, reach=6):
    """The offset (dx, dy) of `theirs` against `ours` at which the most pixels agree, each of our
    colours paired with the one of theirs it meets most (as compare_pictures; palettes differ).
    Searched within `reach` of `near` (each emulator's screenshot sits at a fixed place: see
    AMIGA_SHOT_OFFSETS), or everywhere, coarsely first, without it. Returns (differing pixels, dx,
    dy, overlap in pixels, difference image, theirs cropped to ours)."""
    def score(dx, dy, s):
        pairs = collections.Counter()
        for y in range(0, len(ours), s):
            ty = y + dy
            if not 0 <= ty < len(theirs):
                continue
            ra, rb = ours[y], theirs[ty]
            for x in range(0, len(ra), s):
                tx = x + dx
                if 0 <= tx < len(rb):
                    pairs[ra[x], rb[tx]] += 1
        match, taken, same = {}, set(), 0
        for (pa, pb), n in pairs.most_common():
            if pa not in match and pb not in taken:
                match[pa] = pb
                taken.add(pb)
                same += n
        return sum(pairs.values()) - same, sum(pairs.values())

    h, w = len(ours), len(ours[0])
    th, tw = len(theirs), len(theirs[0])
    if near is None:
        coarse = []
        for dy in range(-h // 3, th - 2 * h // 3 + 1, 8):
            for dx in range(-w // 3, tw - 2 * w // 3 + 1, 8):
                bad, n = score(dx, dy, 8)
                if n:
                    coarse.append((bad / n, dx, dy))
        near = min(coarse)[1:]
        reach = 8
    best = None
    for dy in range(near[1] - reach, near[1] + reach + 1):
        for dx in range(near[0] - reach, near[0] + reach + 1):
            bad, n = score(dx, dy, 2)
            if n and (best is None or bad / n < best[0]):
                best = (bad / n, dx, dy)
    best = None if best is None else min(((score(dx, dy, 1), dx, dy) for dy in range(best[2] - 1, best[2] + 2)
                                          for dx in range(best[1] - 1, best[1] + 2)),
                                         key=lambda b: (b[0][0] / max(b[0][1], 1), -b[0][1]))
    (bad, n), dx, dy = best
    crop = [[theirs[y + dy][x + dx] if 0 <= y + dy < th and 0 <= x + dx < tw else (0, 0, 0) for x in range(w)]
            for y in range(h)]
    _, diff = compare_pictures(ours, crop)
    return bad, dx, dy, n, diff, crop


def autovectors(chip):
    """The handlers of interrupt levels 1-7, from the vector table ($64-$7F) in chip RAM."""
    return {int.from_bytes(chip[a:a + 4], "big") & 0xFFFFFF for a in range(0x64, 0x80, 4)}


def drop_replaced_68k(mame, vectors):
    """As drop_replaced, for the 68000: MAME logs the instruction an interrupt replaces (or the one
    after a STOP the interrupt ends) before the handler's first; necro-vm lists only instructions
    that finish. Drops MAME's entries followed by an interrupt handler's first instruction."""
    return [e for k, e in enumerate(mame) if k + 1 == len(mame) or mame[k + 1][1] not in vectors]


def amiga_block(chip):
    """The result block's words, in hex."""
    return " ".join(chip[AMIGA_RESULT + i:AMIGA_RESULT + i + 2].hex().upper() for i in range(0, AMIGA_RESULT_LEN, 2))


def compare_chip(name, program, ours, theirs, known, strict):
    """Compares chip RAM; prints the differences; returns False on an unexcused one when strict."""
    if theirs is None:
        print(f"{name}: no chip RAM")
        return not strict
    diffs = word_differences(ours, theirs)
    stacks = [i for i in diffs if AMIGA_STACKS[0] <= i < AMIGA_STACKS[1]]
    diffs = [i for i in diffs if not AMIGA_STACKS[0] <= i < AMIGA_STACKS[1]]
    if stacks:
        print(f"{name}: {len(stacks)} words differ in the stacks ({AMIGA_STACKS[0]:06X}-{AMIGA_STACKS[1]:06X}; "
              "not compared)")
    entries = [(ranges, count, why) for p, ranges, count, why in known if p == program]
    diffs, ok = known_words(diffs, entries, 0, f"{name}: known difference (not a failure)",
                            f"{name}: known difference changed")
    if diffs:
        print(f"{name}: chip RAM differs in {len(diffs)} words: " + ", ".join(
            f"{i:06X} {ours[i:i + 2].hex().upper()}/{theirs[i:i + 2].hex().upper()}" for i in diffs[:8]))
        ok = ok and not strict
    else:
        print(f"{name}: chip RAM matches")
    return ok


def run_fsuae(rom, frames, tmp, picture):
    """Runs FS-UAE under Xvfb until amiga_fsuae.lua says it is done; returns (chip RAM or None,
    the screenshot's path or None, the log's tail)."""
    d = os.path.join(tmp, "fsuae")
    shots = os.path.join(d, "shots")
    os.makedirs(shots, exist_ok=True)
    lua = os.path.join(d, "check.lua")
    open(lua, "w").write(open(os.path.join(HERE, "amiga_fsuae.lua")).read().replace("{FRAMES}", str(frames)))
    cfg = os.path.join(d, "necro.fs-uae")
    open(cfg, "w").write("\n".join([
        "[fs-uae]", "amiga_model = A500", f"kickstart_file = {rom}", "chip_memory = 512", "slow_memory = 0",
        f"screenshots_output_dir = {shots}", "screenshots_output_prefix = fsuae", f"base_dir = {d}/base",
        "fullscreen = 0", "uae_sound_output = none", f"uae_lua = {lua}", ""]))
    with free_x_display() as display:
        env = dict(os.environ, DISPLAY=display, SDL_AUDIODRIVER="dummy", HOME=d)
        xvfb = subprocess.Popen(["Xvfb", display, "-screen", "0", "1280x1024x24"], stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL)
        try:
            time.sleep(1)
            p = subprocess.Popen(["fs-uae", "--stdout", cfg], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                 env=env, text=True, errors="replace")
            lines, done, deadline = [], False, time.time() + 120 + frames
            # the deadline is also checked per line, but a silent hang prints none: kill it then
            watchdog = threading.Timer(deadline - time.time(), p.kill)
            watchdog.start()
            try:
                for line in p.stdout:
                    lines.append(line)
                    if "NECRO DONE" in line:
                        done = True
                        break
                    if time.time() > deadline:
                        break
                shot = None
                if done and picture:
                    # no window manager runs: the window is given the focus, not activated
                    win = subprocess.run(["xdotool", "search", "--sync", "--name", "FS-UAE"], env=env,
                                         capture_output=True, text=True, timeout=30).stdout.split()
                    if win:
                        for keys in (["windowfocus", "--sync", win[0]], ["keydown", "F12"], ["key", "s"],
                                     ["keyup", "F12"]):
                            subprocess.run(["xdotool", *keys], env=env, capture_output=True, timeout=30)
                            time.sleep(0.3)
                    for _ in range(50):
                        found = [f for f in os.listdir(shots) if "-full-" in f and f.endswith(".png")]
                        if found:
                            time.sleep(0.5)
                            shot = os.path.join(shots, sorted(found)[0])
                            break
                        time.sleep(0.2)
            finally:
                watchdog.cancel()
                p.kill()
                p.wait()
        finally:
            xvfb.kill()
            xvfb.wait()
    chip = parse_fsuae_chip(lines) if done else None
    tail = "".join(l for l in lines if "CHIP " not in l)[-1500:]
    return chip, shot, tail


@contextlib.contextmanager
def free_x_display():
    """An X display number no server is using (no /tmp/.X<n>-lock)."""
    n = 90
    while os.path.exists(f"/tmp/.X{n}-lock"):
        n += 1
    yield f":{n}"


def amiga_main(args):
    program = os.path.basename(args.program)
    strict = "tests/vm/" in os.path.abspath(args.program).replace("\\", "/")
    seconds = amiga_seconds(args.frames)
    cycles = seconds * VAMIGA_SECOND
    frames = -(-cycles // AMIGA_FRAME)
    print(f"running {seconds} s of vAmiga's time: {cycles} 68000 clocks ({cycles / AMIGA_FRAME:.2f} frames; "
          f"FS-UAE {frames} frames)")
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with (contextlib.nullcontext(args.keep) if args.keep else tempfile.TemporaryDirectory()) as tmp:
        tmp = os.path.abspath(tmp)
        exe, rom = os.path.join(tmp, "program.exe"), os.path.join(tmp, "rom.bin")
        run([os.path.abspath(args.necro), "-t", "amiga", "-o", exe, args.program])
        run([os.path.abspath(args.necro), "-t", "68000", "-I", tmp, "-o", rom,
             os.path.join(ROOT, "tests", "emulator", "support", "amiga_boot.s")])
        data = open(rom, "rb").read()
        entry = int.from_bytes(data[4:8], "big")

        vm_dir, vm_trace = os.path.join(tmp, "vm"), os.path.join(tmp, "vm.txt")
        r = run([os.path.abspath(args.vm), "--target", "amiga", rom, "--cycles", str(cycles),
                 "--trace", vm_trace, "--dump", vm_dir])
        if r.stderr:
            print(r.stderr.strip())
        vm = parse_vm_trace(open(vm_trace).read().splitlines())
        ours = open(os.path.join(vm_dir, "chip.bin"), "rb").read()

        # MAME: our ROM as kick13's, empty ROMs for the keyboard's controller
        roms, mame_dir = os.path.join(tmp, "roms"), os.path.join(tmp, "mame")
        for d in ("a500", "a500kbd_us", mame_dir):
            os.makedirs(os.path.join(roms, d) if d != mame_dir else d, exist_ok=True)
        shutil.copy(rom, os.path.join(roms, "a500", "315093-02.u2"))
        for d in ("a500", "a500kbd_us"):
            open(os.path.join(roms, d, "6570-036"), "wb").write(bytes(2048))
        mame_trace, snap = os.path.join(tmp, "mame.txt"), os.path.join(tmp, "snap")
        lua = os.path.join(tmp, "amiga.lua")
        script = open(os.path.join(HERE, "amiga_mame.lua")).read()
        open(lua, "w").write(script.replace("{ENTRY}", f"{entry:X}").replace("{TRACE}", mame_trace)
                             .replace("{CLOCK}", str(AMIGA_CPU_HZ)).replace("{OUT}", mame_dir)
                             .replace("{CYCLES}", str(cycles)).replace("{SNAPSHOT}", "true" if args.picture else "false"))
        subprocess.run(["mame", "a500", "-bios", "kick13", "-rompath", roms, "-debug", "-debugger", "none",
                        "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo", "-seconds_to_run",
                        str(seconds + 30), "-snapshot_directory", snap, "-autoboot_script", lua],
                       capture_output=True, text=True, timeout=1800)
        mame = parse_genesis_mame_trace(open(mame_trace).read().splitlines()) if os.path.exists(mame_trace) else []
        p = os.path.join(mame_dir, "chip.bin")
        mame_chip = open(p, "rb").read() if os.path.exists(p) else None

        # vAmiga
        va_dir = os.path.join(tmp, "vamiga")
        os.makedirs(va_dir, exist_ok=True)
        va_script = os.path.join(va_dir, "run.retrosh")
        open(va_script, "w").write(open(os.path.join(HERE, "amiga_vamiga.retrosh")).read()
                                   .replace("{ROM}", rom).replace("{SECONDS}", str(seconds)).replace("{OUT}", va_dir))
        r = subprocess.run(["VAHeadless", va_script], capture_output=True, text=True, timeout=600)
        p = os.path.join(va_dir, "chip.bin")
        va_chip = open(p, "rb").read() if os.path.exists(p) else None
        if va_chip is None:
            print("vAmiga: no chip RAM; its output:\n" + (r.stdout + r.stderr)[-1500:])

        # FS-UAE
        fs_chip, fs_shot, fs_log = run_fsuae(rom, frames, tmp, args.picture)
        if fs_chip is None:
            print("FS-UAE: no chip RAM; its output:\n" + fs_log)

        print("result block at $010000:")
        for name, chip in (("necro-vm", ours), ("vAmiga", va_chip), ("MAME", mame_chip), ("FS-UAE", fs_chip)):
            print(f"  {name:9} {amiga_block(chip) if chip else '(none)'}")

        ok = True
        ok &= compare_chip("vAmiga", program, ours, va_chip, KNOWN_VAMIGA_DIFFERENCES, strict)
        ok &= compare_chip("MAME", program, ours, mame_chip, KNOWN_MAME_AMIGA_DIFFERENCES, strict)
        ok &= compare_chip("FS-UAE", program, ours, fs_chip, KNOWN_FSUAE_DIFFERENCES, strict)
        if not mame:
            print("MAME wrote no trace: check tools/vm/amiga_mame.lua with `mame a500 -bios kick13 -debug`")
            ok = False
        else:
            mame = drop_replaced_68k(mame, autovectors(ours))
            ok &= trace_ok("MAME", program, compare_traces("MAME", vm, mame), strict, KNOWN_AMIGA_TRACE_DIFFERENCES)

        if args.picture:
            out = args.out or tmp
            os.makedirs(out, exist_ok=True)
            mine = amiga_frame_rows(open(os.path.join(vm_dir, "frame.bin"), "rb").read())
            png_write(os.path.join(out, "necro-vm.png"), mine)
            shots = sorted(os.path.join(dp, f) for dp, _, fs in os.walk(snap) for f in fs if f.endswith(".png"))
            pictures = [("vAmiga", lambda: raw_rgb(os.path.join(va_dir, "shot.raw"), 716),
                         os.path.exists(os.path.join(va_dir, "shot.raw"))),
                        ("MAME", lambda: png_read(shots[-1])[2], bool(shots)),
                        ("FS-UAE", lambda: png_read(fs_shot)[2], bool(fs_shot))]
            for name, load, there in pictures:
                if not there:
                    print(f"picture: {name} took no screenshot")
                    continue
                theirs = lores(load())
                bad, dx, dy, n, diff, crop = best_offset(mine, theirs, AMIGA_SHOT_OFFSETS[name])
                tag = name.lower().replace("-", "")
                png_write(os.path.join(out, f"{tag}.png"), crop)
                png_write(os.path.join(out, f"{tag}-difference.png"), diff)
                print(f"picture: {bad} of {n} pixels differ from {name}'s ({len(theirs[0])}x{len(theirs)} low-res, "
                      f"at offset {dx},{dy}; report only; PNGs in {out})")
    return 0 if ok else 1


if __name__ == "__main__":
    main()
