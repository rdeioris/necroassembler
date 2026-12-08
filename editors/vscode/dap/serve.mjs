// What an engine does with a call, shared by the worker thread (worker.mjs) and the in-process
// engine (client.mjs): a panic in the WASM reaches JS as WebAssembly.RuntimeError, after which
// the module's borrow on the Debugger is never released, so the engine cannot go on.

/** The text for a WebAssembly.RuntimeError (the panic's own message when the module kept it), or
 *  null for any other error. */
export function panicText(necro, e) {
  if (!(e instanceof WebAssembly.RuntimeError)) return null;
  let why = null;
  try { why = necro.last_panic(); } catch { /* the module is gone */ }
  return "necro-vm panicked: " + (why || e.message);
}

/** The handler of a worker's messages: replies through `post`, and `exit`s after a panic. */
export function serve({ session, necro, post, exit }) {
  return async ({ id, method, params }) => {
    try {
      post({ id, result: await session.call(method, params) });
    } catch (e) {
      const panic = panicText(necro, e);
      post({ id, error: panic || String(e && e.message ? e.message : e) });
      if (panic) exit(1);
    }
  };
}
