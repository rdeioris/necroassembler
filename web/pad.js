// Port 1's digital pad in the debugger (on the Amiga, the joystick in port 2): the keyboard, a
// gamepad and the on-screen buttons all press it. The buttons are a mask, 1 = pressed, in the
// machine's own order: one table per machine gives its buttons, keys, gamepad mapping and on-screen
// layout, and every function takes the machine (`kind`, "psx" when left out) last. A machine whose
// buttons reach it on another input port than 0, or on more than one (the Amiga's joystick on port
// 1; the Master System's pad on port 0, Pause and Reset on port 2), says so in its table's `ports`;
// one with a second pad (`pad2`) has it on the keyboard's second mapping and the second gamepad,
// pad 1 then taking the first gamepad only.

// the Master System's pad 2, on port 1: the same six buttons as pad 1
const SMS_PAD2 = {
  port: 1, mask: 0x3F,
  keys: { KeyI: "Up", KeyK: "Down", KeyJ: "Left", KeyL: "Right", KeyN: "1", KeyM: "2" },
  layout: [["Up", "↑", "I"], ["Left", "←", "J"], ["Down", "↓", "K"], ["Right", "→", "L"], ["1", "1", "N"], ["2", "2", "M"]],
};

// the Neo Geo's pads: 10 bits, as crates/necro-vm/src/neogeo/io.rs takes them on ports 0 and 1
const NEOGEO_PAD = {
  buttons: ["Up", "Down", "Left", "Right", "A", "B", "C", "D", "Start", "Select"],
  keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
    KeyZ: "A", KeyX: "B", KeyC: "C", KeyV: "D", Enter: "Start", Backspace: "Select" },
  gamepad: ["A", "B", "C", "D", null, null, null, null, "Select", "Start", null, null, "Up", "Down", "Left", "Right"],
  never: [],
  layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
    ["A", "A", "Z"], ["B", "B", "X"], ["C", "C", "C"], ["D", "D", "V"], ["Select", "SELECT", "⌫"], ["Start", "START", "Enter"]],
  pad2: {
    port: 1, mask: 0x3FF,
    keys: { KeyI: "Up", KeyK: "Down", KeyJ: "Left", KeyL: "Right", KeyN: "A", KeyM: "B", Comma: "C", Period: "D", KeyP: "Start", KeyO: "Select" },
    layout: [["Up", "↑", "I"], ["Left", "←", "J"], ["Down", "↓", "K"], ["Right", "→", "L"],
      ["A", "A", "N"], ["B", "B", "M"], ["C", "C", ","], ["D", "D", "."], ["Select", "SELECT", "O"], ["Start", "START", "P"]],
  },
};

