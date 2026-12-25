import { spawnSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runNpm } from "./build-helpers.mjs";
import { scanPrivacy } from "./privacy-check.mjs";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const webRoot = join(productRoot, "web");

function fail(message) {
  console.error(message);
  process.exit(65);
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { stdio: "inherit", ...options });
  if (result.error) fail(`Baton CI failed to start ${command}: ${result.error.message}`);
  if (result.status !== 0) fail(`Baton CI step failed: ${command} ${args.join(" ")}`);
}

function runNpmLocal(args) {
  runNpm(args, { cwd: productRoot });
}

const privacyFindings = scanPrivacy(productRoot);
if (privacyFindings.length > 0) {
  for (const finding of privacyFindings) {
    console.error(`Baton privacy check failed: ${finding.file} (${finding.rule})`);
  }
  process.exit(65);
}

if (!existsSync(join(webRoot, "node_modules", "typescript", "bin", "tsc"))) {
  runNpmLocal(["--prefix", "web", "ci", "--no-audit", "--no-fund"]);
}
runNpmLocal(["--prefix", "web", "run", "typecheck"]);
run(process.execPath, [join(webRoot, "scripts", "build.mjs")], { cwd: productRoot });

const webTests = readdirSync(join(webRoot, "tests"))
  .filter((name) => name.endsWith(".test.mjs"))
  .sort()
  .map((name) => join(webRoot, "tests", name));
if (webTests.length === 0) fail("Baton CI failed: no web test files.");
run(process.execPath, ["--test", ...webTests], { cwd: productRoot });

const cargoCheck = spawnSync("cargo", ["--version"], { encoding: "utf8" });
if (cargoCheck.status !== 0) {
  fail("Baton CI failed: cargo is required to run Rust tests.");
}
run("cargo", ["test", "--locked", "--all-targets"], {
  cwd: productRoot,
  env: { ...process.env, BATON_VERSION: process.env.BATON_VERSION ?? "0.1.0" },
});
process.stdout.write("Baton CI passed.\n");
