#!/usr/bin/env python3
"""Compare necroassembler's output with reference assemblers, instruction by instruction.

Runs inside the `necro-tools` Docker image (see tools/docker/Dockerfile):

    python3 tools/conformance/conformance.py --necro target/x86_64-unknown-linux-musl/release/necro z80

For each CPU a generator enumerates instruction forms (the cartesian product of mnemonics and
plausible operands, valid and invalid). Every line is assembled by necroassembler (`necro
--lines`) and by the reference assembler, and the results are compared:

  match       both produce the same bytes
  MISMATCH    both accept the line but the bytes differ          -> failure
  MISSING     the reference accepts it, necroassembler rejects it -> failure
  extra       necroassembler accepts it, the reference rejects it -> reported, allowed
              only when listed in ALLOWED_EXTRA (syntax extensions)
"""

import argparse
import itertools
import os
import re
import subprocess
import sys
import tempfile

# ---------------------------------------------------------------------------- generators


def gen_6502():
    imm, zp, ab = "#$12", "$12", "$1234"
    shapes = [
        "", "A", imm, zp, ab, f"{zp},X", f"{zp},Y", f"{ab},X", f"{ab},Y",
        f"({zp},X)", f"({zp}),Y", f"({ab})", "$10", "$7F",
    ]
    mnems = """ADC AND ASL BCC BCS BEQ BIT BMI BNE BPL BRK BVC BVS CLC CLD CLI CLV CMP CPX CPY DEC DEX DEY
    EOR INC INX INY JMP JSR LDA LDX LDY LSR NOP ORA PHA PHP PLA PLP ROL ROR RTI RTS SBC SEC SED SEI STA
    STX STY TAX TAY TSX TXA TXS TYA""".split()
    for m in mnems:
        for s in shapes:
            yield f"{m} {s}".strip()


Z80_R8 = ["a", "b", "c", "d", "e", "h", "l", "(hl)"]
Z80_IDX8 = ["ixh", "ixl", "iyh", "iyl", "(ix+5)", "(iy-3)", "(ix)"]
Z80_R16 = ["bc", "de", "hl", "sp", "af", "ix", "iy", "af'"]
Z80_MISC = ["i", "r", "(c)", "(bc)", "(de)", "(sp)", "(0x1234)", "(0x12)", "0x12", "0x1234", "f"]
Z80_COND = ["nz", "z", "nc", "po", "pe", "p", "m"]


def gen_z80():
    ops = Z80_R8 + Z80_IDX8 + Z80_R16 + Z80_MISC + Z80_COND
    zero = """nop halt di ei exx rlca rrca rla rra daa cpl scf ccf neg retn reti rrd rld ldi cpi ini outi
    ldd cpd ind outd ldir cpir inir otir lddr cpdr indr otdr ret""".split()
    for m in zero:
        yield m
    one = "push pop inc dec add adc sub sbc and xor or cp rlc rrc rl rr sla sra sll srl jp call ret rst im in djnz jr".split()
    for m in one:
        for o in ops:
            yield f"{m} {o}"
    for m in ["rst"]:
        for v in ["0", "8", "0x10", "0x18", "0x20", "0x28", "0x30", "0x38", "7"]:
            yield f"{m} {v}"
    for m in ["im"]:
        for v in ["0", "1", "2", "3"]:
            yield f"{m} {v}"
    for v in ["0x10", "0x7f"]:
        yield f"jr {v}"
        yield f"djnz {v}"
        for c in ["nz", "z", "nc", "c"]:
            yield f"jr {c},{v}"
    two = "ld ex add adc sbc sub and xor or cp jp call in out".split()
    for m in two:
        for a, b in itertools.product(ops, ops):
            yield f"{m} {a},{b}"
    for m in ["jp", "call"]:
        for c in Z80_COND + ["c"]:
            yield f"{m} {c},0x1234"
    for m in ["bit", "res", "set"]:
        for n in ["0", "3", "7", "8"]:
            for r in Z80_R8 + Z80_IDX8:
                yield f"{m} {n},{r}"
    # undocumented DDCB copies
    for m in ["rlc", "rrc", "rl", "rr", "sla", "sra", "sll", "srl"]:
        for r in ["b", "a"]:
            yield f"{m} (ix+5),{r}"
    for m in ["res", "set"]:
        yield f"{m} 3,(iy+2),c"


