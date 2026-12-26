import assert from "node:assert/strict";
import { test } from "node:test";
import {
  applyWiring,
  fetchWiringConfig,
  fetchWiringDetection,
  restoreWiring,
  verifyWiring,
} from "../dist/api.js";

test("agent wiring API covers detection, config, verify, apply and restore", async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (path, options) => {
    calls.push(`${options.method} ${path}`);
    return { ok: true, status: 200, json: async () => ({}) };
  };
  try {
    await fetchWiringDetection();
    await fetchWiringConfig("delta");
    await verifyWiring("delta");
    await applyWiring("delta");
    await restoreWiring("delta");
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(calls, [
    "GET /api/wiring/detect",
    "POST /api/wiring/config",
    "POST /api/wiring/verify",
    "POST /api/wiring/apply",
    "POST /api/wiring/restore",
  ]);
});
