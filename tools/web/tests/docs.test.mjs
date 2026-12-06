// The hardware reference in docs/reference must assemble and be up to date with its data.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test } from "../harness.mjs";

const build = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "docs", "build.mjs");

test("docs: every example assembles and docs/reference is up to date", () => {
  try {
    execFileSync(process.execPath, [build, "--check"], { stdio: "pipe" });
  } catch (e) {
    throw new Error(String(e.stderr || e.stdout || e.message).slice(0, 2000));
  }
});