GB_R8 = ["a", "b", "c", "d", "e", "h", "l", "(hl)"]
GB_R16 = ["bc", "de", "hl", "sp", "af"]
GB_MISC = ["(c)", "(bc)", "(de)", "(hl+)", "(hl-)", "(hli)", "(hld)", "(0xff00+c)", "(0x1234)", "(0xff44)", "0x12",
           "0x1234", "sp+5", "sp-3", "(0x44)"]
GB_COND = ["nz", "z", "nc"]


def gen_gbz80():
    ops = GB_R8 + GB_R16 + GB_MISC + GB_COND
    zero = "nop halt di ei rlca rrca rla rra daa cpl scf ccf reti ret stop".split()
    for m in zero:
        yield m
    one = "push pop inc dec add adc sub sbc and xor or cp rlc rrc rl rr sla sra swap srl jp call ret rst jr".split()
    for m in one:
        for o in ops:
            yield f"{m} {o}"
    for v in ["0", "8", "0x10", "0x38", "7"]:
        yield f"rst {v}"
    for v in ["0x10", "0x7f"]:
        yield f"jr {v}"
        for c in ["nz", "z", "nc", "c"]:
            yield f"jr {c},{v}"
    two = "ld add adc sbc sub and xor or cp jp call ldh ldi ldd".split()
    for m in two:
        for a, b in itertools.product(ops, ops):
            yield f"{m} {a},{b}"
    for m in ["jp", "call"]:
        for c in GB_COND + ["c"]:
            yield f"{m} {c},0x1234"
    for m in ["bit", "res", "set"]:
        for n in ["0", "3", "7", "8"]:
            for r in GB_R8:
                yield f"{m} {n},{r}"
    yield "ldh (0x44),a"
    yield "ldh a,(0x44)"
    yield "ld hl,sp+5"


# ---------------------------------------------------------------------------- reference assemblers

LD65_CFG = """MEMORY { M: start = 0, size = $10000, file = %O; }
SEGMENTS { CODE: load = M, type = rw; }
"""


M68K_EA = ["d0", "d7", "a0", "a7", "(a0)", "(a1)+", "-(a2)", "0x10(a3)", "-2(a4)", "(8,a5)", "4(a0,d1.w)",
           "4(a0,a2.l)", "-1(a6,d7.l)", "0x1000", "0xfff0", "(0x1000).l", "0x12340", "0xffff8000", "0x20(pc)",
           "0x20(pc,d0.w)", "#1", "#8", "#0x7f", "#0x1234", "#0x12345678"]
M68K_SIZES = ["", ".b", ".w", ".l"]
M68K_CC = "t f hi ls cc hs cs lo ne eq vc vs pl mi ge lt gt le".split()


def gen_m68k():
    for m in "nop rts rte rtr reset trapv illegal".split():
        yield m
    two = """move add sub cmp and or eor adda suba cmpa movea addq subq addi subi cmpi andi ori eori addx subx
    abcd sbcd cmpm lea chk mulu muls divu divs btst bchg bclr bset movep exg""".split()
    for m in two:
        for sz in M68K_SIZES:
            for a in M68K_EA:
                for b in M68K_EA:
                    yield f"{m}{sz} {a},{b}"
    one = "clr neg negx not tst nbcd tas pea jmp jsr swap ext unlk asl asr lsl lsr rol ror roxl roxr".split()
    one += ["s" + c for c in M68K_CC]
    for m in one:
        for sz in M68K_SIZES:
            for a in M68K_EA:
                yield f"{m}{sz} {a}"
    for m in "asl asr lsl lsr rol ror roxl roxr".split():
        for sz in M68K_SIZES:
            for a in ["#1", "#8", "#0", "#9", "d1", "d7"]:
                yield f"{m}{sz} {a},d2"
    for sz in ["", ".w", ".l", ".b"]:
        for lst in ["d0", "a3", "d0-d3/a0", "a0-a6", "d0/d2/d4", "d0-d7/a0-a7", "d1-d1"]:
            for ea in M68K_EA:
                yield f"movem{sz} {lst},{ea}"
                yield f"movem{sz} {ea},{lst}"
    targets = ["0x2", "0x4", "0x10", "0x80", "0x82", "0x1000", "-0x7e", "-0x80", "-0x7ffe", "0x8000"]
    for m in ["bra", "bsr"] + ["b" + c for c in M68K_CC]:
        for sz in ["", ".s", ".b", ".w", ".l"]:
            for t in targets:
                # unsized branches to short-range targets are short here and word in GNU as
                # (for label+offset operands): tested by the unit tests instead
                if sz == "" and t not in ("0x2", "0x1000", "-0x7ffe", "0x8000"):
                    continue
                yield f"{m}{sz} {t}"
    for m in ["dbra"] + ["db" + c for c in M68K_CC]:
        for sz in ["", ".w"]:
            for t in targets:
                yield f"{m}{sz} d3,{t}"
    for src in ["d0", "(a0)", "#0x1f", "#0x2700", "a0", "sr", "ccr", "usp"]:
        for dst in ["sr", "ccr", "usp", "d1", "(a1)", "a1"]:
            for sz in M68K_SIZES:
                yield f"move{sz} {src},{dst}"
    for m in ["ori", "andi", "eori", "or", "and", "eor", "addi", "subi"]:
        for sz in M68K_SIZES:
            for v in ["#0x1f", "#0x2700", "#0x12345"]:
                for dst in ["ccr", "sr"]:
                    yield f"{m}{sz} {v},{dst}"
    for v in ["#0", "#15", "#16", "#-1"]:
        yield f"trap {v}"
    for v in ["#0x2700", "#0", "#0x10000"]:
        yield f"stop {v}"
    for v in ["#-8", "#0", "#0x7fff", "#0x8000", "#-0x8000"]:
        yield f"link a6,{v}"
        yield f"link.w a6,{v}"
    for v in ["#-128", "#127", "#128", "#255", "#-129"]:
        for d in ["d0", "a0", "(a0)"]:
            yield f"moveq {v},{d}"
            yield f"move.l {v},{d}"


