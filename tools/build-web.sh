#!/bin/sh
# Builds the WASM module and its JS glue into web/pkg (needs the wasm32-unknown-unknown target
# and wasm-bindgen-cli 0.2.127). Serve web/ with any static server afterwards.
set -e
cd "$(dirname "$0")/.."
cargo build --release --target wasm32-unknown-unknown -p necro-wasm
wasm-bindgen --target web --out-dir web/pkg target/wasm32-unknown-unknown/release/necro_wasm.wasm
if command -v wasm-opt >/dev/null; then wasm-opt -Oz -o web/pkg/necro_wasm_bg.wasm web/pkg/necro_wasm_bg.wasm; fi
if command -v node >/dev/null; then node tools/docs/build.mjs && node tools/web/examples.mjs; fi
# OpenBIOS for the debugger's "Boot with OpenBIOS" (built by tools/bios/build-openbios.sh)
if [ -f build/bios/openbios.bin ]; then
    mkdir -p web/bios
    cp build/bios/openbios.bin build/bios/openbios.sym build/bios/LICENSE web/bios/
fi

ls -l web/pkg
