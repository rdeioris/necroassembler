// A worker thread serving one debugging engine: { id, method, params } in, { id, result | error }
// and { event, body } out. A long run here never blocks the editor's own thread.

import { parentPort } from "node:worker_threads";
import { Session } from "./session.mjs";
import { necro, prepare } from "./node-host.mjs";

const session = new Session({ necro, prepare, emit: (event, body) => parentPort.postMessage({ event, body }) });

parentPort.on("message", async ({ id, method, params }) => {
  try {
    parentPort.postMessage({ id, result: await session.call(method, params) });
  } catch (e) {
    parentPort.postMessage({ id, error: String(e && e.message ? e.message : e) });
  }
});
