import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";

export const VERSION_PATTERN = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

export function runChecked(command, args, options = {}) {
  const result = spawnSync(command, args, {
    stdio: "inherit",
    ...options,
  });
  if (result.error) {
    throw new Error(`${command} failed to start: ${result.error.message}`);
  }
  if (result.status !== 0) {
    throw new Error(`${command} exited with status ${result.status}`);
  }
  return result;
}

export function runNpm(args, options = {}) {
  const candidates = [
    process.env.npm_execpath,
    join(dirname(process.execPath), "node_modules", "npm", "bin", "npm-cli.js"),
    join(dirname(process.execPath), "..", "lib", "node_modules", "npm", "bin", "npm-cli.js"),
  ].filter(Boolean);
  const npmCli = candidates.find((candidate) => existsSync(candidate));
  if (npmCli) {
    return runChecked(process.execPath, [npmCli, ...args], options);
  }
  const command = process.platform === "win32" ? "npm.cmd" : "npm";
  return runChecked(command, args, {
    ...options,
    shell: process.platform === "win32",
  });
}

export function ensureWebBuild(productRoot) {
  const webRoot = join(productRoot, "web");
  const tsc = join(webRoot, "node_modules", "typescript", "bin", "tsc");
  if (!existsSync(tsc)) {
    runNpm(["--prefix", "web", "ci", "--no-audit", "--no-fund"], { cwd: productRoot });
  }
  runChecked(process.execPath, [join(webRoot, "scripts", "build.mjs")], { cwd: productRoot });
}

export function buildBinary(productRoot, target, version) {
  if (!VERSION_PATTERN.test(version)) {
    throw new RangeError(`Invalid release version: ${version}.`);
  }
  runChecked("cargo", ["build", "--release", "--locked", "--features", "desktop-ui", "--target", target], {
    cwd: productRoot,
    env: { ...process.env, BATON_VERSION: version },
  });
}
