# GTE hardware cases

`gte-test-all.bin` holds the 1150 cases of `gte/test-all/tests.c` from
[ps1-tests](https://github.com/JaCzekanski/ps1-tests) by Jakub Czekański, at commit `f727802fead11f1daa7549285548392ef87749cb`, under the MIT licence in
`LICENSE`. `tools/vm/import-gte-tests.py` made it (see its docstring for the format);
`crates/necro-vm/tests/gte_hardware.rs` runs it. The repository says its results are meant to be
checked against a real console; MAME cross-checks them through `tests/vm/psx/gte.s`.
