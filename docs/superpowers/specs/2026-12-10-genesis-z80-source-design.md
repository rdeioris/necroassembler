# Mega Drive — Z80 code in its own source file

Date: 2026-12-10. Companion to the Z80 and sound design (`2026-12-10-genesis-z80-sound-design.md`),
which runs the Z80 but leaves Z80 code written in a Mega Drive source "for later milestones with
their own specs". This is that spec.

## Goal

A Mega Drive program's Z80 code today is hand-assembled bytes inside the 68000 source
(`examples/genesis/z80.s`), with the mnemonics in comments. The debugger can show the Z80's
disassembly but can't map its PC to a source line, and neither the playground nor VS Code can set a
breakpoint on Z80 source.

After this milestone the Z80 code lives in a source file of its own, written in necroassembler's
Z80 syntax. The 68000 source pulls it in where its bytes go, and each file can use the other's
labels and constants. The playground shows each source file in its own Source window. While
debugging, the Z80's line is tinted in its file and the 68000's in the main file. A breakpoint set
on a line of the Z80 file stops when the Z80 runs it. VS Code does the same, with the Z80 as a
second thread.

In:

- The `.z80 "file"` directive for the `genesis` target, its listing entries and their CPU.
- One Source window per source file in the playground, and a **New source file** command.
- The debugger's Z80 line tint, gutter breakpoints and F9 in the Z80 file, and cycle counts for
  Z80 lines.
- The Z80 as a second DAP thread in VS Code, with breakpoints in Z80 files.
- `examples/genesis/z80.s` rewritten to use it, assembling to the same bytes.

Out:

- Z80 code inline in the 68000 file (a `.z80` … `.m68k` switch like the SNES's `.spc700` …
  `.p816`). The file form is what this milestone offers; the inline switch can follow if wanted.
- Z80 code copied anywhere other than the Z80's address $0000.
- The same directive for other machines with a second CPU (the SNES keeps `.spc700`).

## The directive

```
z80_code:   .z80 "sound.s"      ; the Z80 program, assembled for its address $0000
z80_end:
```

- `.z80 "file"` reads `file` and assembles it with the Z80 back end and the Z80's syntax (the
  syntax of `-t z80` and `examples/sms`), as if inside `.logical $0000` … `.endlogical`. The bytes
  go into the output at the current position, so `z80_code` and `z80_end` are the 68000 addresses
  the program copies them from. After the file the 68000 back end and its syntax resume.
- The file is found as `.include` finds one: next to the including file first, then in the
  `.incdir` directories. In the playground, in the project's files.
- **One symbol table.** Labels and constants defined in either file are visible in both. A label
  in the Z80 file has its Z80 address, so the 68000 reaches it at `$A00000+label`. Local labels stay
  local to the file they are in.
