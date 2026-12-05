// A minimal stand-in DOM for opening the Game Boy / Master System tools under node: enough
// for ui.js, editor.js and tracker.js to build their elements, and for a test to click
// buttons, change selects and inputs, and paint on canvases. Not a test file itself.

class Node_ {
  constructor() { this.parentElement = null; this.childNodes = []; }
}
class Text_ extends Node_ {
  constructor(t) { super(); this.nodeType = 3; this.data = String(t); }
  get textContent() { return this.data; } set textContent(v) { this.data = String(v); }
}
const ctx2d = () => new Proxy({}, { get: (o, k) => (k in o ? o[k] : typeof k === "string" && /^[a-z]/.test(k) ? () => ({ data: new Uint8ClampedArray(4) }) : undefined), set: (o, k, v) => { o[k] = v; return true; } });

class El extends Node_ {
  constructor(tag) {
    super();
    this.nodeType = 1; this.tagName = tag.toUpperCase(); this.attrs = {}; this.listeners = {};
    this.style = {}; this.dataset = {}; this.className = ""; this.value = ""; this.checked = false; this.files = [];
    this.width = 300; this.height = 150; this.disabled = false;
    const self = this;
    this.classList = {
      add: (...c) => { const s = new Set(self.className.split(" ").filter(Boolean)); c.forEach((x) => s.add(x)); self.className = [...s].join(" "); },
      remove: (...c) => { self.className = self.className.split(" ").filter((x) => x && !c.includes(x)).join(" "); },
      toggle: (c, on) => { const has = self.classList.contains(c); if (on === undefined ? !has : on) self.classList.add(c); else self.classList.remove(c); },
      contains: (c) => self.className.split(" ").includes(c),
    };
    if (this.tagName === "CANVAS") this._ctx = ctx2d();
  }
  get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
  get options() { return this.children.filter((c) => c.tagName === "OPTION"); }
  append(...nodes) {
    for (let n of nodes) {
      if (!(n instanceof Node_)) n = new Text_(n);
      if (n.parentElement) n.parentElement.childNodes = n.parentElement.childNodes.filter((c) => c !== n);
      n.parentElement = this; this.childNodes.push(n);
      if (this.tagName === "SELECT" && n.tagName === "OPTION" && this.childNodes.length === 1) this.value = n.attrs.value ?? "";
    }
  }
  appendChild(n) { this.append(n); return n; }
  replaceChildren(...nodes) { for (const c of this.childNodes) c.parentElement = null; this.childNodes = []; this.append(...nodes); }
  get textContent() { return this.childNodes.map((c) => c.textContent).join(""); }
  set textContent(v) { this.replaceChildren(String(v)); }
  setAttribute(k, v) { this.attrs[k] = String(v); if (k === "value") this.value = String(v); if (k === "checked") this.checked = true; if (k === "class") this.className = String(v); }
  getAttribute(k) { return this.attrs[k] ?? null; }
  addEventListener(t, fn, capture) { (this.listeners[t] ||= []).push(fn); }
  removeEventListener(t, fn) { this.listeners[t] = (this.listeners[t] || []).filter((f) => f !== fn); }
  dispatch(type, ev = {}) {
    const e = { type, target: this, button: 0, buttons: 1, clientX: 5, clientY: 5, key: "", preventDefault() {}, stopPropagation() {}, ...ev };
    for (const f of this.listeners[type] || []) f(e);
  }
  click() { this.dispatch("click"); }
  focus() { globalThis.document.activeElement = this; }
  getContext() { return this._ctx; }
  getBoundingClientRect() { return { left: 0, top: 0, width: Math.max(1, this.width), height: Math.max(1, this.height) }; }
  querySelector() { return null; }
  querySelectorAll() { return []; }
  closest(sel) { let n = this; while (n) { if (sel === "[data-row]" && n.attrs && n.attrs["data-row"] !== undefined) { n.dataset = { row: n.attrs["data-row"], ch: n.attrs["data-ch"], col: n.attrs["data-col"] }; return n; } n = n.parentElement; } return null; }
  scrollIntoView() {}
  /** Every element below this one. */
  all() { const out = []; const walk = (n) => { for (const c of n.children) { out.push(c); walk(c); } }; walk(this); return out; }
}

