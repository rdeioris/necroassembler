// One interface to a debugging engine wherever it runs: call(method, params) -> Promise, and
// onEvent(fn) for "stopped", "status" and "output". The adapter only ever sees this.

/** An engine in this thread. */
export function local(session, listeners = []) {
  return {
    async call(method, params) {
      return session.call(method, params);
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
  return local(session, listeners);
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
  const fail = (e) => {
    for (const p of pending.values()) p.reject(e);
    pending.clear();
    listeners.forEach((f) => f("output", { text: `necro-vm stopped: ${e.message}\n` }));
    listeners.forEach((f) => f("terminated", {}));
  };
  worker.on("error", fail);
  worker.on("exit", (code) => code && fail(new Error(`the worker exited with code ${code}`)));
  return {
    call(method, params) {
      const id = next++;
      return new Promise((resolve, reject) => {
        pending.set(id, { resolve, reject });
        worker.postMessage({ id, method, params });
      });
    },
    onEvent(fn) { listeners.push(fn); },
    close() { worker.terminate(); },
  };
}
