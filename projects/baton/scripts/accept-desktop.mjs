import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { inflateRawSync, gunzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import { crc32 } from "./archive.mjs";
import { parseDesktopBuildArgs } from "./build-desktop.mjs";

const TARGETS = Object.freeze({
  "x86_64-unknown-linux-gnu": Object.freeze({
    asset: "Baton-desktop-linux-x64.tar.gz",
    folder: "Baton-desktop-linux-x64",
    launcher: "bin/baton",
  }),
  "x86_64-pc-windows-msvc": Object.freeze({
    asset: "Baton-desktop-win-x64.zip",
    folder: "Baton-desktop-win-x64",
    launcher: "bin/baton.cmd",
  }),
});

function validateEntryName(name, folder) {
  const segments = name.split("/");
  assert.ok(
    name.startsWith(`${folder}/`) &&
      !name.includes("\\") &&
      segments.every((segment) => segment !== "" && segment !== "." && segment !== ".."),
    "Desktop archive contains an invalid path."
  );
}

export function readTarEntries(archive, folder) {
  const tar = gunzipSync(archive);
  const entries = new Map();
  let offset = 0;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every((byte) => byte === 0)) break;
    const name = header.subarray(0, 100).toString("utf8").replace(/\0.*$/, "");
    const expectedChecksum = Number.parseInt(header.subarray(148, 156).toString("ascii").trim(), 8);
    const checksumHeader = Buffer.from(header);
    checksumHeader.fill(0x20, 148, 156);
    const checksum = checksumHeader.reduce((total, byte) => total + byte, 0);
    const type = header[156];
    const mode = Number.parseInt(header.subarray(100, 108).toString("ascii").replace(/\0.*$/, "").trim(), 8);
    const size = Number.parseInt(header.subarray(124, 136).toString("ascii").replace(/\0.*$/, "").trim(), 8);
    const bodyStart = offset + 512;
    assert.equal(checksum, expectedChecksum, "Desktop tar archive checksum is invalid.");
    assert.ok(type === 0 || type === 48, "Desktop tar archive contains a non-file entry.");
    assert.ok(Number.isSafeInteger(mode) && mode >= 0, "Desktop tar archive entry mode is invalid.");
    assert.ok(Number.isSafeInteger(size) && size >= 0 && bodyStart + size <= tar.length, "Desktop tar archive entry is invalid.");
    validateEntryName(name, folder);
    assert.ok(!entries.has(name), "Desktop archive contains duplicate entries.");
    entries.set(name, { data: Buffer.from(tar.subarray(bodyStart, bodyStart + size)), mode });
    offset = bodyStart + Math.ceil(size / 512) * 512;
  }
  assert.ok(entries.size > 0, "Desktop tar archive is empty.");
  return entries;
}

