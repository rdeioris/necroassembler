// Every kind of window the playground can open, by kind (see web/desk/desktop.js). The Windows
// menu lists them in this order.

import editor from "./editor.js";
import output from "./output.js";
import registers from "./registers.js";
import memory from "./memory.js";
import stop from "./stop.js";
import find from "./find.js";
import timeline from "./timeline.js";
import pad from "./pad.js";
import psxGpu from "./psx-gpu.js";
import psxGte from "./psx-gte.js";
import psxSpu from "./psx-spu.js";
import mdVdp from "./md-vdp.js";
import amigaChipset from "./amiga-chipset.js";
import amigaPaula from "./amiga-paula.js";
import tool from "./tool.js";
import reference from "./reference.js";

export const PANELS = Object.fromEntries(
  [editor, output, registers, memory, stop, find, timeline, pad, psxGpu, psxGte, psxSpu, mdVdp, amigaChipset, amigaPaula, tool, reference].map((p) => [p.kind, p]),
);
