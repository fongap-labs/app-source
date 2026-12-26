import assert from "node:assert/strict";
import { test } from "node:test";
import { exportConfigUrl, fetchDiagnostics, fetchUsage } from "../dist/api.js";

test("usage, diagnostics and export endpoints are exposed with period/group options", async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (path, options) => {
    calls.push(`${options.method} ${path}`);
    return { ok: true, status: 200, json: async () => ({}) };
  };
  try {
    await fetchUsage("today", "client");
    await fetchUsage("30d", "model");
    await fetchDiagnostics();
    assert.equal(exportConfigUrl(), "/api/config/export");
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(calls, [
    "GET /api/usage?period=today&group=client",
    "GET /api/usage?period=30d&group=model",
    "GET /api/diagnostics",
  ]);
});
