import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createTarGz, createZip } from "./archive.mjs";
import { buildBinary, ensureWebBuild, VERSION_PATTERN } from "./build-helpers.mjs";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = resolve(productRoot, "..", "..");

const TARGETS = Object.freeze({
  "x86_64-unknown-linux-gnu": Object.freeze({
    asset: "Baton-desktop-linux-x64.tar.gz",
    folder: "Baton-desktop-linux-x64",
    binary: "baton",
    format: "tar.gz",
  }),
  "x86_64-pc-windows-msvc": Object.freeze({
    asset: "Baton-desktop-win-x64.zip",
    folder: "Baton-desktop-win-x64",
    binary: "baton.exe",
    format: "zip",
  }),
  "aarch64-apple-darwin": Object.freeze({
    asset: "Baton-desktop-macos-arm64.tar.gz",
    folder: "Baton-desktop-macos-arm64",
    binary: "baton",
    format: "tar.gz",
  }),
  "x86_64-apple-darwin": Object.freeze({
    asset: "Baton-desktop-macos-x64.tar.gz",
    folder: "Baton-desktop-macos-x64",
    binary: "baton",
    format: "tar.gz",
  }),
});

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
  ensureWebBuild(productRoot);
  buildBinary(productRoot, target, version);
  const binaryPath = join(productRoot, "target", target, "release", spec.binary);
  if (!existsSync(binaryPath)) {
    throw new Error(`Cargo build did not produce ${spec.binary}.`);
  }
  const licensePath = join(repoRoot, "LICENSE");
  if (!existsSync(licensePath)) {
    throw new Error("Repository license file is missing.");
  }
  const files = [
    { name: "VERSION", data: `${version}\n`, mode: 0o644 },
    { name: "README.md", data: readFileSync(join(productRoot, "README.md")), mode: 0o644 },
    { name: "LICENSE", data: readFileSync(licensePath), mode: 0o644 },
    {
      name: "THIRD_PARTY_NOTICES.md",
      data: readFileSync(join(productRoot, "THIRD_PARTY_NOTICES.md")),
      mode: 0o644,
    },
    {
      name: "config.example.json",
      data: readFileSync(join(productRoot, "config.example.json")),
      mode: 0o644,
    },
    {
      name: `bin/${spec.binary}`,
      data: readFileSync(binaryPath),
      mode: spec.binary.endsWith(".exe") ? 0o644 : 0o755,
    },
    ...["desktop-install.mjs", "install-desktop.mjs", "uninstall-desktop.mjs", "installer-wizard.mjs"].map((name) => ({
      name: `scripts/${name}`,
      data: readFileSync(join(productRoot, "scripts", name)),
      mode: 0o644,
    })),
  ];
  const entries = files.map((file) => ({
    name: `${spec.folder}/${file.name}`,
    data: file.data,
    mode: file.mode,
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
