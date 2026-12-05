// Runs the playground tools' tests: node tools/web/run_tests.mjs [name-filter]
// Each tests/*.test.mjs file registers tests with harness.test().
import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { runTests } from "./harness.mjs";

const dir = join(dirname(fileURLToPath(import.meta.url)), "tests");
const filter = process.argv[2] || "";
for (const f of readdirSync(dir).filter((f) => f.endsWith(".test.mjs") && f.startsWith(filter)).sort()) {
  await import("file://" + join(dir, f).replace(/\\/g, "/"));
}
process.exit(await runTests() ? 1 : 0);
