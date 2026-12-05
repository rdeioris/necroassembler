// A small stand-in for the browser's DOM, so the genesis and dos tests can open every tool under
// node and fire its event handlers: it catches the UI code's runtime errors (a misspelt name, a
// handler reading something that is not there) without a browser. It is not a layout engine.

class Node {}
class El extends Node {
  constructor(tag) {
    super();
    this.tagName = String(tag).toUpperCase();
    this.children = []; this.attrs = {}; this.listeners = {}; this.style = {}; this.dataset = {};
    this.className = ""; this._text = ""; this.value = ""; this.checked = false; this.files = [];
    this.width = 300; this.height = 150; this.parentNode = null;
    const self = this;
    this.classList = {
      set: new Set(),
      add(...c) { c.forEach((x) => this.set.add(x)); }, remove(...c) { c.forEach((x) => this.set.delete(x)); },
      toggle(c, on) { if (on ?? !this.set.has(c)) this.set.add(c); else this.set.delete(c); }, contains(c) { return this.set.has(c); },
    };
    void self;
  }
  append(...cs) { for (const c of cs) { const n = c instanceof Node ? c : new Text(String(c)); n.parentNode = this; this.children.push(n); } }
  appendChild(c) { this.append(c); return c; }
  prepend(...cs) { this.append(...cs); }
  replaceChildren(...cs) { this.children = []; this.append(...cs); }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((c) => c !== this); }
  get firstChild() { return this.children[0] || null; }
  get lastChild() { return this.children[this.children.length - 1] || null; }
  set textContent(v) { this.children = []; this._text = String(v); }
  get textContent() { return this._text + this.children.map((c) => c.textContent).join(""); }
  set innerHTML(v) { this.children = []; this._text = String(v); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return this.attrs[k] ?? null; }
  removeAttribute(k) { delete this.attrs[k]; }
  addEventListener(t, f) { (this.listeners[t] ||= []).push(f); }
  removeEventListener(t, f) { this.listeners[t] = (this.listeners[t] || []).filter((g) => g !== f); }
  dispatch(type, extra = {}) {
    const e = { type, target: this, currentTarget: this, button: 0, buttons: 1, clientX: 1, clientY: 1, key: "a", shiftKey: false, ctrlKey: false, deltaY: 1, preventDefault() {}, stopPropagation() {}, dataTransfer: { files: [] }, ...extra };
    for (const f of this.listeners[type] || []) f(e);
  }
  click() { this.dispatch("click"); }
  focus() {} blur() {} scrollIntoView() {}
  querySelector() { return null; }
  querySelectorAll() { return []; }
  closest() { return null; }
  contains() { return false; }
  getBoundingClientRect() { return { left: 0, top: 0, width: this.width || 1, height: this.height || 1, right: 1, bottom: 1 }; }
  getContext() { return ctx2d(this); }
  get isConnected() { return true; }
  get offsetWidth() { return 100; }
  get clientWidth() { return 100; }
}
class Text extends Node {
  constructor(t) { super(); this.data = t; }
  get textContent() { return this.data; }
}
// properties h() sets directly (it checks `k in el`)
for (const k of ["checked", "multiple", "disabled", "selected", "min", "max", "step", "type", "title", "href", "download", "accept", "tabIndex", "colspan"]) {
  if (!(k in El.prototype)) Object.defineProperty(El.prototype, k, { get() { return this["_" + k]; }, set(v) { this["_" + k] = v; }, configurable: true });
}

function ctx2d(canvas) {
  const base = {
    canvas,
    getImageData: (x, y, w, hh) => new globalThis.ImageData(Math.max(1, w), Math.max(1, hh)),
    createImageData: (w, hh) => new globalThis.ImageData(w, hh),
    measureText: (t) => ({ width: String(t).length * 7 }),
    createLinearGradient: () => ({ addColorStop() {} }),
  };
  return new Proxy(base, {
    get(t, p) { if (p in t) return t[p]; return () => {}; },
    set(t, p, v) { t[p] = v; return true; },
  });
}

const SAVED = ["Node", "document", "window", "requestAnimationFrame", "cancelAnimationFrame", "getComputedStyle", "localStorage", "AudioContext", "navigator", "Blob"];