const winListeners = {};
export function installFakeDom() {
  globalThis.Node = Node_;
  globalThis.document = { createElement: (t) => new El(t), createTextNode: (t) => new Text_(t), activeElement: null, body: new El("body") };
  globalThis.window = { addEventListener: (t, f) => { (winListeners[t] ||= []).push(f); }, removeEventListener() {} };
  if (!globalThis.navigator || !globalThis.navigator.clipboard) {
    try { Object.defineProperty(globalThis.navigator || (globalThis.navigator = {}), "clipboard", { value: { writeText() {} }, configurable: true }); } catch (e) { /* read-only */ }
  }
  globalThis.AudioContext = class {
    constructor() { this.state = "running"; this.destination = {}; }
    resume() {}
    createBuffer(ch, n, rate) { const d = new Float32Array(n); return { getChannelData: () => d, length: n, sampleRate: rate }; }
    createBufferSource() { return { connect: (x) => x, start() {}, stop() {}, buffer: null, loop: false }; }
    createGain() { const g = { gain: { value: 1 }, connect: (x) => x }; return g; }
  };
}

export const mouseUp = () => (winListeners.mouseup || []).forEach((f) => f({}));

/** A ctx for open(): collects inserted text and added files. */
export function fakeCtx(target) {
  const c = { target, inserted: [], files: {}, toasts: [] };
  Object.assign(c, {
    insert: (t) => c.inserted.push(t), toast: (m) => c.toasts.push(m),
    addFile: (n, d) => { c.files[n] = d; }, removeFile: (n) => { delete c.files[n]; },
    selection: () => "", replaceSelection() {}, source: () => "", assemble: () => ({ ok: true }), lastResult: () => null, close() {},
  });
  return c;
}

const attached = (el, root) => { for (let n = el; n; n = n.parentElement) if (n === root) return true; return false; };

/**
 * Pokes every control under root: clicks buttons (but not file pickers or the Insert button),
 * cycles selects through their options, nudges number inputs, paints on canvases.
 * skip(el): controls to leave alone.
 */
export function poke(root, { rounds = 1, skip = () => false } = {}) {
  for (let r = 0; r < rounds; r++) {
    for (const el of root.all()) {
      if (skip(el) || !attached(el, root)) continue;   // a real user cannot click detached elements
      const label = el.textContent;
      if (el.tagName === "BUTTON" && !/Insert|Choose|Load|…/.test(label)) el.click();
      else if (el.tagName === "SELECT") {
        for (const o of el.options) { el.value = o.attrs.value; el.dispatch("change"); }
        el.value = el.options[0]?.attrs.value ?? ""; el.dispatch("change");
      } else if (el.tagName === "INPUT" && el.attrs.type === "number") {
        const v = Number(el.value) || 0; el.value = String(v + 1); el.dispatch("input"); el.value = String(v); el.dispatch("input");
      } else if (el.tagName === "INPUT" && el.attrs.type === "checkbox") {
        el.checked = !el.checked; el.dispatch("change"); el.checked = !el.checked; el.dispatch("change");
      } else if (el.tagName === "INPUT" && el.attrs.type === "range") {
        el.dispatch("input");
      } else if (el.tagName === "CANVAS") {
        el.dispatch("mousedown", { clientX: el.width / 3, clientY: el.height / 3 });
        el.dispatch("mousemove", { clientX: el.width / 2, clientY: el.height / 2 });
        el.dispatch("mousedown", { button: 2, buttons: 2 });
        mouseUp();
      } else if (el.attrs && el.attrs.tabindex === "0") {
        // the tracker grid: type a few notes
        for (const key of ["z", "x", "ArrowRight", "5", "ArrowDown", "1", "Delete", "q"]) el.dispatch("keydown", { key });
      }
    }
  }
}

/** Clicks the Insert buttons and returns what they inserted. */
export function insertAll(root, ctx) {
  ctx.inserted = [];
  for (const el of root.all()) if (el.tagName === "BUTTON" && /Insert/.test(el.textContent)) el.click();
  return ctx.inserted;
}

/** Runs fn with the fake DOM installed, then removes it again (other tests run without one). */
export async function withFakeDom(fn) {
  const saved = {};
  for (const k of ["Node", "document", "window", "AudioContext"]) saved[k] = Object.getOwnPropertyDescriptor(globalThis, k);
  installFakeDom();
  try { return await fn(); } finally {
    for (const [k, d] of Object.entries(saved)) { if (d) Object.defineProperty(globalThis, k, d); else delete globalThis[k]; }
  }
}

/** Opens a tool, pokes every tab, and returns what Insert produces. */
export function exercise(tool, target, rounds = 2) {
  const ctx = fakeCtx(target);
  const root = globalThis.document.createElement("div");
  tool.open(ctx, root);
  const isTab = (el) => el.parentElement && el.parentElement.classList.contains("t-tabs");
  const tabButtons = root.all().filter(isTab);
  for (let r = 0; r < rounds; r++) {
    if (!tabButtons.length) poke(root, { skip: isTab });
    for (const b of tabButtons) { b.click(); poke(root, { skip: isTab }); }
  }
  if (tabButtons.length) tabButtons[tabButtons.length - 1].click();
  return { ctx, root, inserted: insertAll(root, ctx) };
}
