// web/pad.js: port 1's pad from the keyboard, gamepads and the on-screen buttons.
import { test, assertEqual } from "../harness.mjs";
import { bit, gamepadButtons, heldNames, padHtml, padInput } from "../../../web/pad.js";

const gp = (pressed, axes = [0, 0]) => ({
  buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i), value: pressed.includes(i) ? 1 : 0 })),
  axes,
});

test("pad: buttons are the pad's bits, 1 = pressed", () => {
  assertEqual(bit("Select"), 1, "Select is bit 0");
  assertEqual(bit("Start"), 8, "Start is bit 3");
  assertEqual(bit("Square"), 0x8000, "Square is bit 15");
  assertEqual(heldNames(bit("Left") | bit("Cross")), "Left Cross", "names");
  assertEqual(heldNames(0), "none", "nothing held");
});

test("pad: keys press and release their buttons, others are left alone", () => {
  const p = padInput();
  assertEqual(p.key("KeyZ", true), true, "Z is Cross");
  p.key("ArrowLeft", true);
  assertEqual(p.held(), bit("Cross") | bit("Left"), "both held");
  p.key("KeyZ", false);
  assertEqual(p.held(), bit("Left"), "Cross let go");
  assertEqual(p.key("KeyP", true), false, "not a pad key");
  p.mouse("Start", true);
  assertEqual(p.held(), bit("Left") | bit("Start"), "the on-screen pad adds to the keys");
  p.release();
  assertEqual(p.held(), 0, "released all");
});

test("pad: a standard gamepad maps to the pad, its stick works as the d-pad", () => {
  assertEqual(gamepadButtons(gp([0, 9])), bit("Cross") | bit("Start"), "A/Cross and Start");
  assertEqual(gamepadButtons(gp([12, 15])), bit("Up") | bit("Right"), "d-pad");
  assertEqual(gamepadButtons(gp([], [-0.9, 0.8])), bit("Left") | bit("Down"), "stick");
  assertEqual(gamepadButtons(gp([], [0.3, -0.2])), 0, "a small tilt does nothing");
  assertEqual(gamepadButtons(gp([10, 11])), 0, "no L3 or R3 on a digital pad");
  const p = padInput();
  p.key("KeyX", true);
  assertEqual(p.held([gp([3])]), bit("Circle") | bit("Triangle"), "keys and gamepads together");
});

test("pad: the on-screen pad has a button for each of the digital pad's 14", () => {
  const n = (padHtml().match(/data-button=/g) || []).length;
  assertEqual(n, 14, "buttons");
  assertEqual(padHtml().includes('data-button="Cross" title="Cross (key Z)"'), true, "Cross says its key");
});

test("pad: the Mega Drive's 3-button pad has its own buttons and keys", () => {
  assertEqual(bit("Up", "genesis"), 1, "Up is bit 0");
  assertEqual(bit("Start", "genesis"), 0x80, "Start is bit 7");
  const p = padInput("genesis");
  assertEqual(p.key("KeyZ", true), true, "Z is A");
  assertEqual(p.held(), bit("A", "genesis"), "A held");
  assertEqual((padHtml("genesis").match(/data-button=/g) || []).length, 8, "8 buttons");
  assertEqual(gamepadButtons(gp([0, 9]), "genesis"), bit("A", "genesis") | bit("Start", "genesis"), "gamepad A and Start");
});

test("pad: the Amiga's joystick has its own bits and keys", () => {
  assertEqual(bit("Up", "amiga"), 1, "Up is bit 0");
  assertEqual(bit("Fire", "amiga"), 16, "Fire is bit 4");
  assertEqual(heldNames(5, "amiga"), "Up Left", "names");
  const p = padInput("amiga");
  p.key("ArrowRight", true);
  p.key("KeyZ", true);
  assertEqual(p.held(), 8 | 16, "Right and Fire");
  assertEqual(gamepadButtons(gp([0]), "amiga"), bit("Fire", "amiga"), "a gamepad's button 0 is Fire");
  assertEqual((padHtml("amiga").match(/data-button=/g) || []).length, 5, "five on-screen buttons");
});
