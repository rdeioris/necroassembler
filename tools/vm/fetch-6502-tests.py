#!/usr/bin/env python3
"""Downloads the 6502 test data at pinned commits into target/6502-tests/, for
crates/necro-vm/tests/mos6502_vectors.rs and mos6502_klaus.rs. None of it is ever committed.

- SingleStepTests' 65x02 vectors (MIT, https://github.com/SingleStepTests/65x02): the 6502 and
  nes6502 sets, one plain-text file per opcode in target/6502-tests/{6502,nes6502}/XX.txt.
- Klaus Dormann's tests (GPL-3.0, https://github.com/Klaus2m5/6502_65C02_functional_tests) in
  target/6502-tests/klaus/: the functional test's binary and listing, and the decimal test's
  source.

    python3 tools/vm/fetch-6502-tests.py [--only a9,69]

The text format, one test after another (all numbers hex):
    T <name>
    I pc s a x y p
    F pc s a x y p
    RI addr byte addr byte ...     (initial RAM)
    RF addr byte ...               (final RAM)
    C addr value r|w ...           (one triple per cycle)
"""
import argparse
import json
import os
import sys
import urllib.request

VECTORS_COMMIT = "2f6980a2d95757486c7bee24355c360e40e2a224"
VECTORS = f"https://raw.githubusercontent.com/SingleStepTests/65x02/{VECTORS_COMMIT}/"
SETS = ["6502", "nes6502"]
KLAUS_COMMIT = "7954e2dbb49c469ea286070bf46cdd71aeb29e4b"
KLAUS = f"https://raw.githubusercontent.com/Klaus2m5/6502_65C02_functional_tests/{KLAUS_COMMIT}/"
KLAUS_FILES = ["bin_files/6502_functional_test.bin", "bin_files/6502_functional_test.lst", "6502_decimal_test.a65"]
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "target", "6502-tests")
REGS = ["pc", "s", "a", "x", "y", "p"]


def state(s):
    return " ".join(f"{s[r]:X}" for r in REGS)


def convert(tests):
    out = []
    for t in tests:
        out.append("T " + t["name"])
        out.append("I " + state(t["initial"]))
        out.append("F " + state(t["final"]))
        out.append("RI " + " ".join(f"{a:X} {b:X}" for a, b in t["initial"]["ram"]))
        out.append("RF " + " ".join(f"{a:X} {b:X}" for a, b in t["final"]["ram"]))
        out.append("C " + " ".join(f"{a:X} {v:X} {k[0]}" for a, v, k in t["cycles"]))
    return "\n".join(out) + "\n"


def check_commit(name, commit):
    """Refuses to mix data of two commits; records the commit otherwise."""
    marker = os.path.join(OUT, name + ".COMMIT")
    if os.path.exists(marker):
        have = open(marker).read().strip()
        if have != commit:
            sys.exit(f"{OUT} holds {name} data of commit {have}, not {commit}: delete it and run again")
    with open(marker, "w") as f:
        f.write(commit + "\n")


def save(dest, data):
    with open(dest + ".tmp", "wb") as f:
        f.write(data)
    os.replace(dest + ".tmp", dest)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="comma-separated opcodes in hex (a9,69); Klaus's files always")
    args = ap.parse_args()
    only = {o.lower() for o in args.only.split(",") if o}
    os.makedirs(OUT, exist_ok=True)
    check_commit("vectors", VECTORS_COMMIT)
    check_commit("klaus", KLAUS_COMMIT)
    for s in SETS:
        os.makedirs(os.path.join(OUT, s), exist_ok=True)
        for op in range(256):
            name = f"{op:02x}"
            if only and name not in only:
                continue
            dest = os.path.join(OUT, s, name + ".txt")
            if os.path.exists(dest):
                continue
            print("fetching", s, name, file=sys.stderr)
            data = urllib.request.urlopen(f"{VECTORS}{s}/v1/{name}.json").read()
            save(dest, convert(json.loads(data)).encode())
    klaus = os.path.join(OUT, "klaus")
    os.makedirs(klaus, exist_ok=True)
    for path in KLAUS_FILES:
        dest = os.path.join(klaus, os.path.basename(path))
        if not os.path.exists(dest):
            print("fetching", path, file=sys.stderr)
            save(dest, urllib.request.urlopen(KLAUS + path).read())


if __name__ == "__main__":
    main()
