// DOM helpers shared by the tools. Everything takes and returns plain elements.

/** h("div", { class: "x", onclick }, child, "text", [more]) */
export function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className = v;
    else if (k === "style" && typeof v === "object") Object.assign(el.style, v);
    else if (k in el && typeof v !== "string") el[k] = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat(Infinity)) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

/** A labelled row: label on the left, controls on the right. */
export function field(label, ...controls) {
  return h("label", { class: "t-field" }, h("span", {}, label), ...controls);
}

/** A row of controls. */
export function row(...children) { return h("div", { class: "t-row" }, ...children); }

/** A titled group of controls. */
export function section(title, ...children) {
  return h("fieldset", { class: "t-section" }, h("legend", {}, title), ...children);
}

export function button(text, onclick, primary = false) {
  return h("button", { class: primary ? "primary" : "", onclick, type: "button" }, text);
}

/** A <select>. options: [value] or [[value, label]]. */
export function select(options, value, onchange) {
  const el = h("select", { onchange: () => onchange && onchange(el.value) });
  for (const o of options) {
    const [v, l] = Array.isArray(o) ? o : [o, o];
    el.append(h("option", { value: String(v) }, l));
  }
  if (value !== undefined) el.value = String(value);
  return el;
}

/** A number input. */
export function number(value, { min, max, step = 1, oninput } = {}) {
  const el = h("input", { type: "number", value: String(value), min, max, step, class: "t-num" });
  el.addEventListener("input", () => oninput && oninput(Number(el.value)));
  return el;
}

/** A slider with its value shown next to it. */
export function slider(value, { min = 0, max = 100, step = 1, oninput, format = (v) => v } = {}) {
  const out = h("span", { class: "t-val" }, format(value));
  const el = h("input", { type: "range", value: String(value), min, max, step });
  el.addEventListener("input", () => { out.textContent = format(Number(el.value)); oninput && oninput(Number(el.value)); });
  const wrap = h("span", { class: "t-slider" }, el, out);
  wrap.input = el;
  wrap.set = (v) => { el.value = String(v); out.textContent = format(Number(v)); };
  return wrap;
}

export function checkbox(checked, onchange, text = "") {
  const el = h("input", { type: "checkbox", checked });
  el.addEventListener("change", () => onchange && onchange(el.checked));
  return text ? h("label", { class: "t-check" }, el, text) : el;
}

export function text(value, oninput, attrs = {}) {
  const el = h("input", { type: "text", value, ...attrs });
  el.addEventListener("input", () => oninput && oninput(el.value));
  return el;
}

/** A button that opens a file picker; onfile(File). */
export function fileButton(label, accept, onfile, multiple = false) {
  const input = h("input", { type: "file", accept, multiple, style: { display: "none" } });
  input.addEventListener("change", () => {
    for (const f of input.files) onfile(f);
    input.value = "";
  });
  const b = button(label, () => input.click());
  return h("span", {}, b, input);
}

/** Lets files be dropped on an element; onfile(File). */
export function dropTarget(el, onfile) {
  el.addEventListener("dragover", (e) => { e.preventDefault(); el.classList.add("t-drop"); });
  el.addEventListener("dragleave", () => el.classList.remove("t-drop"));
  el.addEventListener("drop", (e) => {
    e.preventDefault();
    el.classList.remove("t-drop");
    for (const f of e.dataTransfer.files) onfile(f);
  });
  return el;
}

/**
 * A canvas drawn at `scale` with crisp pixels. Returns the canvas with .ctx and
 * .put(imageData) / .setSize(w, h, scale).
 */
export function pixelCanvas(w, h_, scale = 2) {
  const c = h("canvas", { class: "t-pixels" });
  c.ctx = c.getContext("2d");
  c.setSize = (w2, h2, s = scale) => {
    c.width = w2; c.height = h2; scale = s;
    c.style.width = `${w2 * s}px`; c.style.height = `${h2 * s}px`;
  };
  c.put = (img) => { if (c.width !== img.width || c.height !== img.height) c.setSize(img.width, img.height); c.ctx.putImageData(img, 0, 0); };
  /** The pixel under a mouse event. */
  c.pixelAt = (e) => {
    const r = c.getBoundingClientRect();
    return [Math.floor((e.clientX - r.left) * c.width / r.width), Math.floor((e.clientY - r.top) * c.height / r.height)];
  };
  c.setSize(w, h_, scale);
  return c;
}

