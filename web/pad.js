// Port 1's digital pad in the debugger: the keyboard, a gamepad and the on-screen buttons all
// press it. The buttons are a 16-bit mask, 1 = pressed, in the pad's own order.

export const BUTTONS = ["Select", "L3", "R3", "Start", "Up", "Right", "Down", "Left",
  "L2", "R2", "L1", "R1", "Triangle", "Circle", "Cross", "Square"];
export const bit = (name) => 1 << BUTTONS.indexOf(name);

// KeyboardEvent.code -> button
export const KEYS = {
  ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
  KeyZ: "Cross", KeyX: "Circle", KeyA: "Square", KeyS: "Triangle",
  KeyQ: "L1", KeyW: "R1", KeyE: "L2", KeyR: "R2",
  Enter: "Start", Backspace: "Select",
};

// the standard gamepad mapping's buttons, in order -> the pad's
const GAMEPAD = ["Cross", "Circle", "Square", "Triangle", "L1", "R1", "L2", "R2",
  "Select", "Start", "L3", "R3", "Up", "Down", "Left", "Right"];

// The buttons a gamepad holds; its left stick works as the d-pad too.
export function gamepadButtons(gp) {
  if (!gp) return 0;
  let m = 0;
  gp.buttons.forEach((b, i) => {
    if (GAMEPAD[i] && (b.pressed || b.value > 0.5)) m |= bit(GAMEPAD[i]);
  });
  const [x = 0, y = 0] = gp.axes;
  if (x < -0.5) m |= bit("Left");
  if (x > 0.5) m |= bit("Right");
  if (y < -0.5) m |= bit("Up");
  if (y > 0.5) m |= bit("Down");
  return m & ~(bit("L3") | bit("R3")); // a digital pad has neither
}

export function heldNames(mask) {
  return BUTTONS.filter((_, i) => mask & (1 << i)).join(" ") || "none";
}

// the on-screen pad: [button, label, key], left to right
const LAYOUT = [["L2", "L2", "E"], ["L1", "L1", "Q"], ["Up", "↑", "↑"], ["Left", "←", "←"],
  ["Down", "↓", "↓"], ["Right", "→", "→"], ["Select", "SEL", "⌫"], ["Start", "START", "⏎"],
  ["Triangle", "△", "S"], ["Square", "□", "A"], ["Circle", "○", "X"], ["Cross", "✕", "Z"],
  ["R1", "R1", "W"], ["R2", "R2", "R"]];

export function padHtml() {
  return LAYOUT.map(([b, label, key]) =>
    `<button type="button" data-button="${b}" title="${b} (key ${key})">${label}</button>`).join("");
}

// Lights the buttons `mask` holds.
export function drawPad(el, mask) {
  for (const btn of el.querySelectorAll("button[data-button]")) {
    btn.classList.toggle("held", (mask & bit(btn.dataset.button)) !== 0);
  }
}

// Tracks the keys and on-screen buttons held; `held()` adds the gamepads'.
export function padInput() {
  let keys = 0, mouse = 0;
  return {
    key(code, down) {
      const b = KEYS[code];
      if (!b) return false;
      keys = down ? keys | bit(b) : keys & ~bit(b);
      return true;
    },
    mouse(name, down) {
      mouse = down ? mouse | bit(name) : mouse & ~bit(name);
    },
    release() {
      keys = 0;
      mouse = 0;
    },
    held(gamepads = []) {
      let m = keys | mouse;
      for (const gp of gamepads) m |= gamepadButtons(gp);
      return m;
    },
  };
}
