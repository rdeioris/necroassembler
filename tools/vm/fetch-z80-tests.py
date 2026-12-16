#!/usr/bin/env python3
"""Downloads SingleStepTests' Z80 vectors (https://github.com/SingleStepTests/z80, MIT licence) at a
pinned commit into target/z80-tests/, as one plain-text file per instruction for
crates/necro-vm/tests/z80_vectors.rs, and the zexdoc and zexall exercisers (Frank Cringle's, GPL,
from https://github.com/anotherlin/z80emu at a pinned commit, SHA-256 checked) into target/zex/
for crates/necro-vm/tests/z80_zex.rs. The MIT licence would allow redistributing the vectors, but
like the 68000's they are never committed (1.4 GB of JSON); nor are the exercisers.

    python3 tools/vm/fetch-z80-tests.py [--only 00,ed_b0,dd_cb___06]

A file's name is the vectors' with its spaces as underscores (`dd cb __ 06` is `dd_cb___06`).

The text format, one test after another:
    T <name>
    I pc sp a b c d e f h l i r ei wz ix iy af_ bc_ de_ hl_ im p q iff1 iff2   (hex)
    F <the same, final>
    RI <addr> <byte> <addr> <byte> ...          (initial RAM, hex)
    RF <addr> <byte> ...                         (final RAM)
    C <addr>,<data>,<pins> ...                   (one per T-state: hex, `-` for null; pins as the
                                                  vectors give them, rwmi or -)
    P <addr> <byte> <r|w> ...                    (the I/O transactions, hex)
"""
import argparse
import hashlib
import json
import os
import sys
import urllib.parse
import urllib.request

COMMIT = "ebe1875d48f374bcfd4b505d8eb8ee751568b5f7"
TREE = f"https://api.github.com/repos/SingleStepTests/z80/git/trees/{COMMIT}?recursive=1"
RAW = f"https://raw.githubusercontent.com/SingleStepTests/z80/{COMMIT}/"
ZEX_COMMIT = "1c418fa0d719abab9273131113defbe276101d95"
ZEX_RAW = f"https://raw.githubusercontent.com/anotherlin/z80emu/{ZEX_COMMIT}/testfiles/"
ZEX = {
    "zexdoc.com": "34923a7ed82285d3038b2d54bd64899e12173eebb61f9d07b4fc72e78af2ae8f",
    "zexall.com": "6e2da55147a04f28d303d5da6a1e6b771557ac244653590a0f24a2d39c8537e8",
}
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "target", "z80-tests")
ZEX_OUT = os.path.join(HERE, "..", "..", "target", "zex")
REGS = ["pc", "sp", "a", "b", "c", "d", "e", "f", "h", "l", "i", "r", "ei", "wz", "ix", "iy", "af_", "bc_", "de_",
        "hl_", "im", "p", "q", "iff1", "iff2"]


def state(s):
    return " ".join(f"{s[r]:X}" for r in REGS)


def hexn(v):
    return "-" if v is None else f"{v:X}"


def convert(tests):
    out = []
    for t in tests:
        out.append("T " + t["name"])
        out.append("I " + state(t["initial"]))
        out.append("F " + state(t["final"]))
        out.append("RI " + " ".join(f"{a:X} {b:X}" for a, b in t["initial"]["ram"]))
        out.append("RF " + " ".join(f"{a:X} {b:X}" for a, b in t["final"]["ram"]))
        out.append("C " + " ".join(f"{hexn(a)},{hexn(d)},{p}" for a, d, p in t["cycles"]))
        out.append("P " + " ".join(f"{a:X} {v:X} {k}" for a, v, k in t.get("ports", [])))
    return "\n".join(out) + "\n"


def fetch_zex():
    os.makedirs(ZEX_OUT, exist_ok=True)
    for name, digest in ZEX.items():
        dest = os.path.join(ZEX_OUT, name)
        if os.path.exists(dest):
            continue
        print("fetching", name, file=sys.stderr)
        data = urllib.request.urlopen(ZEX_RAW + name).read()
        got = hashlib.sha256(data).hexdigest()
        if got != digest:
            sys.exit(f"{name}: SHA-256 {got}, expected {digest}")
        with open(dest, "wb") as f:
            f.write(data)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="comma-separated file names without .txt (spaces as _)")
    ap.add_argument("--no-zex", action="store_true", help="skip zexdoc and zexall")
    args = ap.parse_args()
    only = set(filter(None, args.only.split(",")))
    if not args.no_zex:
        fetch_zex()
    os.makedirs(OUT, exist_ok=True)
    marker = os.path.join(OUT, "COMMIT")
    if os.path.exists(marker):
        have = open(marker).read().strip()
        if have != COMMIT:
            sys.exit(f"{OUT} holds the vectors of commit {have}, not {COMMIT}: delete it and run again")
    tree = json.load(urllib.request.urlopen(TREE))
    if tree.get("truncated"):
        sys.exit("the repository's tree listing came back truncated")
    files = [e["path"] for e in tree["tree"] if e["path"].startswith("v1/") and e["path"].endswith(".json")]
    for path in sorted(files):
        op = path[len("v1/"): -len(".json")].replace(" ", "_")
        if only and op not in only:
            continue
        dest = os.path.join(OUT, op + ".txt")
        if os.path.exists(dest):
            continue
        print("fetching", path, file=sys.stderr)
        data = urllib.request.urlopen(RAW + urllib.parse.quote(path)).read()
        with open(dest + ".tmp", "w") as f:
            f.write(convert(json.loads(data)))
        os.replace(dest + ".tmp", dest)
    with open(marker, "w") as f:
        f.write(COMMIT + "\n")


if __name__ == "__main__":
    main()
