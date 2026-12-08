// One interface to a debugging engine wherever it runs: call(method, params) -> Promise, and
// onEvent(fn) for "stopped", "status" and "output". The adapter only ever sees this.

import { panicText } from "./serve.mjs";

/** An engine in this thread. A panic of the WASM (`necro` says why) cannot be recovered from: it
 *  is reported as output and the end of the session, and the calls after it fail. */
export function local(session, listeners = [], necro = null) {
  let dead = null;
  return {
    async call(method, params) {
      if (dead) throw new Error(dead);
      try {
        return await session.call(method, params);
      } catch (e) {
        const panic = necro && panicText(necro, e);
        if (!panic) throw e;
        dead = panic;
        listeners.forEach((f) => f("output", { text: panic + "\n" }));
        listeners.forEach((f) => f("terminated", {}));
        throw new Error(panic);
      }
    },
    onEvent(fn) { listeners.push(fn); },
    close() {},
  };
}

/** A new engine in this thread (necro-dap, tests): its events go to the client's listeners. */
export async function newLocalSession() {
  const { Session } = await import("./session.mjs");
  const { necro, prepare } = await import("./node-host.mjs");
  const listeners = [];
  const session = new Session({ necro, prepare, emit: (event, body) => listeners.forEach((f) => f(event, body)) });
  return local(session, listeners, necro);
}

/** An engine in a worker thread running worker.mjs. */
export function connectWorker(worker) {
  let next = 1;
  const pending = new Map();
  const listeners = [];
  worker.on("message", (m) => {
    if (m.event) return listeners.forEach((f) => f(m.event, m.body));
    const p = pending.get(m.id);
    if (!p) return;
    pending.delete(m.id);
    if ("error" in m) p.reject(new Error(m.error));
    else p.resolve(m.result);
  });
  // closed: this client asked for the worker to stop, so its exit is not a failure.
  // dead: the worker failed; "error" and "exit" can both arrive for one crash, so report it once.
  let closed = false;
  let dead = false;
  const gone = () => new Error(closed ? "the debugger is closed" : "the debugger has stopped");
  const fail = (e) => {
    if (closed || dead) return;
    dead = true;
    for (const p of pending.values()) p.reject(e);
    pending.clear();
    listeners.forEach((f) => f("output", { text: `necro-vm stopped: ${e.message}\n` }));
    listeners.forEach((f) => f("terminated", {}));
  };
  worker.on("error", fail);
  worker.on("exit", (code) => fail(new Error(code ? `the worker exited with code ${code}` : "the worker exited")));
  return {
    call(method, params) {
      if (closed || dead) return Promise.reject(gone());
      const id = next++;
      return new Promise((resolve, reject) => {
        pending.set(id, { resolve, reject });
        worker.postMessage({ id, method, params });
      });
    },
    onEvent(fn) { listeners.push(fn); },
    close() {
      if (closed) return;
      closed = true;
      for (const p of pending.values()) p.reject(gone());
      pending.clear();
      worker.terminate();
    },
  };
}
