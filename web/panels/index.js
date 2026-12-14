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
import mdZ80 from "./md-z80.js";
import mdSound from "./md-sound.js";
import nesPpu from "./nes-ppu.js";
import nesApu from "./nes-apu.js";
import a26Tia from "./a26-tia.js";
import a26Audio from "./a26-audio.js";
import apple2Video from "./apple2-video.js";
import apple2Speaker from "./apple2-speaker.js";
import keyboard from "./keyboard.js";
import c64Vic from "./c64-vic.js";
import c64Sid from "./c64-sid.js";
import c64Cia from "./c64-cia.js";
import tool from "./tool.js";
import reference from "./reference.js";

export const PANELS = Object.fromEntries(
  [editor, output, registers, memory, stop, find, timeline, pad, psxGpu, psxGte, psxSpu, mdVdp, mdZ80, mdSound, nesPpu, nesApu, a26Tia, a26Audio, apple2Video, apple2Speaker, keyboard, c64Vic, c64Sid, c64Cia, tool, reference].map((p) => [p.kind, p]),
);