export function readZipEntries(archive, folder) {
  let endOffset = -1;
  for (let offset = archive.length - 22; offset >= Math.max(0, archive.length - 65557); offset -= 1) {
    if (archive.readUInt32LE(offset) === 0x06054b50) {
      endOffset = offset;
      break;
    }
  }
  assert.ok(endOffset >= 0, "Desktop zip archive directory is missing.");
  const entryCount = archive.readUInt16LE(endOffset + 10);
  let cursor = archive.readUInt32LE(endOffset + 16);
  const entries = new Map();
  const windowsNames = new Set();
  for (let index = 0; index < entryCount; index += 1) {
    assert.equal(archive.readUInt32LE(cursor), 0x02014b50, "Desktop zip archive directory is invalid.");
    const flags = archive.readUInt16LE(cursor + 8);
    const method = archive.readUInt16LE(cursor + 10);
    const expectedCrc = archive.readUInt32LE(cursor + 16);
    const compressedSize = archive.readUInt32LE(cursor + 20);
    const uncompressedSize = archive.readUInt32LE(cursor + 24);
    const nameLength = archive.readUInt16LE(cursor + 28);
    const extraLength = archive.readUInt16LE(cursor + 30);
    const commentLength = archive.readUInt16LE(cursor + 32);
    const externalAttributes = archive.readUInt32LE(cursor + 38);
    const localOffset = archive.readUInt32LE(cursor + 42);
    const name = archive.subarray(cursor + 46, cursor + 46 + nameLength).toString("utf8");
    const mode = (externalAttributes >>> 16) & 0xf000;
    assert.equal(flags & 1, 0, "Encrypted desktop zip entries are not supported.");
    assert.ok(method === 0 || method === 8, "Desktop zip compression method is unsupported.");
    assert.ok(mode === 0 || mode === 0x8000, "Desktop zip contains a non-file entry.");
    validateEntryName(name, folder);
    const windowsName = name.toLowerCase();
    assert.ok(!windowsNames.has(windowsName), "Desktop zip contains Windows path case collisions.");
    const segments = windowsName.split("/");
    for (let segment = 1; segment < segments.length; segment += 1) {
      assert.ok(
        !windowsNames.has(segments.slice(0, segment).join("/")),
        "Desktop zip contains Windows file and directory path collisions."
      );
    }
    assert.ok(
      ![...windowsNames].some((existing) => existing.startsWith(`${windowsName}/`)),
      "Desktop zip contains Windows file and directory path collisions."
    );
    windowsNames.add(windowsName);
    assert.ok(!entries.has(name), "Desktop archive contains duplicate entries.");
    assert.equal(archive.readUInt32LE(localOffset), 0x04034b50, "Desktop zip local entry is invalid.");
    const localNameLength = archive.readUInt16LE(localOffset + 26);
    const localExtraLength = archive.readUInt16LE(localOffset + 28);
    const localName = archive.subarray(localOffset + 30, localOffset + 30 + localNameLength).toString("utf8");
    assert.equal(localName, name, "Desktop zip entry names do not match.");
    const bodyStart = localOffset + 30 + localNameLength + localExtraLength;
    const compressed = archive.subarray(bodyStart, bodyStart + compressedSize);
    const body = method === 8 ? inflateRawSync(compressed) : Buffer.from(compressed);
    assert.equal(body.length, uncompressedSize, "Desktop zip entry size is invalid.");
    assert.equal(crc32(body), expectedCrc, "Desktop zip entry checksum is invalid.");
    entries.set(name, { data: body, mode: 0o644 });
    cursor += 46 + nameLength + extraLength + commentLength;
  }
  assert.ok(entries.size > 0, "Desktop zip archive is empty.");
  return entries;
}

function waitForServerPort(child) {
  return new Promise((resolvePort, rejectPort) => {
    let output = "";
    let errorOutput = "";
    const timeout = setTimeout(
      () => rejectPort(new Error(`Packaged Baton server did not start. ${errorOutput.trim()}`)),
      15000
    );
    const finish = (error, port) => {
      clearTimeout(timeout);
      if (error) rejectPort(error);
      else resolvePort(port);
    };
    child.once("error", () => finish(new Error("Packaged Baton server could not be launched.")));
    child.once("exit", (code) =>
      finish(new Error(`Packaged Baton server exited before starting (${code}). ${errorOutput.trim()}`))
    );
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk) => {
      errorOutput += chunk;
    });
    child.stdout.on("data", (chunk) => {
      output += chunk;
      const match = output.match(/Baton listening on http:\/\/127\.0\.0\.1:(\d+)/);
      if (match) finish(undefined, Number(match[1]));
    });
  });
}

async function checkServer(target, launcherPath, workingDirectory) {
  const inherited = process.env;
  const options = {
    cwd: workingDirectory,
    env: {
      PATH: inherited.PATH,
      SystemRoot: inherited.SystemRoot,
      WINDIR: inherited.WINDIR,
      TEMP: inherited.TEMP,
      TMP: inherited.TMP,
      BATON_HOST: "127.0.0.1",
      BATON_PORT: "0",
      BATON_STATUS: "active",
      BATON_GATEWAY_URL: "",
    },
    stdio: ["ignore", "pipe", "pipe"],
  };
  const child =
    target === "x86_64-unknown-linux-gnu"
      ? spawn(launcherPath, ["--port", "0"], options)
      : spawn(inherited.ComSpec ?? "cmd.exe", ["/d", "/c", `call "${launcherPath}" --port 0`], {
          ...options,
          windowsVerbatimArguments: true,
        });
  try {
    const port = await waitForServerPort(child);
    const base = `http://127.0.0.1:${port}`;
    const health = await fetch(`${base}/healthz`);
    assert.equal(health.status, 200, "Packaged Baton health check failed.");
    assert.deepEqual(await health.json(), { status: "ok", service: "baton" });
    const chinese = await fetch(`${base}/`);
    assert.equal(chinese.status, 200, "Packaged Baton Chinese page failed.");
    assert.ok((await chinese.text()).includes("语言"), "Packaged Baton Chinese page is missing its language label.");
    const english = await fetch(`${base}/?lang=en`);
    assert.equal(english.status, 200, "Packaged Baton English page failed.");
    assert.ok((await english.text()).includes("Language"), "Packaged Baton English page is missing its language label.");
  } finally {
    if (child.exitCode === null && child.signalCode === null) {
      await new Promise((resolveExit) => {
        const timeout = setTimeout(resolveExit, 5000);
        child.once("exit", () => {
          clearTimeout(timeout);
          resolveExit();
        });
        if (target === "x86_64-pc-windows-msvc" && child.pid !== undefined) {
          spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
        } else {
          child.kill();
        }
      });
    }
  }
}

