#!/usr/bin/env node
// necroassembler's debug adapter over stdio, for any editor that speaks the Debug Adapter
// Protocol (Neovim's nvim-dap, Zed, Emacs' dape...):
// `node necro-dap.mjs [--target psx|genesis|sms|neogeo|nes|atari2600|apple2|c64]`.
// The VS Code extension runs the same adapter in process instead (debug.js).

import { Adapter } from "./adapter.mjs";
import { newLocalSession } from "./client.mjs";

const t = process.argv.indexOf("--target");
const target = t > 0 ? process.argv[t + 1] : null;
const client = await newLocalSession();
// a target the debugger does not describe is no crash: the launch answers with why
let description = null, error = null;
if (target) {
  const { necro } = await import("./node-host.mjs");
  const { describeTarget } = await import("./session.mjs");
  try { description = describeTarget(necro, target); } catch (e) { error = e.message; }
}
const send = (m) => {
  const body = JSON.stringify(m);
  process.stdout.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
};
const adapter = new Adapter({ client, send, description, error });
// a panic of the engine ends the session: its output and "terminated" are out, so exit
client.onEvent((event) => event === "terminated" && process.stdout.write("", () => process.exit(1)));

let buf = Buffer.alloc(0);
process.stdin.on("data", (d) => {
  buf = Buffer.concat([buf, d]);
  for (;;) {
    const h = buf.indexOf("\r\n\r\n");
    if (h < 0) return;
    const m = /Content-Length: (\d+)/i.exec(buf.subarray(0, h).toString());
    if (!m) { buf = buf.subarray(h + 4); continue; }
    const len = Number(m[1]);
    if (buf.length < h + 4 + len) return;
    const msg = JSON.parse(buf.subarray(h + 4, h + 4 + len).toString());
    buf = buf.subarray(h + 4 + len);
    adapter.handle(msg).then(() => msg.command === "disconnect" && process.exit(0));
  }
});
