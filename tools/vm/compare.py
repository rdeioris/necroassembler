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
    ap.add_argument("--target", choices=["psx", "genesis", "amiga"], default="psx")
    ap.add_argument("--picture", action="store_true", help="genesis, amiga: also compare the references' pictures "
                    "with necro-vm's")
    ap.add_argument("--out", help="genesis, amiga: where --picture writes its PNGs (default: next to nothing, a "
                    "temporary directory)")
    ap.add_argument("--keep", help="genesis, amiga: work in this directory and keep it (the ROM, the traces, the "
                    "scripts)")
    ap.add_argument("program")
    args = ap.parse_args(argv)
    if args.frames is None:
        args.frames = {"genesis": GENESIS_FRAMES, "amiga": AMIGA_FRAMES}.get(args.target, 2)
    return args


def main():
    args = parse_args()
    if args.target == "genesis":
        sys.exit(genesis_main(args))
    if args.target == "amiga":
        sys.exit(amiga_main(args))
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
]

# Traces known to part, by (reference, source file name): (where, necro-vm's PC there, why), where
# counted after folding loops (tools/vm/compare.py --target genesis on the box, 8 frames). A
# tests/vm program's trace may part only there, or later at that PC (a loop before it ran other
# counts); an example's may part anyway (it polls the beam, and the references' beams start a
# little off necro-vm's).
KNOWN_GENESIS_TRACE_DIFFERENCES = {
    ("MAME", "refresh.s"): (353, 0x2F2, "the sync loops run other counts: MAME 0.276 has no refresh and its beam "
                                        "starts elsewhere"),
    ("MAME", "vdp_dma.s"): (83, 0x2FE, "MAME 0.276 fails check 4 (the VRAM fill)"),
    ("MAME", "vdp_fifo.s"): (94, 0x29A, "MAME 0.276 fails check 3 (no FIFO timing)"),
    ("MAME", "vdp_ports.s"): (96, 0x458, "MAME 0.276 fails check 6 (a status read doesn't clear a pending first "
                                         "word)"),
    ("MAME", "z80_bus.s"): (27, 0x274, "MAME 0.276 fails check 3 (the Z80's RAM)"),
    ("BlastEm", "z80_bus.s"): (40, 0x2C4, "BlastEm 1.0's YM2612 reads busy for a while after a write, so its trace "
                                          "goes round check 4's wait; here the YM2612 is a stub and never busy"),
    ("BlastEm", "vdp_ports.s"): (138, 0x460, "BlastEm 1.0 takes no interrupt while its debugger has a breakpoint on "
                                             "every instruction, so its traced run never enters the VINT handler"),
}

DIRECTIVES = {"dc.b", "dc.w", "dc.l", "dcb.b", "dcb.w", "dcb.l", "ds.b", "ds.w", "ds.l", "incbin", "equ"}


def code_addresses(listing, root):
    """The address of every instruction of a ROM, from necro's --listing ("ADDR  BYTES  file:line"
    for each line that made bytes): lines whose source is a directive (dc, dcb, ds, incbin, or
    one starting with a dot) are data. Source paths are taken from `root`."""
    sources, out = {}, set()
    for line in listing:
        m = re.match(r"([0-9A-F]{6})  ([0-9A-F]{2}(?: [0-9A-F]{2})*)\s+(\S+):(\d+)$", line.strip())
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


def parse_blastem_trace(lines):
    """The "T PC CYCLE" lines of the BlastEm script's breakpoints: (68000 clock, pc). CYCLE is
    master clocks, printed as a signed 32-bit number at the instruction's start: it is unwrapped,
    turned into 68000 clocks, and moved to the instruction's end (the next one's start), as
    necro-vm counts; the last line, with no end, is dropped."""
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
        starts.append((last // 7, pc))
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


def blastem_script(template, pcs, entry, frames, offset, out):
    """The traced run's BlastEm debugger script: a breakpoint on each of `pcs`."""
    sec = blastem_sections(template)
    fill = blastem_filler(sec, frames=frames, limit=frames * GENESIS_FRAME_MCLK - offset, out=out)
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


def compare_traces(name, vm, other):
    """Prints how `other`'s 68000 trace compares with necro-vm's; returns trace_verdict's (same, k, pc)."""
    if not other:
        print(f"{name}: no trace")
        return False, 0, None
    vm = align(vm, other)
    verdict = trace_verdict(vm, other, name, f"{name}: ", 6)
    print(f"  cycles to reach the same instructions (68000 clocks), necro-vm vs {name}:")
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


def known_words(diffs, entries, base, said, changed):
    """Takes the words `entries` ((ranges, count, why) each) expect out of `diffs` (byte offsets
    from `base`), printing each entry after `said`, or after `changed` when it no longer finds
    its count. Returns the words left and whether every entry held."""
    found, ok = set(), True
    for ranges, count, why in entries:
        words = [i for i in diffs if any(s <= base + i < e for s, e in ranges)]
        found.update(words)
        if len(words) == count:
            print(f"{said}: {count} word{'s' if count != 1 else ''}: {why}")
        else:
            ok = False
            print(f"{changed}: expected {count}, got {len(words)}: {why}")
    return [i for i in diffs if i not in found], ok


def compare_memories(name, program, vm_dir, other_dir, known, strict):
    """Compares the four memories; prints the differences, returns False on an unexcused one when strict."""
    ok = True
    for mem, base in GENESIS_MEMORIES:
        pa, pb = os.path.join(vm_dir, mem + ".bin"), os.path.join(other_dir, mem + ".bin")
        if not os.path.exists(pb):
            print(f"{name}: no {mem} dump")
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
        run([os.path.abspath(args.necro), "-t", "genesis", "-o", rom, "--listing", listing, args.program])
        data = pad_rom(open(rom, "rb").read())
        open(rom, "wb").write(data)
        entry = int.from_bytes(data[4:8], "big")

        vm_dir, vm_trace = os.path.join(tmp, "vm"), os.path.join(tmp, "vm.txt")
        r = run([os.path.abspath(args.vm), "--target", "genesis", rom, "--frames", str(args.frames),
                 "--trace", vm_trace, "--dump", vm_dir])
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
        subprocess.run(["mame", "genesis", "-cart", rom, "-debug", "-debugger", "none", "-video", "none",
                        "-sound", "none", "-nothrottle", "-skip_gameinfo", "-seconds_to_run",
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
# examples/amiga/copper.s, whose bars and logo leave one answer (vAmiga with its viewport tracking
# off, as amiga_vamiga.retrosh sets it). The comparison searches a few pixels around it, so a
# picture placed a pixel or a line off shows as that offset. FS-UAE has none: it centres its
# screenshot on the display window, so it is searched for everywhere.
AMIGA_SHOT_OFFSETS = {"vAmiga": (-38, 0), "MAME": (80, -2), "FS-UAE": None}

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