- Inside the Z80 file, `.include` includes more Z80 source. A `.z80` inside it is an error ("'.z80'
  inside Z80 code").
- **Size.** Code past $2000 is an error naming the size: "the Z80 code is N bytes; the Z80's RAM
  holds 8192".
- `.z80` is a directive of the 68000 back end on the `genesis` target only. Elsewhere it is an
  unknown directive, as now.
- Errors in the Z80 file point at that file's lines, with the `.z80` line as where it was included
  from, as for an `.include`.

**How it is built.** The preprocessor's `.include` path already reads a file, gives it a file id
and tokenizes it. `.z80` takes the same path with the Z80's dialect. The statements it produces are
bracketed by two internal statements that switch the context's CPU to the Z80 and open a logical
block at $0000, then close the block and switch back. `Ctx` gains the current CPU (today
`ctx.cpu` is fixed for the whole run), and `asm.rs` dispatches each instruction to it.

## The listing

- `ListingEntry` gains `cpu: Option<&'static str>`: `Some("z80")` for statements assembled by the
  Z80 back end, `None` for the target's main CPU. Its `address` is the Z80 address.
- The WASM listing's objects gain `"cpu":"z80"` on those entries. `necro --listing file` marks the Z80
  lines' address column with `z80:`.
- Nothing else changes for listings without Z80 code.

## The playground

- **One Source window per file.** `main.s` is the editor it is today. Every text file in the
  project's files (`files` holding a string) gets a Source window of its own, titled with its name,
  with the same editor (line numbers, highlighting for its CPU, tint, gutter). Editing one
  reassembles, as editing `main.s` does. The windows are listed in the Windows menu and kept in the
  saved layouts by file name.
- **New source file** (Tools menu): asks for a name, adds an empty text file and opens its window.
  Removing the file from the file list closes its window.
- **Examples** can bring text sources: the manifest's `files` entry already maps names to paths.
  A path ending in `.s` is loaded as text, not bytes, and its window opens.
- **Highlighting** follows the file's CPU: a file that a `.z80` includes is highlighted as Z80
  code, from the listing's `cpu`.
- **Cycle counts.** The listing's cycle column uses the Z80's documented counts for Z80 entries.
  The `genesis` target's entry in `cycles.json` gains the Z80.

### While debugging

These rely on the Z80 and sound design's Z80, its `z80pc:ADDR` breakpoints and its `z80step`:

- The Z80's current instruction is tinted in its file's window (a distinct tint from the 68000's),
  found from the listing's Z80 entries. The 68000's stays in `main.s`.
- A click in the gutter of a Z80 line, or F9 on it, sets or clears `z80pc:ADDR` for the line's
  first address. The breakpoint list shows it with its file and line.
- When a Z80 breakpoint stops the machine, the Z80 file's window comes to the front with the line
  in view.
- The mapping assumes the Z80 runs the code where it was assembled, at $0000. A program that copies
  it elsewhere gets no tint, not a wrong one: the tint shows only when the bytes at the Z80's PC
  match the listing's.

## VS Code

- The adapter has two threads: **68000** (thread 1, as now) and **Z80** (thread 2). Each has its
  own stack frame (its PC mapped to its file and line) and its own registers scope.
- A breakpoint set in a file the listing marks as Z80 becomes `z80pc:ADDR`. A stop reports the
  thread whose breakpoint or step caused it.
- Step on the Z80 thread runs `z80step`. Step over and step out on the Z80 thread use the
  description's step form with `call` as `^(call|rst)` and the return address from the Z80's stack.
- The Machine panel is unchanged.

## The example

`examples/genesis/z80.s` becomes two files: `z80.s` (the 68000 program) and `z80_sound.s` (the Z80
program, today's hand-assembled bytes written as instructions). The two-file version must assemble
to exactly the bytes the one-file version does today. That is the example's main test. The
examples manifest lists `z80_sound.s` among its files, so the playground opens both windows.

## Testing

1. **Assembler.** Unit tests in `crates/necroassembler`:
   - a `.z80` file's bytes at the right ROM offset, its labels at Z80 addresses, a 68000
     expression using one (`$A00000+status`), and the Z80 file using a 68000 constant;
   - the listing's `cpu` and addresses;
   - the errors: missing file, nested `.z80`, past 8 KB, `.z80` on a target other than `genesis`;
   - an error inside the Z80 file reported at its own line with the include chain.
2. **The example.** `z80.s` with `z80_sound.s` assembles to the same bytes as the committed
   one-file version (the test keeps the old bytes' hash), and the examples' frame hashes don't
   change.
3. **Web.** `tools/web/tests`: a text file in `files` opens a Source window; the listing's Z80
   entries map lines to addresses for that file; the Z80 tint and gutter breakpoints in a session
   (once the Z80 runs); New source file; layouts restore the window.
4. **VS Code.** `tools/editors/test-debug.mjs`: the two threads, a breakpoint in the Z80 file
   stopping on thread 2 at the right line, stepping the Z80.
5. **CLI.** `necro -t genesis --listing file` shows the `z80:` lines.

Done means `cargo test --workspace`, `node tools/web/run_tests.mjs`, the VS Code tests and the
examples' checks pass.

## Order

1. The directive and the listing, with the example rewritten (needs nothing else).
2. The playground's Source windows and New source file (needs nothing else).
3. The debugger's tint and breakpoints, and the VS Code threads: after the Z80 and sound design's
   Z80 runs on the Mega Drive with its `z80pc` breakpoints.

## Documentation

- `docs/reference/genesis.md`: writing the Z80 program in its own file, with the example.
- The README's assembler and playground paragraphs: `.z80 "file"` and the Source windows.
- `tools/docs/data/platform/genesis.json`: the directive.