def ref_ca65(lines, tmp):
    cfg = os.path.join(tmp, "ld.cfg")
    with open(cfg, "w") as f:
        f.write(LD65_CFG)
    out = []
    for i, line in enumerate(lines):
        src = os.path.join(tmp, f"l{i}.s")
        obj = os.path.join(tmp, f"l{i}.o")
        binf = os.path.join(tmp, f"l{i}.bin")
        with open(src, "w") as f:
            f.write(f'.setcpu "6502"\n.org 0\n{line}\n')
        r = subprocess.run(["ca65", "-o", obj, src], capture_output=True, text=True)
        if r.returncode != 0:
            out.append(None)
            continue
        r = subprocess.run(["ld65", "-C", cfg, "-o", binf, obj], capture_output=True, text=True)
        if r.returncode != 0:
            out.append(None)
            continue
        out.append(open(binf, "rb").read())
    return out


def ref_gnu_as(lines, tmp, march, chunk=500, tool="z80-unknown-coff", fix=None):
    """Assembles in chunks; a chunk that crashes GNU as is split until single lines remain."""
    # A quote (af') can make GNU as misnumber the lines after it, so such lines go alone.
    out = [None] * len(lines)
    plain = [i for i, l in enumerate(lines) if "'" not in l]
    quoted = [i for i, l in enumerate(lines) if "'" in l]
    cfg = (march, tool, fix or fix_branch)
    for start in range(0, len(plain), chunk):
        idx = plain[start:start + chunk]
        for i, r in zip(idx, _gnu_as_chunk([lines[i] for i in idx], tmp, cfg)):
            out[i] = r
    for i in quoted:
        out[i] = _gnu_as_chunk([lines[i]], tmp, cfg)[0]
    return out


def _gnu_as_chunk(lines, tmp, cfg):
    try:
        return _gnu_as_once(lines, tmp, cfg)
    except RuntimeError:
        if len(lines) == 1:
            return [None]
        mid = len(lines) // 2
        return _gnu_as_chunk(lines[:mid], tmp, cfg) + _gnu_as_chunk(lines[mid:], tmp, cfg)


