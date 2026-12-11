# The playground's docked areas, with floating tabs

The playground's desktop (2026-12-09-web-desktop) made every panel a free window. It works, but it
feels messy: a dozen overlapping windows with thin, dim title bars. This replaces the free windows
with four docked areas of tabs, and keeps floating for the moment a panel is wanted elsewhere
(design "C", chosen by the user).

## What stays

- Every panel module in `web/panels/` and its contract: `mount(root, ctx)` returns
  `{ unmount, resized, state, show }`; `ctx` is unchanged. Panels are not edited, except where a
  panel names the window it lives in.
- The bus (`web/desk/bus.js`), the session with no DOM, the per-mode layouts in localStorage
  (`necro.layout.<mode>`), detaching into a browser window (`web/desk/detach.js`), and the rule
  that `web/desk/` and `web/panels/` never use the global `document` or `window`.
- `createDesktop(...)`'s role and most of its API, so `web/app.js` changes little (see API).

## The areas

The desktop is four areas: **left**, **center**, **right** and **bottom**.

```
+--------+----------------+---------+
|        |                |         |
|  left  |     center     |  right  |
|        |                |         |
|        +----------------+---------+
|        |          bottom          |
+--------+--------------------------+
```

- **left** runs the full height. **bottom** runs under center and right.
- Three sizes say where the splitters are, as fractions of the desktop: `left` (the left area's
  width), `right` (the right area's width) and `bottom` (the bottom area's height). Each splitter
  is a 6 px bar you drag. A drag clamps so that every shown area keeps at least 160 px of width and
  120 px of height. Double-clicking a splitter puts that size back to the mode's default.
- **An area with no tabs folds away**, and so does its splitter. The others take the space:
  - With center empty, right takes the whole top. With right empty, center does. With both empty,
    bottom takes the whole right-hand part.
  - With bottom empty, center and right run the full height.
  - With left empty, the rest starts at the desktop's left edge.
  - With every area empty (it can't be, because the editor can't be closed), nothing is drawn.
- Area rects come from a pure function of the sizes, which areas have tabs, and the desktop's size,
  in pixels. Sizes are stored as fractions, so the layout scales with the page.

## Tabs

Each area is a strip of tabs over a body that shows the selected tab's panel.

- **Every open panel is a tab.** Tabs that aren't selected keep their panel mounted, with its body
  hidden. When a tab is shown, its panel's `resized()` is called.
- **A tab shows** the panel's title and, on the selected tab, its buttons: ⇱ float, ⧉ detach, and
  × close. × appears only on closable panels. A middle-click on a tab closes it, if it's closable.
- **Clicking a tab selects it.** The area becomes the active area, the one keys and focus go to. The
  active area has an accent border.
- **Category colours** make titles easy to spot:
  - *code*: editor, output.
  - *machine*: psx-gpu, psx-gte, psx-spu, md-vdp, pad.
  - *inspect*: everything else (registers, memory, stop, find, timeline, tool, reference).

  A selected tab is filled with the panel background, has a 2 px top bar in its category colour, and
  its title is bright. Unselected tabs have dim titles and a thin category-coloured underline, so
  every panel is findable at a glance. The colours are CSS variables (`--cat-code`,
  `--cat-machine`, `--cat-inspect`) in the playground's own palette.
