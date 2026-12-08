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
import os
import re
import shutil
import subprocess
import sys
import tempfile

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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("--vm", required=True)
    ap.add_argument("--frames", type=int, default=2)
    ap.add_argument("--bios", help="OpenBIOS's openbios.bin (with openbios.sym next to it)")
    ap.add_argument("--wav", action="store_true", help="also record both sides' audio and report their correlation")
    ap.add_argument("program")
    args = ap.parse_args()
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
        a, b = collapse([pc for _, pc in vm]), collapse([pc for _, pc in mame])
        ok = True
        k = first_difference(a, b)
        ended = k is not None and next((n for n, x in [("necro-vm", a), ("MAME", b)] if ends_mid_loop(x, k)), None)
        if ended:
            short, other = (a, b) if ended == "necro-vm" else (b, a)
            print(f"instructions match: {k} after folding loops, then {ended}'s trace ends partway round a loop "
                  f"(necro-vm ran {len(vm)}, MAME {len(mame)})")
            print(f"  at {k}: {ended}'s trace ended at {short[-1]:08X}, partway round the loop; "
                  f"the other trace goes on to {other[k]:08X}")
        elif k is None:
            print(f"instructions match: {min(len(a), len(b))} after folding loops "
                  f"(necro-vm ran {len(vm)}, MAME {len(mame)})")
        else:
            ok = False
            print(f"instructions differ at {k} (after folding loops):")
            for j in range(max(0, k - 5), min(k + 6, len(a), len(b))):
                print(f"  {'>' if j == k else ' '} necro-vm {a[j]:08X}   MAME {b[j]:08X}")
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
        found = set()
        for p, ranges, count, why in KNOWN_MAME_DIFFERENCES:
            if p != os.path.basename(args.program):
                continue
            words = [i for i in diffs if any(s <= 0x80000000 + i < e for s, e in ranges)]
            found.update(words)
            if len(words) == count:
                print(f"known MAME difference (not a failure): {count} word{'s' if count != 1 else ''}: {why}")
            else:
                ok = False
                print(f"known difference changed: expected {count}, got {len(words)}: {why}")
        diffs = [i for i in diffs if i not in found]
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


if __name__ == "__main__":
    main()