def _gnu_as_once(lines, tmp, cfg):
    """One file, one label per line; addresses from the symbol table, errors from stderr."""
    march, tool, fix = cfg
    src = os.path.join(tmp, "all.s")
    obj = os.path.join(tmp, "all.o")
    binf = os.path.join(tmp, "all.bin")
    with open(src, "w") as f:
        for i, line in enumerate(lines):
            # branch targets are written relative to the line's own label so that per-line and
            # whole-file assembly agree
            f.write(f"L{i}: {fix(line, f'L{i}')}\n")
        f.write(f"L{len(lines)}:\n")
    if os.path.exists(obj):
        os.remove(obj)
    flags = ["-Z", f"-march={march}"] if tool.startswith("z80") else march.split()
    r = subprocess.run([f"{tool}-as", *flags, "-o", obj, src], capture_output=True, text=True)
    if "Internal error" in r.stderr or not os.path.exists(obj):
        raise RuntimeError(r.stderr[-300:])
    bad = set()
    for m in re.finditer(r"all\.s:(\d+): Error", r.stderr):
        bad.add(int(m.group(1)) - 1)
    subprocess.run([f"{tool}-objcopy", "-j", ".text", "-O", "binary", obj, binf], check=True)
    data = open(binf, "rb").read()
    nm = subprocess.run([f"{tool}-nm", obj], capture_output=True, text=True).stdout
    addr = {}
    for line in nm.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[2].startswith("L"):
            addr[int(parts[2][1:])] = int(parts[0], 16)
    # relocations mark operands GNU as took as (undefined) symbols, e.g. `ld a,nz`
    relocs = []
    dump = subprocess.run([f"{tool}-objdump", "-r", obj], capture_output=True, text=True).stdout
    for line in dump.splitlines():
        m = re.match(r"^([0-9a-f]{8})\s+\S+\s+(\S+)", line)
        if m:
            relocs.append(int(m.group(1), 16))
    out = []
    present = sorted(addr)
    for i in range(len(lines)):
        nxt = next((j for j in present if j > i), None)
        has_reloc = i in addr and nxt is not None and any(addr[i] <= r < addr[nxt] for r in relocs)
        # a missing label means the reference mis-parsed the line (e.g. a stray quote)
        if i in bad or has_reloc or i not in addr or nxt != i + 1:
            out.append(None)
        else:
            out.append(data[addr[i]:addr[nxt]])
    return out


def _rgbasm_one(args):
    i, line, tmp = args
    src = os.path.join(tmp, f"g{i}.s")
    obj = os.path.join(tmp, f"g{i}.o")
    binf = os.path.join(tmp, f"g{i}.gb")
    # rgbasm: [mem] instead of (mem), $hex instead of 0x
    rgb = re.sub(r"\(([^()]*)\)", r"[\1]", line).replace("0x", "$")
    with open(src, "w") as f:
        f.write(f'SECTION "t", ROM0[$0]\n{rgb}\n')
    r = subprocess.run(["rgbasm", "-o", obj, src], capture_output=True, text=True)
    if r.returncode != 0:
        return None
    r = subprocess.run(["rgblink", "-x", "-o", binf, obj], capture_output=True, text=True)
    if r.returncode != 0:
        return None
    return open(binf, "rb").read()


def ref_rgbasm(lines, tmp):
    from multiprocessing import Pool

    with Pool(os.cpu_count()) as pool:
        return pool.map(_rgbasm_one, [(i, l, tmp) for i, l in enumerate(lines)], chunksize=64)


BRANCH = re.compile(r"^(jr|djnz)\s+((?:nz|z|nc|c),)?(0x[0-9a-f]+)$", re.I)


def fix_branch(line, label):
    m = BRANCH.match(line)
    if not m:
        return line
    return f"{m.group(1)} {m.group(2) or ''}{label}+{m.group(3)}"


M68K_BRANCH = re.compile(r"^(b\w+(?:\.\w)?\s+|db\w+(?:\.\w)?\s+d\d,)(-?0x[0-9a-f]+)$", re.I)
M68K_PCREL = re.compile(r"(-?0x[0-9a-f]+)(\(pc)", re.I)


def fix_m68k(line, label):
    """Branch and PC-relative operands are target addresses for necro (each line sits at 0)."""
    m = M68K_BRANCH.match(line)
    if m:
        return f"{m.group(1)}{label}+{m.group(2)}"
    return M68K_PCREL.sub(lambda m: f"{label}+{m.group(1)}{m.group(2)}", line)


# ---------------------------------------------------------------------------- comparison

CPUS = {
    "6502": (gen_6502, lambda lines, tmp: ref_ca65(lines, tmp), "6502"),
    "z80": (gen_z80, lambda lines, tmp: ref_gnu_as(lines, tmp, "z80+xyhl+sli+xdcb"), "z80"),
    "gbz80": (gen_gbz80, lambda lines, tmp: ref_rgbasm(lines, tmp), "lr35902"),
    "m68k": (gen_m68k, lambda lines, tmp: ref_gnu_as(lines, tmp, "-m68000 --register-prefix-optional", tool="m68k-linux-gnu",
                                                       fix=fix_m68k), "68000"),
}

