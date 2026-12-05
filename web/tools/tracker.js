// A small pattern editor shared by the consoles' music tools.
//
//   const tr = new Tracker(root, {
//     channels: ["Pulse 1", "Pulse 2", "Triangle", "Noise"],
//     instruments: ["lead", "bass"],          // names; the tool keeps their settings
//     rows: 32, speed: 6,                      // speed: frames a row (60 frames a second)
//     render: (song) => ({ samples, rate }),   // for Play
//     onchange: (song) => ...,
//     noteRange: [24, 96],                     // MIDI notes the chip can play
//   });
//
// song = { rows, speed, channels: [[{ note, inst, vol }] x rows] }
// note: null (empty), -1 (note off) or a MIDI note; inst: index; vol: null or 0..15.

import { h, button, row, number, select } from "./ui.js";
import { play, stop, noteName } from "./audio.js";

const KEYS = "zsxdcvgbhnjmq2w3er5t6y7ui9o0p";   // two octaves of piano keys

export function emptySong(channels, rows = 32, speed = 6) {
  return { rows, speed, channels: Array.from({ length: channels }, () => Array.from({ length: rows }, () => ({ note: null, inst: 0, vol: null }))) };
}

export class Tracker {
  constructor(root, opts) {
    this.opts = { rows: 32, speed: 6, noteRange: [0, 127], instruments: ["instrument 0"], ...opts };
    this.song = opts.song || emptySong(this.opts.channels.length, this.opts.rows, this.opts.speed);
    this.cur = { row: 0, ch: 0, col: 0 };   // col: 0 note, 1 volume
    this.octave = 4;
    this.inst = 0;
    this.build(root);
    this.redraw();
  }

  changed() { this.redraw(); this.opts.onchange && this.opts.onchange(this.song); }

  build(root) {
    this.grid = h("div", { class: "t-tracker", tabindex: "0" });
    this.grid.addEventListener("keydown", (e) => this.key(e));
    this.grid.addEventListener("mousedown", (e) => {
      const td = e.target.closest("[data-row]");
      if (td) { this.cur = { row: +td.dataset.row, ch: +td.dataset.ch, col: +td.dataset.col }; this.redraw(); }
      this.grid.focus();
    });
    this.instSel = select(this.opts.instruments.map((n, i) => [i, `${i}: ${n}`]), 0, (v) => { this.inst = Number(v); });
    const bar = row(
      button("▶ Play", () => this.play(), true),
      button("■ Stop", () => stop()),
      h("span", { class: "t-dim" }, "rows"), number(this.song.rows, { min: 1, max: 256, oninput: (v) => this.resize(v) }),
      h("span", { class: "t-dim" }, "frames a row"), number(this.song.speed, { min: 1, max: 31, oninput: (v) => { this.song.speed = v; this.changed(); } }),
      h("span", { class: "t-dim" }, "octave"), number(this.octave, { min: 0, max: 8, oninput: (v) => { this.octave = v; } }),
      h("span", { class: "t-dim" }, "instrument"), this.instSel,
    );
    const help = h("div", { class: "t-dim" }, "Click a cell, then type: Z S X D C V… and Q 2 W 3 E… are the piano keys, 1 is note off, Delete clears, 0-9 A-F in the volume column, arrows move.");
    root.append(h("div", {}, bar, help, h("div", { class: "t-scroll", style: { maxHeight: "50vh" } }, this.grid)));
  }

  setInstruments(names) {
    this.opts.instruments = names;
    this.instSel.replaceChildren(...names.map((n, i) => h("option", { value: String(i) }, `${i}: ${n}`)));
    this.inst = Math.min(this.inst, names.length - 1);
    this.instSel.value = String(this.inst);
  }

  resize(rows) {
    rows = Math.max(1, Math.min(256, rows | 0));
    for (const ch of this.song.channels) {
      while (ch.length < rows) ch.push({ note: null, inst: 0, vol: null });
      ch.length = rows;
    }
    this.song.rows = rows;
    this.cur.row = Math.min(this.cur.row, rows - 1);
    this.changed();
  }