- **Dragging a tab** (more than 6 px) picks it up. A ghost of the tab follows the pointer, and drop
  targets light up:
  - **Any area's tab strip** docks it there, at the position under the pointer. This includes its
    own strip, which reorders it.
  - **A folded (empty) area** appears during the drag as a 32 px dashed strip where it would be:
    the right edge, the bottom edge, the left edge, or the centre's top-left of the right-hand part.
    Dropping there docks the tab into that area, which unfolds at its default size.
  - **Anywhere else on the desktop** (over an area's body) floats the tab there. Its floating
    window's title bar goes under the pointer, at the panel's default floating size.
  - Escape, or dropping outside the desktop, cancels the drag.
- **Double-clicking a tab, or ⇱,** floats it near the middle of the desktop.

## Floating

A floating tab is a window above the areas. It has a strong title bar: the category colour as the
background, the title in the dark text colour, and buttons ⇲ dock, ⧉ detach and ×. It's resizable
from its edges and corners.

- **Dragging the title bar** moves it, clamped so its title bar stays on the desktop. There's no
  snapping to other windows. While it moves, the tab strips and folded-area strips light up as dock
  targets. Releasing over one docks it there. Releasing elsewhere leaves it floating.
- **⇲ docks it** back into the area it last came from, or its home area if it never was in one.
- **Clicking a floating window raises it** above the other floating windows.
- **On a small screen** floating windows are shown docked (see Small screens).
- Rects are stored as fractions of the desktop and scale with it.

## Detaching

⧉ (on a selected tab or a floating window's title bar) moves the panel's body into a browser window
of its own, as before.

- **The tab stays in its area**, marked ⧉, with an italic title. Clicking it brings that browser
  window forward. Closing that window docks the body back into its tab.
- **Detached tabs wait after a reload.** A layout that says a tab was detached reopens it docked,
  marked with a dashed ⧉. Clicking the tab detaches it again, because a browser only opens a window
  on a click. A toast says so once, as before.
- **Keys pressed in a detached window still reach the page's shortcuts.** detach.js is unchanged.

## Where a panel opens

`open(kind, state, { reuse })` works as follows:

- **A non-multi kind that's already open** gets its tab selected, and its area becomes active. With
  `reuse`, the same applies to a multi kind, and `show(state)` is called.
- **Otherwise a new tab opens.** It goes in the area the current layout's defaults give that kind,
  or the kind's home area when the defaults don't place it. It's added at the end of that area's
  strip and selected.

| home area | kinds |
| --- | --- |
| left | editor, output |
| center | psx-gpu, md-vdp |
| right | registers, psx-gte, psx-spu, pad, tool, reference |
| bottom | timeline, memory, stop, find |

`focus(id)` selects the tab and activates its area, or raises it if it's floating. If it's detached,
`focus(id)` focuses its browser window.

## Default layouts

Sizes are written `{ left, right, bottom }`. A tab list's first entry is selected unless marked.

- **edit**: `{ left: 0.5, right: 0.3, bottom: 0.3 }`. left `[editor]`, center `[output]`, right
  `[]`, bottom `[]`. The editor sits beside the output, as before. Tools and the Reference open on
  the right, which unfolds.
- **psx**: `{ left: 0.3, right: 0.26, bottom: 0.28 }`.
  - left `[editor, output]`
  - center `[psx-gpu]`
  - right `[registers, psx-gte, psx-spu, pad]`
  - bottom `[timeline, stop, memory, find]`
- **md**: `{ left: 0.3, right: 0.26, bottom: 0.28 }`.
  - left `[editor, output]`
  - center `[md-vdp]`
  - right `[registers, pad]`
  - bottom `[timeline, stop, memory, find]`

Reset layout applies the mode's default. Open panels are reused, as before: same kind, then same
state for multi kinds, and an empty-state item takes any window of its kind. Panels the default
doesn't list (tools, a second Memory, the Reference) stay open as tabs in their current areas.
Floating ones dock into their home area.

## Saved layouts

Saved layouts use version 2:
`{ version: 2, sizes: {left, right, bottom}, areas: { left: { tabs: [item], selected: n }, center, right, bottom }, floating: [ { ...item, rect: {x,y,w,h} } ] }`.

- `item` is `{ kind, state, detached }`.
- Floating windows are listed bottom first, and their rects are fractions of the desktop.
- A version 1 layout (from the free windows) or anything that doesn't parse loads the mode's
  default. It's then overwritten on the next save.
- Saving works as before:
  - It happens a moment after a change: a tab moved, selected, opened or closed, a splitter dragged,
    or a floating window moved, resized, opened or closed.
  - It also happens on pagehide.
  - Nothing is saved before `start()` or while compact.
  - The panels' `state()` is read at save time.

## Small screens

Below 800 px of width (`(max-width: 799.98px)` from the root's own window, as before), the desktop
is one area.

- **Every tab sits in one strip** that scrolls sideways: left's tabs, then center's, right's,
  bottom's, then the floating ones.
- **One panel shows, filling the desktop.** Splitters, floating, dragging and ⇱ are off. ⧉ shows a
  toast saying detaching is unavailable on small screens.
- **On a mode switch,** the editor's tab is selected when editing, and the CPU's (registers) when
  debugging.
- **Nothing is saved while compact.** Widening goes back to the areas, splitters and floating
  windows exactly as they were. A page that started narrow keeps the stored layout.

## The page around it

- **The taskbar goes**, because every panel is always visible as a tab. Remove `#taskbar` from
  index.html, and remove minimize and roll up.
- **The Windows menu** lists the mode's panels to open, as now, and then **Reset layout**. Tile goes.
- **index.html's window CSS is replaced** by the areas', the tabs', the splitters' and the floating
  windows'. These are dark like the rest of the page. The tab strip is 28 px tall, with 12 px
  titles.
- **app.js keeps calling** `open`, `close`, `focus`, `find`, `api`, `start`, `setMode`, `reset`,
  `saveNow`, `popups()` and `mode`. `tile`, `minimize`, `restore` and `roll` go. Wherever app.js
  brings a window forward (a stop, Find, the Reference), it calls `open(kind)` or `focus(id)`, which
  now select the tab.

## Code layout

- **`web/desk/docks.js`** is pure, with no DOM:
  - the areas' names, the kinds' home areas and categories, `DEFAULTS` (version 2), and the
    `MIN_AREA_W`/`MIN_AREA_H` constants
  - `areaRects(sizes, occupied, desk)` → `{ left, center, right, bottom, splitters: [...] }`, in
    pixels, folded areas null
  - `clampSizes(sizes, occupied, desk)`
  - parse, serialize, load and save of version 2 layouts
  - tab-list operations: insert at, remove, move, select after a removal (the neighbour to the
    right, else to the left)
  - `matchTabs` (the reuse rules)
  - `compactOrder`
- **`web/desk/area.js`** is one area's DOM: the strip, its tabs, the tab buttons, the body host, and
  the drag start. It reports back through callbacks.
- **`web/desk/float.js`** is a floating window's DOM: the title bar, buttons, moving and resizing.
  It grows out of `window.js`, which goes.
- **`web/desk/desktop.js`** is rewritten: the areas, the tabs, the floating windows, the drag and
  drop, the splitters, the modes, saving, compact, and detaching.
- **`geometry.js`** keeps `clampRect` and the fractions helpers. Snapping, `tile` and `raise` go if
  nothing uses them. **`layouts.js`** goes, or shrinks into docks.js.
- **Tests:** docks.js gets thorough pure tests. desktop.js keeps tests through the fake DOM the
  current desk tests use, covering:
  - opening, reusing and closing tabs
  - selection after closing
  - moving a tab between areas
  - folding
  - floating and docking
  - save and restore, including a version 1 layout loading the default
  - compact, including no saving
  - pending detaches

## Not in scope

- Splitting an area further.
- More than four areas.
- Tabs from one area shown side by side.
- Keyboard shortcuts for switching tabs.
- The VS Code Machine panel, which keeps its own tabs.
