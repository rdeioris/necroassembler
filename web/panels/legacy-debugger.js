// The debugger as it was before windows (web/debugger.js's openDebugger fills it in by id), in one
// window, until its panels have windows of their own. Closing the window closes the debugger.

import { closeDebugger } from "../debugger.js";

export default {
  kind: "legacy-debugger",
  title: "Debugger",
  multi: false,
  modes: ["edit"],
  mount(root) {
    root.innerHTML = `<div class="legacy-dbg">
        <section id="dbg" hidden>
          <div id="dbgbar">
            <button id="dbgbacki" title="Back one instruction (←)">⟸</button>
            <button id="dbgbackc" title="Back one cycle (Shift+←)">←</button>
            <button id="dbgfwdc" title="Forward one cycle (Shift+→)">→</button>
            <button id="dbgfwdi" title="Forward one instruction (→)">⟹</button>
            <button id="dbgrun" class="primary" title="Run until a breakpoint (F5)">Run</button>
            <button id="dbgcursor" title="Run to the line the caret is on">To caret</button>
            <div class="dbg-psx"><label id="dbgbioslabel" class="t-check"><input type="checkbox" id="dbgbios"> Boot with OpenBIOS</label></div>
            <span id="dbgpos"></span>
            <button id="dbgclose">Close</button>
          </div>
          <div id="dbgfind">
            <select id="dbgkind" aria-label="Event kind"><option value="">any event</option></select>
            <input id="dbgquery" type="text" placeholder="text to find (Enter: next, Shift+Enter: previous)">
            <button id="dbgprev" title="Previous match">◀</button><button id="dbgnext" title="Next match">▶</button>
          </div>
          <div id="dbgstop"></div>
          <div id="dbgpanels">
           <div id="dbgcpu">
            <div id="dbgpsx" class="dbg-psx">
            <h3>Pipeline</h3><table id="dbgpipe"></table>
            <h3>Registers</h3><div id="dbgregs"></div>
            <h3>System</h3><pre id="dbgsys"></pre>
            </div>
            <div id="dbgmd" class="dbg-md" hidden>
            <h3>68000</h3><table id="dbgmdcpu"></table>
            <h3>Registers</h3><div id="dbgmdregs"></div>
            <h3>System</h3><pre id="dbgmdsys"></pre>
            </div>
            <h3>Memory <select id="dbgspace" aria-label="Memory space"></select>
              <input id="dbgaddr" type="text" value="80010000" size="9" aria-label="Address"></h3>
            <pre id="dbgmem"></pre>
            <h3>This cycle</h3><ul id="dbgevents"></ul>
            <h3>Breakpoints</h3><ul id="dbgbps"></ul>
           </div>
           <div id="dbgcop">
            <div id="dbgpsxgpu" class="dbg-psx">
            <h3>GPU <select id="dbggpumode"><option value="vram">VRAM</option><option value="display">display</option></select>
              <button id="dbggpubig" title="Enlarge">⤢</button></h3>
            <div id="dbggpu"><canvas id="dbggpucanvas" width="1024" height="512"></canvas><div id="dbggpulegend"></div><div id="dbggpuinfo" class="t-dim"></div><ul id="dbgfifo"></ul></div>
            </div>
            <div id="dbgmdvdp" class="dbg-md" hidden>
            <h3 class="tabs" id="dbgmdtabs">VDP&nbsp; <button data-tab="display" class="on">Display</button><button data-tab="a">Plane A</button><button data-tab="b">Plane B</button><button data-tab="window">Window</button><button data-tab="sprites">Sprites</button><button data-tab="tiles">Tiles</button><button data-tab="cram">CRAM</button>
              <select id="dbgmdpal" aria-label="The tiles' palette" hidden><option value="0">palette 0</option><option value="1">palette 1</option><option value="2">palette 2</option><option value="3">palette 3</option></select>
              <button id="dbgmdbig" title="Enlarge">⤢</button></h3>
            <div id="dbgmdview"><canvas id="dbgmdcanvas" width="320" height="224"></canvas><div id="dbgmdinfo" class="t-dim"></div><ul id="dbgmdsprites" hidden></ul><pre id="dbgmdvdplines"></pre></div>
            </div>
            <h3>Pad 1 <span class="t-dim" id="dbgpadhint">keys and gamepads while running · paused, a click holds or lets go from the cursor on</span></h3>
            <div id="dbgpad"></div>
            <div id="dbgpsxcop" class="dbg-psx">
            <h3 class="tabs"><button id="dbgtabgte" class="on">GTE</button><button id="dbgtabspu">SPU</button></h3>
            <pre id="dbggte"></pre>
            <div id="dbgspu" hidden>
              <pre id="dbgspuhead"></pre>
              <div class="row"><button id="dbgspuplay" title="Play the timeline's visible range">▶</button>
                <button id="dbgspuplaycur" title="Play from the cursor to the furthest cycle reached">▶|</button>
                <span class="t-dim">break on</span>
                <label class="t-check"><input type="checkbox" id="dbgbpspuirq"> SPU IRQ</label>
                <label class="t-check"><input type="checkbox" id="dbgbpkeyon"> key on</label>
                <label class="t-check"><input type="checkbox" id="dbgbpvoiceend"> loop end</label></div>
              <canvas id="dbgspustrip" width="512" height="16"></canvas><div id="dbgspulegend"></div>
              <table id="dbgspuvoices"></table>
            </div>
            </div>
           </div>
          </div>
        </section>
      <div id="dbgtl" hidden><div id="dbgresize" title="Drag to resize"></div><canvas id="dbgcanvas"></canvas></div>
    </div>`;
    return { unmount: () => closeDebugger(), state: () => ({}) };
  },
};
