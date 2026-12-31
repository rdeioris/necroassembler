// Every kind of window the playground can open, by kind (see web/desk/desktop.js). The Windows
// menu lists them in this order.

import editor from "./editor.js";
import output from "./output.js";
import assembly from "./assembly.js";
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
import mdZ80 from "./z80.js";
import mdSound from "./md-sound.js";
import smsVdp from "./sms-vdp.js";
import smsSound from "./sms-sound.js";
import { z80Window } from "./z80.js";
import { SMS } from "../sms-view.js";
import neogeoLspc from "./neogeo-lspc.js";
import neogeoSound from "./neogeo-sound.js";
import neogeoSystem from "./neogeo-system.js";
import { NEOGEO } from "../neogeo-view.js";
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

/** The Master System's Z80 window: its Z80 at `cpu`, `pc:` and `step` breakpoints. */
const smsZ80 = z80Window({ ...SMS.z80View, breakMenu: SMS.breakMenu });
/** The Neo Geo's: its Z80 at `z80`, `z80pc:` and `z80step` breakpoints. */
const neogeoZ80 = z80Window({ ...NEOGEO.z80View, breakMenu: NEOGEO.breakMenu });

export const PANELS = Object.fromEntries(
  [editor, output, assembly, registers, memory, stop, find, timeline, pad, psxGpu, psxGte, psxSpu, mdVdp, mdZ80, mdSound, amigaChipset, amigaPaula, smsVdp, smsZ80, smsSound, neogeoLspc, neogeoZ80, neogeoSound, neogeoSystem, nesPpu, nesApu, a26Tia, a26Audio, apple2Video, apple2Speaker, keyboard, c64Vic, c64Sid, c64Cia, tool, reference].map((p) => [p.kind, p]),
);
