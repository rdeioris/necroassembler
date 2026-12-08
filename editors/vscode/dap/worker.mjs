// A worker thread serving one debugging engine: { id, method, params } in, { id, result | error }
// and { event, body } out. A long run here never blocks the editor's own thread. A panic in the
// WASM ends the worker (see serve.mjs), which the client reports as the debugger having stopped.

import { parentPort } from "node:worker_threads";
import { Session } from "./session.mjs";
import { necro, prepare } from "./node-host.mjs";
import { serve } from "./serve.mjs";

// results are structured-cloned: about 1 MB four times a second is fine, transferables aren't worth the complexity
const post = (m) => parentPort.postMessage(m);
const session = new Session({ necro, prepare, emit: (event, body) => post({ event, body }) });

parentPort.on("message", serve({ session, necro, post, exit: (code) => process.exit(code) }));
