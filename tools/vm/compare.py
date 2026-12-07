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
reported but only the program's own memory is compared. Loops are folded
before comparing (a block of up to 8 instructions repeated is kept once), since a loop waiting
for hardware runs a different number of times when timing differs. Exits 1 if the instructions
differ, or the RAM does for a tests/vm program, except in the KNOWN_MAME_DIFFERENCES: RAM where
MAME is known to be wrong, which is reported but doesn't fail.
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
CLOCK = 33868800
# Where the CPU goes on an exception: with SR's BEV bit clear, then set.
VECTORS = (0x80000080, 0xBFC00180)


def cells(program, ks, why, rows=range(32)):
    """KNOWN_MAME_DIFFERENCES entries for cells of tests/vm/psx/gpu.s's read-back: 32x32 pixel cells
    of the 512x64 VRAM area at (0,256), 16 to a row, read into RAM at 80100000h (1024 bytes a line)."""
    return [(program, a, a + 64, why)
            for k in ks for r in rows
            for a in [0x80100000 + ((k // 16 * 32 + r) * 512 + k % 16 * 32) * 2]]


# RAM where MAME is known to be wrong, by program: (source file name, start, end (excluded), why,
# and the reference that decides it). A difference inside one is listed but doesn't fail. The
# ps1-tests references (tests/gpu_hardware.rs) are captures of real hardware.
KNOWN_MAME_DIFFERENCES = [
    *cells("gpu.s", [1, 3], "Gouraud colours and triangle edges: ps1-tests gpu/triangle (bit-exact) and gpu/quad"),
    *cells("gpu.s", [2], "triangle edges, at a quad's sides and its diagonal: ps1-tests gpu/quad and gpu/triangle"),
    *cells("gpu.s", [4, 5, 6, 7], "texture coordinates across a polygon, and its edges: ps1-tests gpu/uv-interpolation"),
    *cells("gpu.s", [24], "texture coordinates across a semi-transparent polygon: ps1-tests gpu/uv-interpolation",
           rows=range(17)),
    *cells("gpu.s", [8, 9, 10, 11], "Gouraud colours under the four blend modes (the blended rectangles above "
           "them match): ps1-tests gpu/triangle and gpu/quad", rows=range(7, 32)),
    *cells("gpu.s", [12], "MAME doesn't dither: ps1-tests gpu/triangle's dithered triangle decides it for Gouraud "
           "polygons; that modulated textured polygons are dithered too is psx-spx's"),
    *cells("gpu.s", [16, 17], "line rounding: MAME truncates the minor axis and leaves out the last point; "
           "ps1-tests gpu/lines decides both (the line drawn backwards differs in the same way)"),
    *cells("gpu.s", [21], "with the drawing offset: triangle edges (ps1-tests gpu/triangle) and the line's "
           "last point (ps1-tests gpu/lines)"),
    *cells("gpu.s", [22], "MAME draws a triangle 600 tall and a line 1200 wide; the hardware leaves out primitives "
           "wider than 1023 or taller than 511 (psx-spx; no ps1-tests reference)"),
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
        subprocess.run(["mame", "psu", "-rompath", roms, *media, "-debug", "-debugger", "none",
                        "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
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
            # under OpenBIOS only the program's own memory is compared; the kernel's area differs
            # because MAME side-loads at a frame boundary
            hdr = open(exe, "rb").read()
            load = int.from_bytes(hdr[0x18:0x1C], "little") & 0x1FFFFFFF
            size = min(int.from_bytes(hdr[0x1C:0x20], "little"), len(hdr) - 0x800)
            outside = [i for i in diffs if not load <= i < load + size]
            diffs = [i for i in diffs if load <= i < load + size]
        if outside:
            print(f"{len(outside)} words differ outside the program, in the BIOS's area (not a failure)")
        known = [(s, e, why) for p, s, e, why in KNOWN_MAME_DIFFERENCES if p == os.path.basename(args.program)]
        reasons = {}
        for i in diffs:
            why = next((w for s, e, w in known if s <= 0x80000000 + i < e), None)
            if why:
                reasons.setdefault(why, []).append(i)
        if reasons:
            print("known MAME differences (not a failure):")
            for why, words in reasons.items():
                print(f"  {len(words)} words from {0x80000000 + words[0]:08X}: {why}")
        listed = {i for words in reasons.values() for i in words}
        diffs = [i for i in diffs if i not in listed]
        if diffs:
            print(f"RAM differs in {len(diffs)} words, first at: " + ", ".join(f"{0x80000000 + i:08X}" for i in diffs[:8]))
            ok = ok and not strict_ram
        else:
            print("RAM matches")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