export async function acceptDesktop({ target, version, outputDir }) {
  const spec = TARGETS[target];
  assert.ok(spec, "Unsupported desktop acceptance target.");
  assert.equal(
    target === "x86_64-pc-windows-msvc" ? process.platform : "linux",
    process.platform,
    "Desktop acceptance must run on the target platform."
  );
  const archivePath = join(outputDir, spec.asset);
  const archive = readFileSync(archivePath);
  const entries = target === "x86_64-unknown-linux-gnu"
    ? readTarEntries(archive, spec.folder)
    : readZipEntries(archive, spec.folder);
  const packagePath = `${spec.folder}/package.json`;
  const versionPath = `${spec.folder}/VERSION`;
  const iconPath = `${spec.folder}/assets/icon.svg`;
  const launcherPath = `${spec.folder}/${spec.launcher}`;
  const serverPath = `${spec.folder}/src/server.mjs`;
  const clientPath = `${spec.folder}/src/client.mjs`;
  const clientAppPath = `${spec.folder}/src/client-app.mjs`;
  for (const name of [packagePath, versionPath, iconPath, launcherPath, serverPath, clientPath, clientAppPath]) {
    assert.ok(entries.has(name), `Desktop archive is missing ${name}.`);
  }
  const packageJson = JSON.parse(entries.get(packagePath).data.toString("utf8"));
  assert.equal(packageJson.name, "@fongap-labs/baton", "Desktop package identity is invalid.");
  assert.equal(packageJson.version, version, "Desktop package version is invalid.");
  assert.equal(entries.get(versionPath).data.toString("utf8"), `${version}\n`, "Desktop version file is invalid.");
  if (target === "x86_64-unknown-linux-gnu") {
    assert.notEqual(entries.get(launcherPath).mode & 0o111, 0, "Linux desktop launcher is not executable.");
  }
  const launcher = entries.get(launcherPath).data.toString("utf8").replaceAll("\\", "/");
  assert.ok(launcher.includes("src/server.mjs"), "Desktop launcher does not point to the packaged server.");
  const extractedRoot = mkdtempSync(join(outputDir, ".baton-desktop-acceptance-"));
  try {
    for (const [name, entry] of entries) {
      const relativeName = name.slice(spec.folder.length + 1);
      const destination = resolve(extractedRoot, spec.folder, relativeName);
      const root = resolve(extractedRoot, spec.folder);
      const relativeDestination = relative(root, destination);
      assert.ok(
        !isAbsolute(relativeDestination) &&
          relativeDestination !== ".." &&
          !relativeDestination.startsWith(`..${sep}`),
        "Desktop archive path escaped its extraction root."
      );
      mkdirSync(dirname(destination), { recursive: true });
      writeFileSync(destination, entry.data);
      if (target === "x86_64-unknown-linux-gnu") chmodSync(destination, entry.mode & 0o777);
    }
    await checkServer(target, join(extractedRoot, launcherPath), join(extractedRoot, spec.folder));
  } finally {
    rmSync(extractedRoot, { recursive: true, force: true });
  }
  return Object.freeze({ asset: spec.asset, target });
}

async function main() {
  const options = parseDesktopBuildArgs(process.argv.slice(2));
  const result = await acceptDesktop(options);
  process.stdout.write(`Desktop acceptance passed for ${result.target} (${result.asset}).\n`);
}

const isMain = process.argv[1] !== undefined && resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMain) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(65);
  });
}
