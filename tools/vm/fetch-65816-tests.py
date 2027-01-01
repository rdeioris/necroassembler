#!/usr/bin/env python3
"""Downloads 65816 test data at a pinned commit into target/65816-tests/, for
crates/necro-vm/tests/w65816_vectors.rs. None of it is ever committed.

SingleStepTests' vectors (https://github.com/SingleStepTests/65816) have 10,000 tests for each opcode in
each mode, 2 GB in all. Only the start of each file is fetched, for its first 500 or so, and each becomes a
plain-text file XX.n.txt (native) or XX.e.txt (emulating the 6502).

    python3 tools/vm/fetch-65816-tests.py [--only a9,69] [--tests 500]

The text format, one test after another (all numbers hex, but the cycles):
    T <name>
    I pc s p a x y dbr d pbr e
    F pc s p a x y dbr d pbr e
    RI addr byte addr byte ...     (initial RAM)
    RF addr byte ...               (final RAM)
    C count                        (cycles)
"""
import argparse
import concurrent.futures
import json
import os
import sys
import urllib.request

COMMIT = "307c63f5673c8c6b861c52f71ddb89212a227480"
BASE = f"https://raw.githubusercontent.com/SingleStepTests/65816/{COMMIT}/v1/"
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target", "65816-tests")
REGS = ["pc", "s", "p", "a", "x", "y", "dbr", "d", "pbr", "e"]


def first(text, count):
    """The first tests of a JSON list whose end may be missing."""
    decoder, at, tests = json.JSONDecoder(), text.index("[") + 1, []
    while len(tests) < count:
        while at < len(text) and text[at] in " \r\n\t,":
            at += 1
        try:
            test, at = decoder.raw_decode(text, at)
        except ValueError:
            break
        tests.append(test)
    return tests


def convert(tests):
    def state(s):
        return " ".join(f"{s[r]:X}" for r in REGS)

    def ram(s):
        return " ".join(f"{a:X} {v:X}" for a, v in s["ram"])

    out = []
    for t in tests:
        out += ["T " + t["name"], "I " + state(t["initial"]), "F " + state(t["final"]), "RI " + ram(t["initial"]),
                "RF " + ram(t["final"]), f"C {len(t['cycles'])}"]
    return "\n".join(out) + "\n"


def fetch(name, count):
    dest = os.path.join(OUT, name + ".txt")
    if os.path.exists(dest):
        return
    # the block moves have 200 long tests
    size = count * 1200 if name[:2] not in ("44", "54") else 64 << 20
    ask = urllib.request.Request(f"{BASE}{name}.json", headers={"Range": f"bytes=0-{size - 1}"})
    tests = first(urllib.request.urlopen(ask).read().decode(errors="ignore"), count)
    if not tests:
        sys.exit(f"no tests in {name}")
    with open(dest + ".tmp", "w") as f:
        f.write(convert(tests))
    os.replace(dest + ".tmp", dest)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="comma-separated opcodes in hex (a9,69)")
    ap.add_argument("--tests", type=int, default=500, help="how many of each file")
    args = ap.parse_args()
    only = {o.lower() for o in args.only.split(",") if o}
    os.makedirs(OUT, exist_ok=True)
    marker = os.path.join(OUT, "COMMIT")
    if os.path.exists(marker) and open(marker).read().strip() != COMMIT:
        sys.exit(f"{OUT} holds data of another commit than {COMMIT}: delete it and run again")
    with open(marker, "w") as f:
        f.write(COMMIT + "\n")
    names = [f"{op:02x}.{mode}" for op in range(256) for mode in "ne" if not only or f"{op:02x}" in only]
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda n: fetch(n, args.tests), names))


if __name__ == "__main__":
    main()
