import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  desktopBinaryName,
  installDesktop,
  resolveDesktopPaths,
  uninstallDesktop,
} from "../../scripts/desktop-install.mjs";

const productRoot = fileURLToPath(new URL("../..", import.meta.url));

function tempRoot(prefix) {
  const base = join(productRoot, "target");
  mkdirSync(base, { recursive: true });
  return mkdtempSync(join(base, `${prefix}-`));
}

test("desktop install paths follow platform conventions", () => {
  assert.equal(desktopBinaryName("win32"), "baton.exe");
  assert.equal(desktopBinaryName("linux"), "baton");
  const win = resolveDesktopPaths({
    platform: "win32",
    env: { LOCALAPPDATA: "C:\\Profiles\\tester\\AppData\\Local", APPDATA: "C:\\Profiles\\tester\\AppData\\Roaming" },
  });
  assert.match(win.binaryPath, /Programs[\\/]Baton[\\/]bin[\\/]baton\.exe$/);
  assert.match(win.dataDir, /Roaming[\\/]Baton$/);
  const linux = resolveDesktopPaths({
    platform: "linux",
    env: { HOME: "/opt/baton-home", XDG_DATA_HOME: "/opt/baton-home/.local/share" },
  });
  assert.equal(linux.binaryPath, "/opt/baton-home/.local/share/Baton/bin/baton");
  assert.equal(linux.dataDir, "/opt/baton-home/.local/share/Baton");
  const mac = resolveDesktopPaths({ platform: "darwin", env: { HOME: "/opt/baton-home" } });
  assert.equal(mac.binaryPath, "/opt/baton-home/Library/Application Support/Baton/bin/baton");
});

test("install and uninstall preserve data unless purge is requested", () => {
  const root = tempRoot("baton-install");
  try {
    const source = join(root, "source");
    mkdirSync(join(source, "bin"), { recursive: true });
    writeFileSync(join(source, "VERSION"), "0.1.0\n");
    writeFileSync(join(source, "bin", desktopBinaryName()), "binary");
    const installDir = join(root, "install");
    const dataDir = join(root, "data");
    const calls = [];
    const fakeRun = (binary, args) => {
      calls.push({ binary, args });
      return { status: 0, stdout: "", stderr: "" };
    };
    const installed = installDesktop({
      sourceDir: source,
      installDir,
      dataDir,
      configPath: join(root, "config.json"),
      autostart: true,
      run: fakeRun,
    });
    assert.equal(installed.version, "0.1.0");
    assert.ok(existsSync(installed.binaryPath));
    assert.ok(existsSync(installed.manifestPath));
    assert.deepEqual(calls[0].args, [
      "--install-autostart",
      "--config",
      join(root, "config.json"),
    ]);
    const manifest = JSON.parse(readFileSync(installed.manifestPath, "utf8"));
    assert.equal(manifest.autostart, true);

    mkdirSync(dataDir, { recursive: true });
    writeFileSync(join(dataDir, "ledger.json"), "{}");
    const kept = uninstallDesktop({ installDir, dataDir, run: fakeRun });
    assert.equal(kept.removedBinary, true);
    assert.equal(kept.purged, false);
    assert.equal(kept.dataRetained, true);
    assert.ok(existsSync(join(dataDir, "ledger.json")));
    assert.equal(calls[1].args.join(" "), "--uninstall-autostart");

    installDesktop({ sourceDir: source, installDir, dataDir, run: fakeRun });
    const purged = uninstallDesktop({ installDir, dataDir, purgeData: true, run: fakeRun });
    assert.equal(purged.purged, true);
    assert.equal(existsSync(dataDir), false);
    assert.equal(existsSync(installDir), true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("uninstall rejects manifests that escape the install directory", () => {
  const root = tempRoot("baton-install-escape");
  try {
    const installDir = join(root, "install");
    mkdirSync(installDir, { recursive: true });
    writeFileSync(
      join(installDir, ".baton-install.json"),
      JSON.stringify({ schema_version: 1, binary: "../escape.txt", data_dir: join(root, "data") }),
    );
    writeFileSync(join(root, "escape.txt"), "keep");
    assert.throws(() => uninstallDesktop({ installDir }), /escapes the install directory/);
    assert.ok(existsSync(join(root, "escape.txt")));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
