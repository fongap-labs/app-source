import assert from "node:assert/strict";
import { test } from "node:test";
import {
  createModel,
  deleteModel,
  discoverModels,
  fetchModels,
  testModel,
  updateModel,
} from "../dist/api.js";

test("model management API covers read, create, update, delete, discover and test", async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (path, options) => {
    calls.push(`${options.method} ${path}`);
    return { ok: true, status: 200, json: async () => ({}) };
  };
  try {
    await fetchModels();
    await createModel({ id: "fast", aliases: ["quick"] });
    await updateModel("fast", { id: "fast", enabled: false });
    await discoverModels("my-api", true);
    await testModel("fast", { probe: false });
    await deleteModel("fast");
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(calls, [
    "GET /api/models",
    "POST /api/models",
    "PUT /api/models/fast",
    "POST /api/models/discover",
    "POST /api/models/fast/test",
    "DELETE /api/models/fast",
  ]);
});