# Forms necroassembler accepts on purpose although the reference rejects them.
ALLOWED_EXTRA = {
    "6502": [r"^\w+$"],  # e.g. ASL with no operand (accumulator)
    "z80": [
        r"^(sub|and|xor|or|cp) a,",  # explicit accumulator
        r"^(add|adc|sbc) [^,]+$",  # implicit accumulator (sjasmplus, pasmo)
        r"^jp (hl|ix|iy)$",
        r"^in \(c\)$",
        r"^in f,\(c\)$",  # undocumented
    ],
    "m68k": [
        r"^[as]bcd\.b ",  # explicit size (vasm, Devpac)
        r"^exg\.l ",
        r"^movep(\.[wl])? .*\(a\d\)(,|$)",  # (An) as 0(An)
        r"^(s|db)(hs|lo)[ .]",  # Motorola condition aliases GNU as lacks for Scc/DBcc
        r"^(as|ls|ro|rox)[lr](\.[bwl])? d\d$",  # shift a data register by 1 (vasm, Devpac)
    ],
    "gbz80": [
        r"^jp \(hl\)$",  # Z80 spelling
        r"^ld (a,\(c\)|\(c\),a)$",  # short for ldh
        r"^ldh (a,\(0x[0-9a-f]{1,2}\)|\(0x[0-9a-f]{1,2}\),a)$",  # ldh with the low byte only (old syntax)
    ],
}

# Forms the reference accepts but that are almost certainly typos; necroassembler rejects them.
ALLOWED_STRICTER = {
    # GNU as treats (n) as a plain number and (c) as c in these positions
    "z80": [r"^ld \((hl|ix[^)]*|iy[^)]*)\),\((c|0x[0-9a-f]+)\)$", r"^ld \(0x[0-9a-f]+\),\((hl|bc|de|sp)\)$"],
    "m68k": [
        r"^(add|sub)q?\.b #[^,]+,a\d$",  # no byte operations on address registers
        r"^b(tst|chg|clr|set)\.b [^,]+,d\d$",  # bit operations on Dn are .L
        r"^b(tst|chg|clr|set)\.l [^,]+,[^d]",  # and on memory .B
    ],
    "gbz80": [r"^ld \((hl)\),\((c|0x[0-9a-f]+)\)$", r"^ld \(0x[0-9a-f]+\),\((hl|bc|de|sp)\)$"],
}


def run_necro(necro, target, lines, tmp):
    src = os.path.join(tmp, "necro.s")
    with open(src, "w") as f:
        for line in lines:
            f.write(line + "\n")
    r = subprocess.run([necro, "-t", target, "--lines", src], capture_output=True, text=True, check=True)
    out, errors = [], []
    for line in r.stdout.splitlines():
        if line.startswith("ERR"):
            out.append(None)
            errors.append(line[4:])
        else:
            out.append(bytes.fromhex(line.replace(" ", "")))
            errors.append(None)
    assert len(out) == len(lines), (len(out), len(lines))
    return out, errors


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("--show", type=int, default=40, help="how many failures to print per category")
    ap.add_argument("--verbose", action="store_true", help="also list lines rejected as stricter than the reference")
    ap.add_argument("cpus", nargs="*", default=list(CPUS))
    args = ap.parse_args()
    failed = False
    for cpu in args.cpus:
        gen, ref, target = CPUS[cpu]
        lines = list(dict.fromkeys(gen()))
        with tempfile.TemporaryDirectory() as tmp:
            ours, errors = run_necro(args.necro, target, lines, tmp)
            theirs = ref(lines, tmp)
        cats = {"match": [], "MISMATCH": [], "MISSING": [], "extra": [], "stricter": [], "both reject": []}
        for line, a, b, e in zip(lines, ours, theirs, errors):
            if a is None and b is None:
                cats["both reject"].append(line)
            elif a is None and any(re.search(p, line, re.I) for p in ALLOWED_STRICTER.get(cpu, [])):
                cats["stricter"].append((line, b))
            elif a is None and "out of range" in e:
                # the reference silently truncates values that do not fit
                cats["stricter"].append((line, b))
            elif a is None:
                cats["MISSING"].append((line, b))
            elif b is None:
                if any(re.search(p, line, re.I) for p in ALLOWED_EXTRA.get(cpu, [])):
                    cats["match"].append(line)
                else:
                    cats["extra"].append((line, a))
            elif a == b:
                cats["match"].append(line)
            else:
                cats["MISMATCH"].append((line, a, b))
        print(f"== {cpu}: {len(lines)} lines: " + ", ".join(f"{k} {len(v)}" for k, v in cats.items()))
        for k in ["MISMATCH", "MISSING", "extra"] + (["stricter"] if args.verbose else []):
            for item in cats[k][: args.show]:
                line, *data = item
                print(f"  {k:8} {line:28} " + "  ".join(d.hex(" ") for d in data))
        if cats["MISMATCH"] or cats["MISSING"] or cats["extra"]:
            failed = True
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
