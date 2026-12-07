#!/usr/bin/env python3
"""Imports the GTE hardware cases of JaCzekanski's ps1-tests (MIT licence) for necro-vm's tests:

    python3 tools/vm/import-gte-tests.py

Fetches the repository at a pinned commit into build/ps1-tests (nothing from it is built or run),
parses gte/test-all/tests.c and writes crates/necro-vm/tests/data/gte-test-all.bin, the
repository's LICENSE and a README naming the source and the commit next to it. Each case gives
the 64 registers written (in order, after writing 0 to all of them), a command (or none) and the
64 registers read back; crates/necro-vm/tests/gte_hardware.rs runs them.

gte-test-all.bin, all little-endian u32: "GTE1", the number of cases, then per case the command
word (FFFFFFFFh: no command, only the writes and reads), the 64 inputs and the 64 outputs.
"""

import os
import re
import shutil
import struct
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
REPO = "https://github.com/JaCzekanski/ps1-tests"
COMMIT = "f727802fead11f1daa7549285548392ef87749cb"
SRC = os.path.join(ROOT, "build", "ps1-tests")
OUT = os.path.join(ROOT, "crates", "necro-vm", "tests", "data")
MAGIC = b"GTE1"
NONE = 0xFFFFFFFF

CASE = re.compile(
    r'\{ // test (\d+)\s*\.name = "[^"]*",\s*\.input = \{ // Input registers\n(.*?)\n  \},\s*'
    r'\.opcode = (0x[0-9a-f]{8}), // [^\n]*\n\s*\.output = \{ // Expected output\n(.*?)\n  \}',
    re.S,
)
REG = re.compile(r"^    (0x[0-9a-f]{8}), // r\[(\d+)\]$")


def registers(block, number):
    """The 64 values of an .input or .output block, checked to be r[0]..r[63] in order."""
    values = []
    for k, line in enumerate(block.split("\n")):
        m = REG.match(line)
        if not m or int(m.group(2)) != k:
            raise ValueError(f"test {number}: unexpected line {line!r}")
        values.append(int(m.group(1), 16))
    if len(values) != 64:
        raise ValueError(f"test {number}: {len(values)} registers, not 64")
    return values


def parse(text):
    """tests.c's cases as (number, command, inputs, outputs), in order."""
    text = text.replace("\r\n", "\n")
    cases = []
    for m in CASE.finditer(text):
        number = int(m.group(1))
        cases.append((number, int(m.group(3), 16), registers(m.group(2), number), registers(m.group(4), number)))
    count = re.search(r"#define TEST_COUNT (\d+)", text)
    if count and int(count.group(1)) != len(cases):
        raise ValueError(f"parsed {len(cases)} cases, tests.c says {count.group(1)}")
    if [c[0] for c in cases] != list(range(1, len(cases) + 1)):
        raise ValueError("the cases are not numbered 1, 2, 3...")
    return cases


def encode(cases):
    out = bytearray(MAGIC + struct.pack("<I", len(cases)))
    for _, op, inputs, outputs in cases:
        out += struct.pack("<129I", op, *inputs, *outputs)
    return bytes(out)


def fetch():
    if not os.path.isdir(os.path.join(SRC, ".git")):
        subprocess.run(["git", "init", "-q", SRC], check=True)
    subprocess.run(["git", "-C", SRC, "fetch", "-q", "--depth", "1", REPO, COMMIT], check=True)
    subprocess.run(["git", "-C", SRC, "checkout", "-q", "FETCH_HEAD"], check=True)


README = """# GTE hardware cases

`gte-test-all.bin` holds the {count} cases of `gte/test-all/tests.c` from
[ps1-tests]({repo}) by Jakub Czekański, at commit `{commit}`, under the MIT licence in
`LICENSE`. `tools/vm/import-gte-tests.py` made it (see its docstring for the format);
`crates/necro-vm/tests/gte_hardware.rs` runs it. The repository says its results are meant to be
checked against a real console; MAME cross-checks them through `tests/vm/psx/gte.s`.
"""


def main():
    fetch()
    with open(os.path.join(SRC, "gte", "test-all", "tests.c"), encoding="utf-8") as f:
        cases = parse(f.read())
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, "gte-test-all.bin"), "wb") as f:
        f.write(encode(cases))
    shutil.copy(os.path.join(SRC, "LICENSE"), os.path.join(OUT, "LICENSE"))
    with open(os.path.join(OUT, "README.md"), "w", encoding="utf-8", newline="\n") as f:
        f.write(README.format(count=len(cases), repo=REPO, commit=COMMIT))
    commands = sum(1 for c in cases if c[1] != NONE)
    print(f"wrote {len(cases)} cases ({commands} with a command) to {os.path.relpath(OUT, ROOT)}")


if __name__ == "__main__":
    sys.exit(main())
