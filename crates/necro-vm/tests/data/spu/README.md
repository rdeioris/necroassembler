# SPU hardware log

`psx.log` is the log of `spu/memory-transfer` from [ps1-tests](https://github.com/JaCzekanski/ps1-tests) by Jakub Czekański, at
commit `f727802fead11f1daa7549285548392ef87749cb`, under the MIT licence in `LICENSE`: the test's results on a real console.
`crates/necro-vm/tests/spu_hardware.rs` rewrites its 7 cases for necro-vm (the test program is not
run) and requires them all to pass. Regenerate with `python tools/vm/import-spu-tests.py`.
