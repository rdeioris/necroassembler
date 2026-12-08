#!/usr/bin/env python3
"""Downloads SingleStepTests' 68000 vectors (https://github.com/SingleStepTests/680x0) at a pinned
commit into target/68000-tests/, as one plain-text file per instruction for
crates/necro-vm/tests/m68k_vectors.rs. The vectors have no licence: they are never committed.

    python3 tools/vm/fetch-68000-tests.py [--only ADD.w,NOP]

The text format, one test after another:
    T <name>
    I d0 .. d7 a0 .. a6 usp ssp sr pc p0 p1     (hex)
    F <the same, final>
    RI <addr> <byte> <addr> <byte> ...          (initial RAM, hex)
    RF <addr> <byte> ...                         (final RAM)
    X n <clocks>                                 (idle clocks)
    X <r|w|t> <clocks> <fc> <addr> <b|w> <value> (a bus cycle)
    L <length>
"""
import argparse
import gzip
import json
import os
import sys
import urllib.request

COMMIT = "e0d5ece9670205cc84a0101081837deb446f86a3"
API = f"https://api.github.com/repos/SingleStepTests/680x0/contents/68000/v1?ref={COMMIT}"
RAW = f"https://raw.githubusercontent.com/SingleStepTests/680x0/{COMMIT}/68000/v1/"
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "target", "68000-tests")
REGS = ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5", "a6",
        "usp", "ssp", "sr", "pc"]


def state(s):
    return " ".join(f"{s[r]:X}" for r in REGS) + " " + " ".join(f"{w:X}" for w in s["prefetch"])


def convert(tests):
    out = []
    for t in tests:
        out.append("T " + t["name"])
        out.append("I " + state(t["initial"]))
        out.append("F " + state(t["final"]))
        out.append("RI " + " ".join(f"{a:X} {b:X}" for a, b in t["initial"]["ram"]))
        out.append("RF " + " ".join(f"{a:X} {b:X}" for a, b in t["final"]["ram"]))
        for x in t["transactions"]:
            if x[0] == "n":
                out.append(f"X n {x[1]}")
            else:
                out.append(f"X {x[0]} {x[1]} {x[2]} {x[3]:X} {x[4][1]} {x[5]:X}")
        out.append(f"L {t['length']}")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="comma-separated file names without .json.gz")
    args = ap.parse_args()
    only = set(filter(None, args.only.split(",")))
    os.makedirs(OUT, exist_ok=True)
    marker = os.path.join(OUT, "COMMIT")
    if os.path.exists(marker):
        have = open(marker).read().strip()
        if have != COMMIT:
            sys.exit(f"{OUT} holds the vectors of commit {have}, not {COMMIT}: delete it and run again")
    listing = json.load(urllib.request.urlopen(API))
    files = [e["name"] for e in listing if e["name"].endswith(".json.gz")]
    for name in sorted(files):
        op = name[: -len(".json.gz")]
        if only and op not in only:
            continue
        dest = os.path.join(OUT, op + ".txt")
        if os.path.exists(dest):
            continue
        print("fetching", name, file=sys.stderr)
        data = gzip.decompress(urllib.request.urlopen(RAW + name).read())
        with open(dest + ".tmp", "w") as f:
            f.write(convert(json.loads(data)))
        os.replace(dest + ".tmp", dest)
    with open(os.path.join(OUT, "COMMIT"), "w") as f:
        f.write(COMMIT + "\n")


if __name__ == "__main__":
    main()
