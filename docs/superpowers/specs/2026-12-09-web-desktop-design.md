# A desktop for the web playground — design

**Date:** 2026-12-09
**Status:** approved in conversation

## Goal

Turn the playground (`web/`) from one fixed page into a desktop: every panel and tool lives in a
window that can be moved, resized, minimized, rolled up and detached into its own browser window.
Today's page puts the editor and output side by side, docks the debugger's panels under them and
opens the tools and the Reference in a full-screen overlay, one at a time. After this, any of them
can be open together, arranged as the user likes, and remembered.

## Decisions

- **Everything is a window**: the editor and the output too. The page itself is only a menu bar,
  a desktop and a taskbar.
- **Some kinds can be opened more than once**: tools, Reference pages and Memory. The editor,
  output, registers, GPU/VDP, GTE/SPU, pad, the stop banner and the timeline are one each, since
  they show the one program and the one machine; opening one that is open brings it to the front.
- **Free windows with snapping**: windows float, and snap to the desktop's edges and to other
  windows' edges. A **Tile** command and a **Reset layout** command. One saved layout for editing
  and one for debugging each machine (PlayStation, Mega Drive).
- **A window manager of our own, in plain JS.** `web/` has no dependencies and no build step: it is
  ES modules served as they are. A library (Dockview, WinBox) would be the first npm dependency and
  a bundling step, and a docking library is not the free desktop chosen above. One iframe per
  window was rejected: every panel would have to reach the machine through messages.

## Architecture

```
index.html            the menu bar, the desktop, the taskbar, styles; boots the shell
desk/                 the window manager (new)
  geometry.js         snapping, clamping, fractions, z-order, the saved format: no DOM
  window.js           a window's frame: title bar, drag, resize, roll-up, minimize, detach, close
  desktop.js          the windows, the taskbar, layouts, Tile, Reset, small screens
  detach.js           popups: moving a window out and back, styles, forwarded keys
panels/               one module per panel (new): editor, output, reference, tool,
                      registers, memory, stop, timeline, find, psx-gpu, psx-cop, psx-pad,
                      md-vdp, md-pad
debugger.js           the machine session: running, stepping, breakpoints, events (no DOM)
gpu-view.js, spu-view.js, pad.js, timeline-view.js, psx-view.js, md-view.js
                      kept as the drawing code the panels and the VS Code panel share
tools/                unchanged; each tool already mounts into a root it is given
```

### Panels

Every panel is a module with one shape:

```js
export default {
  kind: "memory",            // unique; also the key in saved layouts
  title: "Memory",
  multi: true,               // may be opened more than once
  modes: ["psx", "md"],      // where it appears in the Windows menu ("edit" for the editor's)
  mount(root, ctx) {         // build into root
    return { unmount() {}, resized(w, h) {}, state() { return {} } };
  },
};
```

- A panel finds its elements inside `root` (`root.querySelector`), never with
  `document.getElementById`, and takes its window from `root.ownerDocument.defaultView`, never
  the global `window`: it may be moved into a popup.