/** RGBA ImageData from palette indices and an [[r,g,b]] palette. */
export function indexedToImageData(indices, w, h_, palette, transparent = -1) {
  const img = new ImageData(w, h_);
  for (let i = 0; i < w * h_; i++) {
    const c = palette[indices[i]] || [255, 0, 255];
    img.data[i * 4] = c[0]; img.data[i * 4 + 1] = c[1]; img.data[i * 4 + 2] = c[2];
    img.data[i * 4 + 3] = indices[i] === transparent ? 0 : 255;
  }
  return img;
}

/**
 * A read-only code box with Insert / Copy buttons. getText is called when they are pressed.
 * files: () => [[name, data]], project files the code needs (for its .incbin lines), added on Insert.
 */
export function codeOutput(ctx, getText, { file = null, files = null } = {}) {
  const pre = h("pre", { class: "t-code" });
  const refresh = () => {
    const t = getText();
    pre.textContent = t.length > 20000 ? t.slice(0, 20000) + "\n… (" + (t.length - 20000) + " more characters)" : t;
  };
  const bar = row(
    button("Insert at cursor", () => {
      const fs = files ? files() || [] : [];
      for (const [name, data] of fs) ctx.files.set(name, data);
      if (fs.length) ctx.addFile(fs[0][0], fs[0][1]);
      ctx.insert(getText());
      ctx.toast(fs.length ? `Inserted, with ${fs.map((f) => f[0]).join(", ")}` : "Inserted into the source");
    }, true),
    button("Copy", () => { navigator.clipboard.writeText(getText()); ctx.toast("Copied"); }),
    file ? button(`Save as ${file()}`, () => { ctx.addFile(file(), getText()); ctx.toast(`Saved ${file()} in the project`); }) : null,
  );
  const wrap = h("div", { class: "t-output" }, bar, pre);
  wrap.refresh = refresh;
  refresh();
  return wrap;
}

/** Downloads bytes or text as a file. */
export function download(name, data) {
  const a = h("a", { href: URL.createObjectURL(new Blob([data])), download: name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

/** File -> ArrayBuffer, Uint8Array or text. */
export const readBytes = async (file) => new Uint8Array(await file.arrayBuffer());
export const readText = (file) => file.text();

/** A tab strip: tabs = [[name, element]]. */
export function tabs(list) {
  const head = h("div", { class: "t-tabs" });
  const body = h("div", { class: "t-tabbody" });
  const show = (i) => {
    [...head.children].forEach((b, j) => b.classList.toggle("on", i === j));
    body.replaceChildren(list[i][1]);
  };
  list.forEach(([name], i) => head.append(h("button", { type: "button", onclick: () => show(i) }, name)));
  show(0);
  return h("div", { class: "t-tabwrap" }, head, body);
}

/** Two columns: controls on the left, a preview on the right. */
export function split(left, right) {
  return h("div", { class: "t-split" }, h("div", { class: "t-left" }, left), h("div", { class: "t-right" }, right));
}

/** A colour swatch grid. colors: [[r,g,b]]. onpick(i, event). */
export function swatches(colors, { selected = -1, onpick, size = 18, columns = 16 } = {}) {
  const el = h("div", { class: "t-swatches", style: { gridTemplateColumns: `repeat(${columns}, ${size}px)` } });
  const draw = (cols, sel) => {
    el.replaceChildren(...cols.map((c, i) => h("div", {
      class: "t-swatch" + (i === sel ? " on" : ""),
      title: `${i}: rgb(${c.join(",")})`,
      style: { background: `rgb(${c[0]},${c[1]},${c[2]})`, width: `${size}px`, height: `${size}px` },
      onmousedown: (e) => { e.preventDefault(); onpick && onpick(i, e); },
      oncontextmenu: (e) => e.preventDefault(),
    })));
  };
  el.update = (cols = colors, sel = selected) => { colors = cols; selected = sel; draw(cols, sel); };
  el.update();
  return el;
}

/** Colour as #rrggbb. */
export const cssColor = ([r, g, b]) => "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("");
