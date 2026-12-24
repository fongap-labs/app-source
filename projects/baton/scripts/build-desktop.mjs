import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createTarGz, createZip } from "./archive.mjs";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

const TARGETS = Object.freeze({
  "x86_64-unknown-linux-gnu": Object.freeze({
    asset: "Baton-desktop-linux-x64.tar.gz",
    folder: "Baton-desktop-linux-x64",
    format: "tar.gz",
    launcher: Object.freeze({
      name: "bin/baton",
      mode: 0o755,
      content: '#!/bin/sh\nset -eu\nexec node "$(dirname "$0")/../src/server.mjs" "$@"\n',
    }),
  }),
  "x86_64-pc-windows-msvc": Object.freeze({
    asset: "Baton-desktop-win-x64.zip",
    folder: "Baton-desktop-win-x64",
    format: "zip",
    launcher: Object.freeze({
      name: "bin/baton.cmd",
      mode: 0o644,
      content: '@echo off\r\nnode "%~dp0..\\src\\server.mjs" %*\r\n',
    }),
  }),
});

const VERSION_PATTERN = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

export function parseDesktopBuildArgs(argv = []) {
  const values = {};
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index];
    const value = argv[index + 1];
    if (flag === "--target" || flag === "--version" || flag === "--output-dir") {
      if (value === undefined || value === "") {
        throw new RangeError(`Missing value for ${flag}.`);
      }
      values[flag] = value;
    } else {
      throw new RangeError(`Unknown desktop build argument: ${String(flag)}.`);
    }
  }
  if (!values["--target"] || !values["--version"] || !values["--output-dir"]) {
    throw new RangeError("Usage: build-desktop.mjs --target <target> --version <version> --output-dir <dir>");
  }
  if (!Object.hasOwn(TARGETS, values["--target"])) {
    throw new RangeError(`Unsupported desktop build target: ${values["--target"]}.`);
  }
  if (!VERSION_PATTERN.test(values["--version"])) {
    throw new RangeError(`Invalid release version: ${values["--version"]}.`);
  }
  return Object.freeze({
    target: values["--target"],
    version: values["--version"],
    outputDir: resolve(values["--output-dir"]),
  });
}

export function buildDesktop({ target, version, outputDir }) {
  if (!Object.hasOwn(TARGETS, target)) {
    throw new RangeError(`Unsupported desktop build target: ${target}.`);
  }
  if (!VERSION_PATTERN.test(version)) {
    throw new RangeError(`Invalid release version: ${version}.`);
  }
  const spec = TARGETS[target];
  const packageJson = JSON.parse(readFileSync(join(productRoot, "package.json"), "utf8"));
  packageJson.version = version;
  const files = [
    { name: "package.json", data: `${JSON.stringify(packageJson, null, 2)}\n` },
    { name: "VERSION", data: `${version}\n` },
    { name: "README.md", data: readFileSync(join(productRoot, "README.md")) },
    { name: "assets/icon.svg", data: readFileSync(join(productRoot, "assets", "icon.svg")) },
    {
      name: spec.launcher.name,
      data: spec.launcher.content,
      mode: spec.launcher.mode,
    },
  ];
  for (const fileName of readdirSync(join(productRoot, "src")).sort()) {
    if (!fileName.endsWith(".mjs")) {
      continue;
    }
    files.push({
      name: `src/${fileName}`,
      data: readFileSync(join(productRoot, "src", fileName)),
    });
  }
  const entries = files.map((file) => ({
    name: `${spec.folder}/${file.name}`,
    data: file.data,
    mode: file.mode ?? 0o644,
  }));
  const archive = spec.format === "tar.gz" ? createTarGz(entries) : createZip(entries);
  mkdirSync(outputDir, { recursive: true });
  const assetPath = join(outputDir, spec.asset);
  writeFileSync(assetPath, archive);
  return Object.freeze({ asset: spec.asset, path: assetPath, bytes: archive.length });
}

async function main() {
  const options = parseDesktopBuildArgs(process.argv.slice(2));
  const result = buildDesktop(options);
  process.stdout.write(`Built ${result.asset} (${result.bytes} bytes)\n`);
}

const isMain =
  process.argv[1] !== undefined &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url;

if (isMain) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(65);
  });
}