- `ctx` gives it the shared state: the editor and the last assembly (as tools have today:
  `ctx.source()`, `ctx.insert()`, `ctx.lastResult()`, …), the machine session when debugging
  (`ctx.machine`), an event bus (`ctx.on("refresh" | "stop" | "assembled" | "close", fn)`), and
  `ctx.open(kind, state)` to open another window (the listing's addresses open Memory there).
- `state()` returns what a panel wants back when its layout is restored (Memory's address, a tool's
  id, a Reference page). `mount` receives it as `ctx.state`.
- A tool window is the `tool` panel with `{ id }` as its state: it calls the tool's existing
  `open(ctx, root)` and its cleanup on close. `ctx.close()` closes the window.
- Today's `debugger.js` (46 lookups by id), `psx-view.js` and `md-view.js` are split along these
  lines. `debugger.js` keeps the session itself (running in chunks, stepping, breakpoints, search,
  the event list) as plain functions with no DOM, which the panels drive through `ctx.machine`.

### Windows

- A title bar with the title, and roll-up, minimize, detach and close buttons. Double-clicking the
  title bar rolls the window up to its title bar, and again rolls it down.
- Dragging the title bar moves it; dragging an edge or a corner resizes it. Pointer events with
  pointer capture, so a drag survives leaving the window.
- While dragging or resizing, an edge within 8 px of a desktop edge or of another window's edge
  snaps to it.
- A window can't be dragged entirely off the desktop: at least its title bar stays reachable.
- Clicking a window brings it to the front.
- A `ResizeObserver` (from the window's own document) calls the panel's `resized` once per frame
  at most, so canvases redraw at their new size.
- Minimized windows are listed in the taskbar only; clicking one restores it. The taskbar lists
  every open window, so clicking one also brings a hidden one forward.

### Layouts

- A layout is the list of open windows: their kind, state, position and size as fractions of the
  desktop, rolled up or minimized, and z-order. Fractions survive a change of screen size.
- Saved in `localStorage` under `necro.layout.<mode>`, where mode is `edit`, `psx` or `md`, after
  every change (debounced). A version number in the saved format; a layout that doesn't parse or
  has an unknown version is dropped for the default.
- Starting the debugger saves the editing layout and switches to the machine's; closing it
  switches back. The editor and output stay open across the switch: they are the same windows.
- **Reset layout** restores the mode's default. The defaults look like today's page: the editor on
  the left and the output on the right when editing; when debugging, the editor above the panels,
  as today's debugger strip, and the timeline across the bottom.
- **Tile** arranges the open, not minimized windows in a grid filling the desktop.
- Panels whose kind no longer exists (a removed tool) are skipped when a layout is restored.

### Detaching

- The detach button opens a popup with `window.open` at the window's size, copies the page's
  `<style>` and stylesheets into it, and moves the window's content root into it with
  `adoptNode`. The panel is not remounted; it keeps its state. In the page, the window is replaced
  by an entry in the taskbar marked as detached; clicking it focuses the popup.
- Keys pressed in a popup are forwarded to the page's shortcut handler (F5, the arrows, Escape),
  so stepping works from a detached GPU window.
- When the popup is closed (`pagehide`), the content moves back and the window returns where it
  was. Closing the page closes its popups.
- Browsers only open popups from a click, so detached windows can't come back by themselves after
  a reload. A layout remembers which windows were detached; they reopen docked, and the taskbar
  offers **Reopen detached**, which opens them all from that click.
- If a popup is blocked, the window stays docked and a toast says so.
- **Checked first:** that a canvas keeps its 2D context and its listeners through `adoptNode`, and
  that a `ResizeObserver` and `requestAnimationFrame` from the popup's own window work. If any of
  this fails, detaching unmounts the panel and mounts it again in the popup, with its `state()`:
  every panel can rebuild from the machine.

### Small screens

Below 800 px of width the desktop shows one window at a time, maximized, and the taskbar switches
between them. Dragging, resizing, snapping and detaching are off there; layouts are not saved.

### The VS Code Machine panel

`editors/vscode/panel/machine.js` keeps its tabs, but mounts the same panel modules as the
playground for the GPU, SPU, pad and timeline, with a `ctx` built on its relay. The build copies
the panel modules into `editors/vscode/lib/views/` as it copies the views today.

## Order of work

Each step leaves the playground working.

1. **Geometry** (`desk/geometry.js`): snapping, clamping, fractions, Tile, z-order, reading and
   writing the saved format. Node tests.
2. **The shell and windows**: the menu bar, the taskbar, the window frame; the editor and output
   become the first two panels. The current header and side-by-side layout go.
3. **Tools and the Reference** open as windows, several at once. The overlay goes.
4. **The debugger in panels**: the session without DOM in `debugger.js`; the registers, memory,
   stop, find and timeline panels; then the PlayStation's GPU, GTE/SPU and pad.
5. **The Mega Drive's panels**: VDP and pad.
6. **Layouts per mode**: switching when the debugger opens and closes, Tile, Reset layout.
7. **Detaching**: the `adoptNode` check first, then popups, styles, forwarded keys, docking back,
   Reopen detached.
8. **Small screens.**
9. **The VS Code Machine panel** mounts the shared panel modules.
10. **README and CHANGELOG.**

## Testing

- `desk/geometry.js` and the saved format: unit tests under `tools/web/tests`, with the current
  web tests.
- Each panel: a test that mounts it into a fake DOM (as `gbsms_fakedom.mjs` does for tools),
  checks it builds, unmounts and returns its state, and a test that no file under `panels/` or
  `desk/` uses the global `document.getElementById` or the global `window`.
- The debugger session in `debugger.js`: its existing tests keep passing, against the module with
  no DOM.
- The VS Code panel's 18 tests and the debug adapter's tests keep passing.
- By hand, in the browser, at each step: drag, snap, resize, roll-up, minimize, restore; a debugger
  session on `examples/psx` and on a Mega Drive example; detach the GPU window, step from its keys,
  close it and see it dock back; reload and Reopen detached; a narrow window.

## Out of scope

- Tiling or docking windows into splits.
- Windows shared between two browser tabs of the playground.
- Changing what any panel or tool shows.
