import assert from "node:assert/strict";
import { test } from "node:test";
import {
  createProvider,
  deleteProvider,
  deleteProviderKey,
  duplicateProvider,
  fetchPresets,
  fetchProviders,
  testProvider,
  testProviderDraft,
  updateProvider,
} from "../dist/api.js";

test("provider management API covers presets, CRUD, keys and upstream tests", async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (path, options) => {
    calls.push(`${options.method} ${path}`);
    return { ok: true, status: 200, json: async () => ({ presets: [], providers: [] }) };
  };
  try {
    await fetchPresets();
    await fetchProviders();
    await createProvider({ id: "demo" });
    await updateProvider("demo", { enabled: false });
    await duplicateProvider("demo", "demo-copy");
    await testProviderDraft({ id: "draft" });
    await testProvider("demo");
    await deleteProviderKey("demo");
    await deleteProvider("demo");
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(calls, [
    "GET /api/presets",
    "GET /api/providers",
    "POST /api/providers",
    "PUT /api/providers/demo",
    "POST /api/providers/demo/duplicate",
    "POST /api/providers/test",
    "POST /api/providers/demo/test",
    "DELETE /api/providers/demo/key",
    "DELETE /api/providers/demo",
  ]);
});
