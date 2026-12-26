import assert from "node:assert/strict";
import { test } from "node:test";
import {
  ApiError,
  fetchConfig,
  fetchConfigStatus,
  restartGateway,
  restoreConfig,
  saveConfig,
  validateConfig,
} from "../dist/api.js";

test("config management API covers read, validate, save, restore, status and restart", async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (path, options) => {
    calls.push({ path, options });
    return {
      ok: true,
      status: 200,
      json: async () => ({ ok: true }),
    };
  };
  try {
    await fetchConfig();
    await fetchConfigStatus();
    await validateConfig({ schema_version: 1 });
    await saveConfig({ schema_version: 1 }, 3);
    await restoreConfig();
    await restartGateway();
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(
    calls.map((call) => `${call.options.method} ${call.path}`),
    [
      "GET /api/config",
      "GET /api/config/status",
      "POST /api/config/validate",
      "PUT /api/config",
      "POST /api/config/restore",
      "POST /api/restart",
    ],
  );
  assert.equal(calls[3].options.body, JSON.stringify({ schema_version: 1, baseRevision: 3 }));
  for (const call of calls.slice(2)) {
    assert.equal(call.options.headers["X-Baton-CSRF"], "1");
  }
});

test("config API surfaces server error codes", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () => ({
    ok: false,
    status: 409,
    json: async () => ({ code: "CONFIG_CONFLICT" }),
  });
  try {
    await assert.rejects(
      () => saveConfig({ schema_version: 1 }),
      (error) => error instanceof ApiError && error.code === "CONFIG_CONFLICT" && error.status === 409,
    );
  } finally {
    globalThis.fetch = originalFetch;
  }
});
