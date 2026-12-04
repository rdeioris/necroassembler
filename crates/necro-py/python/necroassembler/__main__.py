"""`python -m necroassembler -t <target> source.s [-o out.bin]`"""

import argparse
import sys

from . import AssemblyError, assemble_file, targets


def main(argv=None):
    ap = argparse.ArgumentParser(prog="necroassembler")
    ap.add_argument("-t", "--target", help="CPU or platform (see --targets)")
    ap.add_argument("-o", "--output")
    ap.add_argument("--targets", action="store_true")
    ap.add_argument("source", nargs="?")
    args = ap.parse_args(argv)
    if args.targets:
        for name, desc, is_platform in targets():
            print(f"{name:<10} {desc}{'' if is_platform else ' [cpu]'}")
        return 0
    if not args.target or not args.source:
        ap.error("a target and a source file are required")
    try:
        result = assemble_file(args.source, args.target)
    except AssemblyError as e:
        print(e, file=sys.stderr)
        return 1
    for w in result.warnings:
        print(w, file=sys.stderr)
    out = args.output or args.source.rsplit(".", 1)[0] + ".bin"
    with open(out, "wb") as f:
        f.write(result.bytes)
    return 0


if __name__ == "__main__":
    sys.exit(main())
