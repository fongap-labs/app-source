import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { createBatonServer, parseServerArgs } from "../src/server.mjs";

const serverEntry = fileURLToPath(new URL("../src/server.mjs", import.meta.url));

test("server arguments require a port and enforce loopback hosts", () => {
  assert.deepEqual(parseServerArgs(["--port", "8787"], {}), { host: "127.0.0.1", port: 8787 });
  assert.deepEqual(parseServerArgs([], { BATON_PORT: "9000", BATON_HOST: "localhost" }), {
    host: "localhost",
    port: 9000,
  });
  assert.deepEqual(parseServerArgs(["--port", "0", "--host", "::1"], {}), {
    host: "::1",
    port: 0,
  });
  assert.throws(() => parseServerArgs([], {}), /Port is required/);
  assert.throws(() => parseServerArgs(["--port", "abc"], {}), /integer between 0 and 65535/);
  assert.throws(() => parseServerArgs(["--port", "70000"], {}), /integer between 0 and 65535/);
  assert.throws(() => parseServerArgs(["--host", "0.0.0.0", "--port", "1"], {}), /loopback/);
  assert.throws(() => parseServerArgs(["--unknown"], {}), /Unknown server argument/);
});

test("serves client HTML, icon, health check and structured errors over loopback", async () => {
  const server = createBatonServer({ status: "active", gatewayUrl: "http://127.0.0.1:8787" });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;
  try {
    const home = await fetch(`${base}/`);
    assert.equal(home.status, 200);
    assert.match(home.headers.get("content-type"), /^text\/html/);
    assert.equal(home.headers.get("x-content-type-options"), "nosniff");
    assert.match(home.headers.get("content-security-policy"), /default-src 'none'/);
    const html = await home.text();
    assert.match(html, /<html lang="zh-CN">/);
    assert.ok(html.includes("智能 AI 权益网关"));
    assert.ok(html.includes("http://127.0.0.1:8787"));

    const english = await fetch(`${base}/?lang=en`);
    assert.match(await english.text(), /<html lang="en">/);

    const icon = await fetch(`${base}/icon.svg`);
    assert.equal(icon.status, 200);
    assert.equal(icon.headers.get("content-type"), "image/svg+xml");
    assert.ok((await icon.text()).includes("<svg"));

    const health = await fetch(`${base}/healthz`);
    assert.equal(health.status, 200);
    assert.deepEqual(await health.json(), { status: "ok", service: "baton" });

    const missing = await fetch(`${base}/missing`);
    assert.equal(missing.status, 404);
    assert.deepEqual(await missing.json(), { error: "not_found" });

    const rejected = await fetch(`${base}/`, { method: "POST" });
    assert.equal(rejected.status, 405);
    assert.equal(rejected.headers.get("allow"), "GET, HEAD");

    const head = await fetch(`${base}/healthz`, { method: "HEAD" });
    assert.equal(head.status, 200);
    assert.equal(await head.text(), "");
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test("CLI entrypoint listens on an ephemeral loopback port and answers health checks", { timeout: 15000 }, async () => {
  const child = spawn(process.execPath, [serverEntry, "--port", "0"], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  try {
    const url = await new Promise((resolve, reject) => {
      let output = "";
      const timer = setTimeout(() => reject(new Error("server startup timed out")), 10000);
      child.stdout.on("data", (chunk) => {
        output += chunk.toString();
        const match = output.match(/Baton listening on (http:\/\/127\.0\.0\.1:\d+)/);
        if (match) {
          clearTimeout(timer);
          resolve(match[1]);
        }
      });
      child.once("exit", (code) => {
        clearTimeout(timer);
        reject(new Error(`server exited early with code ${code}`));
      });
    });
    const response = await fetch(`${url}/healthz`);
    assert.deepEqual(await response.json(), { status: "ok", service: "baton" });
    const page = await fetch(`${url}/`);
    assert.equal(page.status, 200);
  } finally {
    child.kill();
  }
});