export const PADS = {
  neogeo: NEOGEO_PAD,
  // on the MVS, the cabinet's coins and buttons too: port 2's 6 bits, pressed only while held
  neogeomvs: {
    ...NEOGEO_PAD,
    switches: {
      port: 2,
      list: [["Coin 1", 1, true], ["Coin 2", 2, true], ["Coin 3", 4, true], ["Coin 4", 8, true], ["Service", 16, true], ["Test", 32, true]],
    },
  },
  // the PlayStation's digital pad: 16 bits in the order the pad sends them
  psx: {
    buttons: ["Select", "L3", "R3", "Start", "Up", "Right", "Down", "Left",
      "L2", "R2", "L1", "R1", "Triangle", "Circle", "Cross", "Square"],
    // KeyboardEvent.code -> button
    keys: {
      ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "Cross", KeyX: "Circle", KeyA: "Square", KeyS: "Triangle",
      KeyQ: "L1", KeyW: "R1", KeyE: "L2", KeyR: "R2",
      Enter: "Start", Backspace: "Select",
    },
    // the standard gamepad mapping's buttons, in order -> the pad's
    gamepad: ["Cross", "Circle", "Square", "Triangle", "L1", "R1", "L2", "R2",
      "Select", "Start", "L3", "R3", "Up", "Down", "Left", "Right"],
    never: ["L3", "R3"], // a digital pad has neither
    // the on-screen pad: [button, label, key], left to right
    layout: [["L2", "L2", "E"], ["L1", "L1", "Q"], ["Up", "↑", "↑"], ["Left", "←", "←"],
      ["Down", "↓", "↓"], ["Right", "→", "→"], ["Select", "SEL", "⌫"], ["Start", "START", "⏎"],
      ["Triangle", "△", "S"], ["Square", "□", "A"], ["Circle", "○", "X"], ["Cross", "✕", "Z"],
      ["R1", "R1", "W"], ["R2", "R2", "R"]],
  },
  // the Mega Drive's 3-button pad: 8 bits in the order of the machine's input word
  // (crates/necro-vm/src/genesis/io.rs)
  genesis: {
    buttons: ["Up", "Down", "Left", "Right", "B", "C", "A", "Start"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "A", KeyX: "B", KeyC: "C", Enter: "Start" },
    gamepad: ["A", "B", "C", null, null, null, null, null, null, "Start", null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
      ["A", "A", "Z"], ["B", "B", "X"], ["C", "C", "C"], ["Start", "Start", "Enter"]],
  },
  // the Amiga's joystick in port 2: 5 bits in the order of the machine's input mask
  // (crates/necro-vm/src/amiga/input.rs: UP 1, DOWN 2, LEFT 4, RIGHT 8, FIRE 16)
  amiga: {
    buttons: ["Up", "Down", "Left", "Right", "Fire"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", KeyZ: "Fire" },
    gamepad: ["Fire", null, null, null, null, null, null, null, null, null, null, null, "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"], ["Fire", "FIRE", "Z"]],
    // the joystick in port 2 is the machine's input port 1 (port 0 is the mouse)
    ports: [[1, 0x1F, 0]],
  },
  // the NES's standard controller: 8 bits in the order of the machine's input
  // (crates/necro-vm/src/nes/pad.rs), the order the pad shifts them out in
  nes: {
    buttons: ["A", "B", "Select", "Start", "Up", "Down", "Left", "Right"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "A", KeyX: "B", Enter: "Start", ShiftLeft: "Select", ShiftRight: "Select" },
    // the face buttons where the NES has them: B left of A
    gamepad: ["B", "A", null, null, null, null, null, null, "Select", "Start", null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
      ["Select", "SELECT", "Shift"], ["Start", "START", "Enter"], ["B", "B", "X"], ["A", "A", "Z"]],
  },
  // the Atari 2600's joystick 0: port 0's low 5 bits (crates/necro-vm/src/atari2600/input.rs);
  // the console's switches are port 1's, `switches` below
  atari2600: {
    buttons: ["Up", "Down", "Left", "Right", "Fire"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", Space: "Fire" },
    gamepad: ["Fire", "Fire", null, null, null, null, null, null, null, null, null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"], ["Fire", "FIRE", "Space"]],
    // [label, bit, momentary]: RESET and SELECT are held while pressed, the others stay
    switches: {
      port: 1,
      list: [["RESET", 1, true], ["SELECT", 2, true], ["B/W", 4, false], ["left A", 8, false], ["right A", 16, false]],
    },
  },
  // the C64's joystick in port 2: port 0's 5 bits (crates/necro-vm/src/c64/keyboard.rs); typed
  // keys go to the keyboard matrix instead (web/c64-view.js keyOf)
  c64: {
    buttons: ["Up", "Down", "Left", "Right", "Fire"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", ControlLeft: "Fire", ControlRight: "Fire" },
    gamepad: ["Fire", "Fire", null, null, null, null, null, null, null, null, null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"], ["Fire", "FIRE", "Ctrl"]],
  },
  // the first Master System's pad (bits 0-5 of port 0 as crates/necro-vm/src/sms/io.rs takes them)
  // and the console's Pause and Reset buttons (port 2's bits 0 and 1), as one mask
  sms: {
    buttons: ["Up", "Down", "Left", "Right", "1", "2", "Pause", "Reset"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "1", KeyX: "2", Enter: "Pause", Backspace: "Reset" },
    gamepad: ["1", "2", null, null, null, null, null, null, "Reset", "Pause", null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
      ["1", "1", "Z"], ["2", "2", "X"], ["Pause", "Pause", "Enter"], ["Reset", "Reset", "⌫"]],
    // [port, the mask's bits it takes, shifted down by]
    ports: [[0, 0x3F, 0], [2, 0xC0, 6]],
    pad2: SMS_PAD2,
  },
  // the Master System II: the same pads and Pause, no Reset button (port 2's bit 1 does nothing)
  sms2: {
    buttons: ["Up", "Down", "Left", "Right", "1", "2", "Pause"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "1", KeyX: "2", Enter: "Pause" },
    gamepad: ["1", "2", null, null, null, null, null, null, null, "Pause", null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
      ["1", "1", "Z"], ["2", "2", "X"], ["Pause", "Pause", "Enter"]],
    ports: [[0, 0x3F, 0], [2, 0x40, 6]],
    pad2: SMS_PAD2,
  },
  // the Game Gear: the same pad, Start for Pause (port 2's bit 0), no Reset and no second pad
  gg: {
    buttons: ["Up", "Down", "Left", "Right", "1", "2", "Start"],
    keys: { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
      KeyZ: "1", KeyX: "2", Enter: "Start" },
    gamepad: ["1", "2", null, null, null, null, null, null, null, "Start", null, null,
      "Up", "Down", "Left", "Right"],
    never: [],
    layout: [["Up", "↑", "↑"], ["Left", "←", "←"], ["Down", "↓", "↓"], ["Right", "→", "→"],
      ["1", "1", "Z"], ["2", "2", "X"], ["Start", "Start", "Enter"]],
    ports: [[0, 0x3F, 0], [2, 0x40, 6]],
  },
};

/** The bit of switch `label` of a machine's console switches (`PADS[kind].switches`). */
export const switchBit = (label, kind) => PADS[kind]?.switches?.list.find(([l]) => l === label)?.[1] ?? 0;

/** The table for a Master System or Game Gear model (Debugger's `model` option): only the first
 *  Master System has Reset. */
export const smsPadKind = (model) => (model === "gg" ? "gg" : model === "sms1" ? "sms" : "sms2");

/** What pad 1's mask `held` (and pad 2's `held2`, for a machine that has one) send to the
 *  machine: [[port, value]], one for each of its input ports (port 0 and the whole mask on a
 *  machine with one). */
export function portsOf(held, held2 = 0, kind = "psx") {
  const pad = PADS[kind];
  const out = (pad?.ports ?? [[0, 0xFFFFFFFF, 0]]).map(([port, mask, shift]) => [port, ((held & mask) >>> shift) >>> 0]);
  if (pad?.pad2) out.push([pad.pad2.port, held2 & pad.pad2.mask]);
  return out;
}

/** The mask of pad 1 (`which` 1) or pad 2 a machine's state holds: its `pad` (a number), or the
 *  Master System's `{ pads, pause, reset, start }`. */
export function heldOf(statePad, kind = "psx", which = 1) {
  if (typeof statePad !== "object" || statePad === null) return which === 1 ? Number(statePad) || 0 : 0;
  if (which === 2) return Number(statePad.pads?.[1]) || 0;
  let m = Number(statePad.pads?.[0]) || 0;
  if (kind === "gg") return m | (statePad.start ? bit("Start", kind) : 0);
  if (statePad.pause) m |= bit("Pause", kind);
  if (statePad.reset && PADS[kind].buttons.includes("Reset")) m |= bit("Reset", kind);
  return m;
}

/** The PlayStation's buttons and keys, as the module exported them before it knew other pads. */
export const BUTTONS = PADS.psx.buttons;
export const KEYS = PADS.psx.keys;

export const bit = (name, kind = "psx") => 1 << PADS[kind].buttons.indexOf(name);

// The buttons a gamepad holds; its left stick works as the d-pad too.
export function gamepadButtons(gp, kind = "psx") {
  const pad = PADS[kind];
  if (!gp || !pad) return 0; // a machine without a pad (the Apple II) takes none
  let m = 0;
  gp.buttons.forEach((b, i) => {
    if (pad.gamepad[i] && (b.pressed || b.value > 0.5)) m |= bit(pad.gamepad[i], kind);
  });
  const [x = 0, y = 0] = gp.axes;
  if (x < -0.5) m |= bit("Left", kind);
  if (x > 0.5) m |= bit("Right", kind);
  if (y < -0.5) m |= bit("Up", kind);
  if (y > 0.5) m |= bit("Down", kind);
  for (const n of pad.never) m &= ~bit(n, kind);
  return m;
}

export function heldNames(mask, kind = "psx") {
  return PADS[kind].buttons.filter((_, i) => mask & (1 << i)).join(" ") || "none";
}

/** The on-screen pad's buttons: pad 1's, or (`which` 2) the second pad's, for a machine with one. */
export function padHtml(kind = "psx", which = 1) {
  const layout = which === 2 ? PADS[kind].pad2?.layout ?? [] : PADS[kind].layout;
  return layout.map(([b, label, key]) =>
    `<button type="button" data-button="${b}" title="${b} (key ${key})">${label}</button>`).join("");
}

// Lights the buttons `mask` holds.
export function drawPad(el, mask, kind = "psx") {
  for (const btn of el.querySelectorAll("button[data-button]")) {
    btn.classList.toggle("held", (mask & bit(btn.dataset.button, kind)) !== 0);
  }
}

// Tracks the keys and on-screen buttons held; `held()` adds the gamepads'. With a second pad,
// `held2()` is its mask: its keys, its on-screen buttons and the second gamepad, while `held()`
// takes the first gamepad only.
export function padInput(kind = "psx") {
  const keymap = PADS[kind]?.keys ?? {}, pad2 = PADS[kind]?.pad2; // a machine without a pad (the Apple II) takes no key
  let keys = 0, mouse = 0, keys2 = 0, mouse2 = 0;
  const set = (m, b, down) => (down ? m | bit(b, kind) : m & ~bit(b, kind));
  return {
    kind,
    /** Whether the key `code` is one of the pad's (or pad 2's). */
    has: (code) => code in keymap || !!pad2?.keys[code],
    key(code, down) {
      const b = keymap[code];
      if (b) {
        keys = set(keys, b, down);
        return true;
      }
      const b2 = pad2?.keys[code];
      if (!b2) return false;
      keys2 = set(keys2, b2, down);
      return true;
    },
    mouse(name, down, which = 1) {
      if (which === 2) mouse2 = set(mouse2, name, down);
      else mouse = set(mouse, name, down);
    },
    release() {
      keys = 0;
      mouse = 0;
      keys2 = 0;
      mouse2 = 0;
    },
    held(gamepads = []) {
      let m = keys | mouse;
      for (const gp of pad2 ? gamepads.slice(0, 1) : gamepads) m |= gamepadButtons(gp, kind);
      return m;
    },
    held2(gamepads = []) {
      if (!pad2) return 0;
      return (keys2 | mouse2 | gamepadButtons(gamepads[1], kind)) & pad2.mask;
    },
  };
}
