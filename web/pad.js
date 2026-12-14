// Port 1's digital pad in the debugger: the keyboard, a gamepad and the on-screen buttons all
// press it. The buttons are a mask, 1 = pressed, in the machine's own order: one table per
// machine gives its buttons, keys, gamepad mapping and on-screen layout, and every function takes
// the machine (`kind`, "psx" when left out) last.

export const PADS = {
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
};

/** The bit of switch `label` of a machine's console switches (`PADS[kind].switches`). */
export const switchBit = (label, kind) => PADS[kind]?.switches?.list.find(([l]) => l === label)?.[1] ?? 0;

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

export function padHtml(kind = "psx") {
  return PADS[kind].layout.map(([b, label, key]) =>
    `<button type="button" data-button="${b}" title="${b} (key ${key})">${label}</button>`).join("");
}

// Lights the buttons `mask` holds.
export function drawPad(el, mask, kind = "psx") {
  for (const btn of el.querySelectorAll("button[data-button]")) {
    btn.classList.toggle("held", (mask & bit(btn.dataset.button, kind)) !== 0);
  }
}

// Tracks the keys and on-screen buttons held; `held()` adds the gamepads'.
export function padInput(kind = "psx") {
  const keymap = PADS[kind]?.keys ?? {}; // a machine without a pad (the Apple II) takes no key
  let keys = 0, mouse = 0;
  return {
    /** Whether the key `code` is one of the pad's. */
    has: (code) => code in keymap,
    key(code, down) {
      const b = keymap[code];
      if (!b) return false;
      keys = down ? keys | bit(b, kind) : keys & ~bit(b, kind);
      return true;
    },
    mouse(name, down) {
      mouse = down ? mouse | bit(name, kind) : mouse & ~bit(name, kind);
    },
    release() {
      keys = 0;
      mouse = 0;
    },
    held(gamepads = []) {
      let m = keys | mouse;
      for (const gp of gamepads) m |= gamepadButtons(gp, kind);
      return m;
    },
  };
}
