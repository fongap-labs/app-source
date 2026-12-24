import { spawnSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const testsRoot = join(productRoot, "tests");

const testFiles = readdirSync(testsRoot)
  .filter((name) => name.endsWith(".test.mjs"))
  .sort();

if (testFiles.length === 0) {
  console.error("Baton CI failed: no test files under tests/.");
  process.exit(65);
}

const result = spawnSync(
  process.execPath,
  ["--test", ...testFiles.map((name) => join(testsRoot, name))],
  { cwd: productRoot, stdio: "inherit", timeout: 600_000 }
);

if (result.error) {
  console.error(`Baton CI failed to start tests: ${result.error.message}`);
  process.exit(65);
}
process.exit(result.status ?? 65);