function install() {
  const saved = {};
  for (const k of SAVED) saved[k] = Object.getOwnPropertyDescriptor(globalThis, k);
  saved.createObjectURL = globalThis.URL.createObjectURL;
  saved.revokeObjectURL = globalThis.URL.revokeObjectURL;
  globalThis.Node = Node;
  globalThis.document = {
    createElement: (t) => new El(t),
    createTextNode: (t) => new Text(String(t)),
    createElementNS: (ns, t) => new El(t),
    body: new El("body"),
    activeElement: null,
    addEventListener() {}, removeEventListener() {},
  };
  globalThis.window = globalThis.window || { addEventListener() {}, removeEventListener() {}, devicePixelRatio: 1 };
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  globalThis.getComputedStyle = () => ({ getPropertyValue: () => "" });
  const store = new Map();
  globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
  const node = { connect: (x) => x || node, disconnect() {}, start() {}, stop() {}, gain: { value: 1 }, buffer: null, loop: false, onended: null };
  globalThis.AudioContext = class {
    constructor() { this.state = "running"; this.destination = node; this.sampleRate = 48000; this.currentTime = 0; }
    resume() {}
    createBuffer(ch, len, rate) { const d = new Float32Array(len); return { length: len, sampleRate: rate, numberOfChannels: 1, getChannelData: () => d }; }
    createBufferSource() { return { ...node }; }
    createGain() { return { ...node, gain: { value: 1 } }; }
  };
  if (!globalThis.navigator || !globalThis.navigator.clipboard) {
    try { Object.defineProperty(globalThis, "navigator", { value: { clipboard: { writeText: async () => {} } }, configurable: true, writable: true }); } catch (e) { /* read-only */ }
  }
  globalThis.URL.createObjectURL = () => "blob:stub";
  globalThis.URL.revokeObjectURL = () => {};
  globalThis.Blob = globalThis.Blob || class { constructor() {} };
  return saved;
}

/** Puts the real globals back, so the stub cannot change how later tests run. */
function uninstall(saved) {
  for (const k of SAVED) {
    if (saved[k]) Object.defineProperty(globalThis, k, saved[k]);
    else delete globalThis[k];
  }
  globalThis.URL.createObjectURL = saved.createObjectURL;
  globalThis.URL.revokeObjectURL = saved.revokeObjectURL;
}

function walk(el, f) { f(el); for (const c of el.children || []) if (c instanceof El) walk(c, f); }

/**
 * Opens each tool into a stub root, then fires every click, mousedown, input and change handler
 * once (twice for the first pass of tabs, as their bodies are swapped in by clicks). Throws with
 * the tool's id and the error if anything fails.
 */
export async function openAll(target, tools) {
  const saved = install();
  try { return await openEach(target, tools); } finally {
    await new Promise((r) => setTimeout(r, 50));     // let the tools' zero-delay timers run first
    uninstall(saved);
  }
}

async function openEach(target, tools) {
  const inserted = [];
  for (const tool of tools) {
    const ctx = {
      target, cpu: target, console: target, syntax: null,
      insert: (t) => inserted.push(t), selection: () => "", replaceSelection: () => {}, source: () => "",
      files: {}, addFile(n, d) { this.files[n] = d; }, removeFile(n) { delete this.files[n]; },
      assemble: () => ({ ok: true, bytes: new Uint8Array(0), symbols: {}, listing: [], warnings: [] }),
      lastResult: () => null, toast: () => {}, close: () => {},
    };
    const root = new El("div");
    let cleanup;
    try {
      cleanup = tool.open(ctx, root);
      for (let pass = 0; pass < 2; pass++) {
        const all = [];
        walk(root, (el) => all.push(el));
        for (const el of all) {
          if (el.tagName === "INPUT" && el.attrs.type === "file") continue;
          for (const type of ["click", "mousedown", "input", "change"]) {
            if (el.listeners[type]) el.dispatch(type);
          }
        }
      }
      if (typeof cleanup === "function") cleanup();
    } catch (e) {
      throw new Error(`${tool.id}: ${e.stack || e}`);
    }
  }
  return inserted;
}
