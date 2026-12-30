// The extension's side of the Machine panel (debug.js opens the webview): it fills in the page's
// template, and relays between the panel's messages (protocol.mjs) and the engine of one debug
// session (dap/client.mjs). It imports neither VS Code nor the WASM, so tools/editors/test-panel.mjs
// tests it as it is.
//
// The relay watches the session's Debug Adapter Protocol traffic to know when the program is
// loaded, running or stopped: a stop refreshes the panel at once, a run a few times a second.

/** The requests after which the program runs until the next "stopped" event. */
const RESUMING = new Set(["continue", "next", "stepIn", "stepOut", "stepBack", "reverseContinue"]);

const escapeHtml = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/** `html` with each `${name}` replaced by `values[name]`, escaped for HTML. A placeholder without a
 *  value is an error: the page would load half-configured. */
export function fillTemplate(html, values) {
  return html.replace(/\$\{(\w+)\}/g, (_, name) => {
    if (!Object.hasOwn(values, name)) throw new Error(`no value for \${${name}} in the panel's page`);
    return escapeHtml(values[name]);
  });
}

export class MachineRelay {
  /**
   * @param client       the session's engine: call(method, params) -> Promise
   * @param description  () => the machine's description (the adapter's, known once launched)
   * @param target       () => the launch's target (the adapter's): the pad is the target's
   * @param onError      called with an engine call's error while the session lives
   * @param interval     the fewest milliseconds between two refreshes while running
   */
  constructor({ client, description, target = () => null, onError = () => {}, interval = 250 }) {
    this.client = client;
    this.description = description;
    this.target = target;
    this.onError = onError;
    this.interval = interval;
    this.post = null; // the attached panel's postMessage
    this.ready = false; // the panel's script listens
    this.loaded = false; // the program is loaded: snapshots can be taken
    this.running = false;
    this.ended = false;
    this.want = null; // the panel's last { views, timeline }
    this.lanes = null; // a promise of the machine's lanes, fetched once
    this.inFlight = false;
    this.again = false; // a refresh that must follow the one in flight
    this.timer = null;
    this.stopOnEntry = true;
  }

  // ------------------------------------------------------------- the panel

  /** A panel opened: it is sent "init" once its script says it is ready. `ready`: a panel whose
   *  script already listens (one taken over from an ended session) is sent "init" at once. */
  attach(post, { ready = false } = {}) {
    this.post = post;
    this.ready = ready;
    this.want = null;
    if (ready) this._init();
  }

  /** The panel closed; the session goes on, without the breakpoints the panel's views set. */
  detach() {
    if (this.post && this.loaded && !this.ended) this.client.call("setPanelBreakpoints", { owner: null }).catch(() => {});
    this.post = null;
    this.ready = false;
    this.want = null;
    this._clearTimer();
  }

  /** A message from the panel's script. */
  message(msg) {
    if (msg?.type === "ready") {
      this.ready = true;
      return this._init();
    }
    if (!msg || this.ended) return;
    if (msg.type === "want") {
      // a want that replaces one not sent yet keeps its ranges: the panel asks for each once
      const ranges = [...(this.want?.ranges ?? []), ...(Array.isArray(msg.ranges) ? msg.ranges : [])];
      this.want = { views: msg.views || [], timeline: msg.timeline || null, ...(ranges.length ? { ranges } : {}) };
      // a wheel or a drag sends one a frame: while running they wait for the next throttled refresh
      if (this.running) this._throttled();
      else this.refresh();
    } else if (msg.type === "seek") {
      // the engine's "goto" stop comes back through the adapter (see stopped)
      this._call("seek", { cycle: msg.cycle }).catch(() => {});
    } else if (msg.type === "buttons") {
      this._call("setButtons", { buttons: msg.buttons, ...(Array.isArray(msg.ports) ? { ports: msg.ports } : {}) }).then(() => { if (!this.running) this.refresh(); }, () => {});
    } else if (msg.type === "input") {
      this._call("setInput", { port: msg.port, value: msg.value }).then(() => { if (!this.running) this.refresh(); }, () => {});
    } else if (msg.type === "inputs") {
      this._call("setInputs", { list: msg.list || [] }).then(() => { if (!this.running) this.refresh(); }, () => {});
    } else if (msg.type === "keys") {
      this._call("typeKeys", { list: msg.list || [] }).catch(() => {});
    } else if (msg.type === "breakpoints") {
      this._call("setPanelBreakpoints", { owner: String(msg.owner), list: msg.list || [] }).catch(() => {});
    } else if (msg.type === "play") {
      this._call("audio", { from: msg.from, to: msg.to }).then((samples) => this._post({ type: "audio", samples }), () => {});
    }
  }

