#!/usr/bin/env python3
"""Imports the SPU memory-transfer log of JaCzekanski's ps1-tests (MIT licence) for necro-vm's tests:

    python3 tools/vm/import-spu-tests.py

Fetches the repository at a pinned commit into build/ps1-tests (nothing from it is built or run)
and copies spu/memory-transfer/psx.log, the results of that test on a real console, with the
repository's LICENSE and a README naming the source and the commit into
crates/necro-vm/tests/data/spu. crates/necro-vm/tests/spu_hardware.rs rewrites its cases.
"""

import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
REPO = "https://github.com/JaCzekanski/ps1-tests"
COMMIT = "f727802fead11f1daa7549285548392ef87749cb"
SRC = os.path.join(ROOT, "build", "ps1-tests")
OUT = os.path.join(ROOT, "crates", "necro-vm", "tests", "data", "spu")

README = """# SPU hardware log

`psx.log` is the log of `spu/memory-transfer` from [ps1-tests]({repo}) by Jakub Czekański, at
commit `{commit}`, under the MIT licence in `LICENSE`: the test's results on a real console.
`crates/necro-vm/tests/spu_hardware.rs` rewrites its 7 cases for necro-vm (the test program is not
run) and requires them all to pass. Regenerate with `python tools/vm/import-spu-tests.py`.
"""


def fetch():
    if not os.path.isdir(os.path.join(SRC, ".git")):
        subprocess.run(["git", "init", "-q", SRC], check=True)
    subprocess.run(["git", "-C", SRC, "fetch", "-q", "--depth", "1", REPO, COMMIT], check=True)
    subprocess.run(["git", "-C", SRC, "checkout", "-q", "FETCH_HEAD"], check=True)


def main():
    fetch()
    os.makedirs(OUT, exist_ok=True)
    shutil.copy(os.path.join(SRC, "spu", "memory-transfer", "psx.log"), os.path.join(OUT, "psx.log"))
    shutil.copy(os.path.join(SRC, "LICENSE"), os.path.join(OUT, "LICENSE"))
    with open(os.path.join(OUT, "README.md"), "w", encoding="utf-8", newline="\n") as f:
        f.write(README.format(repo=REPO, commit=COMMIT))
    print(f"wrote the log to {os.path.relpath(OUT, ROOT)}")


if __name__ == "__main__":
    sys.exit(main())
