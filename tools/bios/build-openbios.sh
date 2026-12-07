#!/bin/sh
# Builds OpenBIOS, PCSX-Redux's free PlayStation BIOS (MIT licence), from source into build/bios:
# openbios.bin (512 KB), openbios.sym (its function names, "address name") and LICENSE. The
# debugger can boot it, and the emulator tests run under it in MAME. Runs in necro-tools:
#
#   docker run --rm -u $(id -u):$(id -g) -e HOME=/tmp -v $PWD:/work -w /work necro-tools \
#       tools/bios/build-openbios.sh
set -e
cd "$(dirname "$0")/../.."
REPO=https://github.com/pcsx-redux/nugget.git
COMMIT=200ed60e1905d72ff0f49e95772689be0b2ba0e9
SRC=build/bios/nugget

mkdir -p build/bios
[ -d "$SRC/.git" ] || git init -q "$SRC"
git -C "$SRC" fetch -q --depth 1 "$REPO" "$COMMIT"
git -C "$SRC" checkout -q FETCH_HEAD
git -C "$SRC" submodule update -q --init --depth 1 --recursive
# Debian's cross binutils call the object format elf32-tradlittlemips, not nugget's elf32-littlemips.
make -C "$SRC/openbios" PREFIX=mipsel-linux-gnu FORMAT=elf32-tradlittlemips -j"$(nproc)"

cp "$SRC/openbios/openbios.bin" build/bios/openbios.bin
size=$(wc -c < build/bios/openbios.bin)
if [ "$size" -ne 524288 ]; then
    echo "openbios.bin is $size bytes, expected 524288" >&2
    exit 1
fi
mipsel-linux-gnu-nm "$SRC/openbios/openbios.elf" | awk '$2 ~ /^[TtWw]$/ { print $1, $3 }' > build/bios/openbios.sym
cp "$SRC/LICENSE" build/bios/LICENSE
echo "built build/bios/openbios.bin ($(wc -l < build/bios/openbios.sym) symbols)"