  key(e) {
    const c = this.cur, cell = this.song.channels[c.ch][c.row];
    const move = (dr, dc) => {
      c.row = (c.row + dr + this.song.rows) % this.song.rows;
      if (dc) {
        const pos = c.ch * 2 + c.col + dc, n = this.song.channels.length * 2;
        const p = (pos + n) % n;
        c.ch = Math.floor(p / 2); c.col = p % 2;
      }
    };
    const k = e.key.toLowerCase();
    if (k === "arrowup") move(-1, 0);
    else if (k === "arrowdown") move(1, 0);
    else if (k === "arrowleft") move(0, -1);
    else if (k === "arrowright") move(0, 1);
    else if (k === "pageup") move(-8, 0);
    else if (k === "pagedown") move(8, 0);
    else if (k === "delete" || k === "backspace") { if (c.col === 0) { cell.note = null; } else cell.vol = null; move(1, 0); this.changed(); }
    else if (c.col === 0 && k === "1") { cell.note = -1; move(1, 0); this.changed(); }
    else if (c.col === 0 && KEYS.includes(k) && k.length === 1) {
      const n = (this.octave + 1) * 12 + KEYS.indexOf(k);
      const [lo, hi] = this.opts.noteRange;
      if (n >= lo && n <= hi) { cell.note = n; cell.inst = this.inst; move(1, 0); this.changed(); }
    } else if (c.col === 1 && /^[0-9a-f]$/.test(k)) { cell.vol = parseInt(k, 16); move(1, 0); this.changed(); }
    else return;
    e.preventDefault();
    this.redraw();
  }

  play() {
    if (!this.opts.render) return;
    const { samples, rate } = this.opts.render(this.song);
    play(samples, rate, { loop: true });
  }

  redraw() {
    const s = this.song, c = this.cur;
    const head = h("tr", {}, h("th", {}, ""), ...this.opts.channels.map((n) => h("th", { colspan: "2" }, n)));
    const rows = [];
    for (let r = 0; r < s.rows; r++) {
      const tds = [h("td", { class: "t-rownum" + (r % 8 === 0 ? " bar" : "") }, r.toString(16).toUpperCase().padStart(2, "0"))];
      s.channels.forEach((ch, ci) => {
        const cell = ch[r];
        const note = cell.note === null ? "···" : cell.note === -1 ? "OFF" : noteName(cell.note);
        const inst = cell.note !== null && cell.note >= 0 ? cell.inst.toString(16).toUpperCase() : "·";
        const vol = cell.vol === null ? "·" : cell.vol.toString(16).toUpperCase();
        const on = (col) => (r === c.row && ci === c.ch && col === c.col ? " cur" : "");
        tds.push(h("td", { class: "t-note" + on(0), "data-row": r, "data-ch": ci, "data-col": 0 }, `${note} ${inst}`));
        tds.push(h("td", { class: "t-vol" + on(1), "data-row": r, "data-ch": ci, "data-col": 1 }, vol));
      });
      rows.push(h("tr", { class: r === c.row ? "on" : "" }, ...tds));
    }
    this.grid.replaceChildren(h("table", {}, h("thead", {}, head), h("tbody", {}, ...rows)));
    const cur = this.grid.querySelector(".cur");
    if (cur && document.activeElement === this.grid) cur.scrollIntoView({ block: "nearest" });
  }
}

/**
 * Walks a song frame by frame: calls onFrame(frame, events) where events lists, for each
 * channel, the cell that starts on this frame (or null). Returns the number of frames.
 */
export function walkSong(song, onFrame) {
  let frame = 0;
  for (let r = 0; r < song.rows; r++) {
    for (let t = 0; t < song.speed; t++) {
      onFrame(frame++, song.channels.map((ch) => (t === 0 ? ch[r] : null)), r, t);
    }
  }
  return frame;
}

/** The song as JSON for saving, and back. */
export const songToJson = (song, extra = {}) => JSON.stringify({ ...extra, song }, null, 1);
