# Playground tools

The playground's **Tools** menu lists tools for the selected target; each opens in a tab of its own,
which can float, and several can be open at once: asset converters, editors and sound designers for
each console, plus tools for any target. Every tool ends in assembler source (tables in the target's
syntax, `.incbin` of a project file, constants) that it inserts into the editor, so nothing is
hidden: what a tool makes is code you can read and change.

## Layout

| File | What it is |
|---|---|
| `core.js` | `register()` and the registry, `syntax(target)` (how each dialect writes data), `packWords`, `labelFrom`. No DOM. |
| `ui.js` | DOM helpers: `h()`, `field`, `row`, `section`, `select`, `number`, `slider`, `checkbox`, `text`, `fileButton`, `dropTarget`, `pixelCanvas`, `swatches`, `tabs`, `split`, `codeOutput`, `download`. |
| `image.js` | `loadImage(file)`, `quantize`, `medianCut`, `remap` (with dithering), `scaleImage`, `fitImage`, `COLOR_FORMATS` (bgr555, gen9, amiga12, sms6, gg12, vga18, rgb565, rgb5a3, rgb888), `NES_PALETTE`, `GB_SHADES`. No DOM except `loadImage`. |
| `tiles.js` | `TILE_FORMATS` (nes2, gb2, snes2/4/8, mode7, sms4, gen4, gba4/8, sat4/8), `cutTiles`, `joinTiles`, `dedupe` (with flips), `encodeTiles`, `decodeTiles`. No DOM. |
| `audio.js` | `play(samples, rate)`, `stop`, `decodeFile`, `parseWav`, `makeWav`, `resample`, `normalize`, `noteFreq`, `noteName`, `noteLabel`, `Lfsr`, `pulse`, `steppedTriangle`, `mix`, `adsr`, `render`. Rendering works under node. |
| `editor.js` | `TileEditor`: a tile, tileset and map editor with sub-palettes and flips; `emptyMap`. |
| `tracker.js` | `Tracker`: a pattern editor with piano-key entry and Play; `emptySong`, `walkSong`. |
| `index.js` | the list of tool modules the page loads. |
| `common.js`, `nes.js`, `gameboy.js`, … | the tools, one module per console (`common.js` for any target). |

## Writing a tool

```js
import { register, syntax } from "./core.js";
import { h, field, number, codeOutput, split } from "./ui.js";

register({
  id: "nes-notes",                     // unique
  name: "Note table",                  // menu entry
  group: "NES sound",                  // menu heading
  description: "APU timer periods for each note",
  targets: ["nes"],                    // or "*" for every target
  open(ctx, root) {                    // build the UI into root
    const st = { a4: 440 };
    const out = codeOutput(ctx, () => source(ctx.target, st));   // Insert / Copy buttons
    root.append(split(field("A4 (Hz)", number(440, { oninput: (v) => { st.a4 = v; out.refresh(); } })), out));
    return () => {};                   // optional cleanup when the tab closes
  },
});

// Keep the generator a plain exported function, so the tests can check what it emits.
export function source(target, st) { const s = syntax(target); return s.words("notes", [...]); }
```

`ctx` gives a tool:

| | |
|---|---|
| `ctx.target`, `ctx.cpu`, `ctx.console` | the selected target, its CPU and console |
| `ctx.syntax` | `syntax(ctx.target)` |
| `ctx.insert(text)` | inserts lines at the cursor and reassembles (with a Ghoul program it only says to use Copy: the text is assembly) |
| `ctx.selection()`, `ctx.replaceSelection(text)`, `ctx.source()` | the editor's text (`source()` is the generated assembly for a Ghoul program) |
| `ctx.files`, `ctx.addFile(name, data)`, `ctx.removeFile(name)` | project files (string or `Uint8Array`), passed to the assembler for `.incbin` and `.include`, kept in the browser's storage |
| `ctx.assemble()`, `ctx.lastResult()` | `{ ok, bytes, symbols, listing: [{ file, line, address, offset, length }], warnings }` or `{ ok: false, diagnostics }` |
| `ctx.toast(msg)`, `ctx.close()` | |

## Emitting source

Use `syntax(target)`: `s.bytes(label, values, opts)`, `s.words`, `s.longs`, `s.table`,
`s.constant(name, value)`, `s.comment(text)`, `s.label(name)`, `s.incbin(label, file)`,
`s.line(instruction)`, `s.hex(n, digits)`. They pick each dialect's directives (`.db`, `dc.w`,
`.hword`, `.half`, `.short`, `db`…), its hex notation and its comment character, and the
tests check that the result assembles on every target. When a tool writes instructions (a
player routine, register setup), write them in the target CPU's syntax as the examples in
`examples/` do.

Large binary data (bitplanes, samples) goes better as a project file: `ctx.addFile(name, bytes)`
then insert `s.incbin(label, name)`. Use `packWords(values, size, s.bigEndian)` for words.

## Testing

Tools' generators are plain functions, tested under node against the same WASM assembler the page
uses: `tools/web/tests/<console>.test.mjs`, run with

```
sh tools/build-web.sh                 # once, to build web/pkg
node tools/web/run_tests.mjs [filter]
```

`tools/web/harness.mjs` has `test`, `check(target, source, files)` (assembles or throws with the
diagnostics), `assemble`, `assertEqual`, `assert` and `contains`.