  // ------------------------------------------------------------- the session

  /** A request from VS Code to the adapter. */
  request(m) {
    if (m?.type !== "request") return;
    if (m.command === "launch") this.stopOnEntry = m.arguments?.stopOnEntry !== false;
    else if (RESUMING.has(m.command)) this.running = true;
    // Stop: the adapter closes the engine, failing the calls in flight; that is no error
    else if (m.command === "disconnect" || m.command === "terminate") this.end();
  }

  /** A message from the adapter to VS Code. */
  sent(m) {
    if (m?.type === "response" && m.command === "launch" && m.success) {
      this.loaded = true;
      if (!this.stopOnEntry) this.running = true;
      this._init();
    } else if (m?.type === "event") {
      if (m.event === "stopped") this.stopped();
      else if (m.event === "necro/status") this.status();
      else if (m.event === "terminated") this.end();
    }
  }

  /** The program stopped (a step, a breakpoint, a pause, a seek): the panel follows at once. */
  stopped() {
    this.running = false;
    this._clearTimer();
    this.refresh();
  }

  /** The engine's status: while running, a refresh at most every `interval` ms. */
  status() {
    if (this.running) this._throttled();
  }

  /** A refresh at the end of the current `interval`, unless one is already due. */
  _throttled() {
    if (this.timer || this.ended) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      if (this.running) this.refresh({ throttled: true });
    }, this.interval);
  }

  /** The session ended: the panel is told, and nothing more is asked of the engine. */
  end() {
    if (this.ended) return;
    this.ended = true;
    this.running = false;
    this._clearTimer();
    if (this.ready) this._post({ type: "ended" });
  }

  /** Sends the panel a snapshot of what it wants. A refresh while one is in flight follows it,
   *  unless it is a running refresh: the next one is at most `interval` away. */
  refresh({ throttled = false } = {}) {
    if (!this.post || !this.ready || !this.loaded || !this.want || this.ended) return;
    if (this.inFlight) {
      if (!throttled) this.again = true;
      return;
    }
    this.inFlight = true;
    // whether it ran when asked: a snapshot taken mid-run that lands after a stop isn't paused's;
    // the stop's own refresh follows it
    const running = this.running;
    const want = this.want;
    // the ROMs' ranges are asked for once
    if (want.ranges) this.want = { views: want.views, timeline: want.timeline };
    this._call("snapshot", want)
      .then((snapshot) => this._post({ type: "snapshot", snapshot, running }), () => {
        // it failed: its ranges go with the next one
        if (want.ranges && this.want) this.want.ranges = [...want.ranges, ...(this.want.ranges ?? [])];
      })
      .finally(() => {
        this.inFlight = false;
        if (this.again) {
          this.again = false;
          this.refresh();
        }
      });
  }

  // ------------------------------------------------------------- inside

  _init() {
    if (!this.post || !this.ready) return;
    if (!this.loaded) {
      if (this.ended) this.post({ type: "ended" }); // the session ended before it loaded
      return;
    }
    const post = this.post;
    this.want = null;
    if (!this.lanes) this.lanes = this.client.call("lanes");
    this.lanes.then((lanes) => {
      if (this.post !== post) return; // closed meanwhile
      post({ type: "init", description: this.description(), target: this.target(), lanes });
      if (this.ended) post({ type: "ended" });
    }, (e) => {
      this.lanes = null;
      this._error(e);
      if (this.ended && this.post === post) post({ type: "ended" });
    });
  }

  _post(m) {
    if (this.post && this.ready) this.post(m);
  }

  /** An engine call; its error is reported (and rethrown) unless the session has ended. */
  _call(method, params) {
    return this.client.call(method, params).catch((e) => {
      this._error(e);
      throw e;
    });
  }

  _error(e) {
    if (!this.ended) this.onError(e);
  }

  _clearTimer() {
    clearTimeout(this.timer);
    this.timer = null;
  }
}
