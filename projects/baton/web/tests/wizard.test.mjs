import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { openDefaultBrowser, startWizardServer } from "../../scripts/installer-wizard.mjs";
import { desktopBinaryName } from "../../scripts/desktop-install.mjs";

const productRoot = fileURLToPath(new URL("../..", import.meta.url));

function tempRoot(prefix) {
  const base = join(productRoot, "target");
  mkdirSync(base, { recursive: true });
  return mkdtempSync(join(base, `${prefix}-`));
}

test("installer wizard serves a token-protected local page and runs install/uninstall", async () => {
  const root = tempRoot("baton-wizard");
  const source = join(root, "source");
  mkdirSync(join(source, "bin"), { recursive: true });
  writeFileSync(join(source, "VERSION"), "0.1.0\n");
  const binaryName = desktopBinaryName();
  writeFileSync(join(source, "bin", binaryName), "binary-bytes");
  const installDir = join(root, "install");
  const dataDir = join(root, "data");
  const calls = [];
  const fakeRun = (binary, args) => {
    calls.push({ binary, args });
    return { status: 0, stdout: "", stderr: "" };
  };
  const wizard = await startWizardServer({
    port: 0,
    env: process.env,
    sourceDir: source,
    installDir,
    dataDir,
    run: fakeRun,
  });
  const base = `http://127.0.0.1:${wizard.server.address().port}`;
  try {
    const deniedPage = await fetch(`${base}/`);
    assert.equal(deniedPage.status, 403);

    const page = await fetch(wizard.url);
    assert.equal(page.status, 200);
    assert.match(page.headers.get("content-security-policy") || "", /script-src 'nonce-/);
    const html = await page.text();
    assert.match(html, /Baton 安装向导/);
    assert.match(html, /sourceDir/);

    const forbidden = await fetch(`${base}/api/install`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ sourceDir: source }),
    });
    assert.equal(forbidden.status, 403);

    const wrongType = await fetch(`${base}/api/install`, {
      method: "POST",
      headers: { "content-type": "text/plain", "x-wizard-token": wizard.token },
      body: "{}",
    });
    assert.equal(wrongType.status, 415);

    const headers = { "content-type": "application/json", "x-wizard-token": wizard.token };
    const installResponse = await fetch(`${base}/api/install`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        sourceDir: source,
        installDir,
        dataDir,
        autostart: true,
      }),
    });
    assert.equal(installResponse.status, 200);
    const installed = await installResponse.json();
    assert.equal(installed.ok, true);
    assert.equal(installed.result.version, "0.1.0");
    assert.equal(installed.result.autostart, true);
    assert.ok(existsSync(installed.result.binaryPath));
    assert.equal(calls[0].args.join(" "), "--install-autostart");

    mkdirSync(dataDir, { recursive: true });
    writeFileSync(join(dataDir, "ledger.json"), "{}");
    const keepResponse = await fetch(`${base}/api/uninstall`, {
      method: "POST",
      headers,
      body: JSON.stringify({ installDir, dataDir, purgeData: false }),
    });
    const kept = await keepResponse.json();
    assert.equal(kept.ok, true);
    assert.equal(kept.result.purged, false);
    assert.ok(existsSync(join(dataDir, "ledger.json")));

    const reinstall = await fetch(`${base}/api/install`, {
      method: "POST",
      headers,
      body: JSON.stringify({ sourceDir: source, installDir, dataDir }),
    });
    assert.equal(reinstall.status, 200);
    const purgeResponse = await fetch(`${base}/api/uninstall`, {
      method: "POST",
      headers,
      body: JSON.stringify({ installDir, dataDir, purgeData: true }),
    });
    const purged = await purgeResponse.json();
    assert.equal(purged.ok, true);
    assert.equal(purged.result.purged, true);
    assert.equal(existsSync(dataDir), false);

    const badResponse = await fetch(`${base}/api/install`, {
      method: "POST",
      headers,
      body: JSON.stringify({ sourceDir: "" }),
    });
    assert.equal(badResponse.status, 400);
    const bad = await badResponse.json();
    assert.equal(bad.ok, false);
  } finally {
    await wizard.close();
    rmSync(root, { recursive: true, force: true });
  }
});

test("wizard browser launcher uses platform commands", () => {
  const calls = [];
  const fakeSpawn = (command, args, options) => {
    calls.push({ command, args, options });
    return { on() {}, unref() {} };
  };
  openDefaultBrowser("http://127.0.0.1:1/?token=x", "win32", fakeSpawn);
  openDefaultBrowser("http://127.0.0.1:1/?token=x", "darwin", fakeSpawn);
  openDefaultBrowser("http://127.0.0.1:1/?token=x", "linux", fakeSpawn);
  assert.equal(calls[0].command, "cmd");
  assert.equal(calls[0].args[0], "/c");
  assert.equal(calls[1].command, "open");
  assert.equal(calls[2].command, "xdg-open");
  assert.equal(calls[0].options.detached, true);
});
