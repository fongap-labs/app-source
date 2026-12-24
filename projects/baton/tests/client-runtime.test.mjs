import assert from "node:assert/strict";
import { test } from "node:test";
import {
  agentErrorKey,
  createCopyFeedback,
  formatEnvLines,
  nextThemeChoice,
  resolveThemeChoice,
  resolveView,
  routeErrorKey,
  translateFromMessages,
} from "../src/client-app.mjs";

test("runtime translator interpolates and falls back safely before state loads", () => {
  const messages = { "app.name": "Baton", "route.primary": "主路由：{provider}" };
  assert.equal(translateFromMessages(messages, "app.name"), "Baton");
  assert.equal(translateFromMessages(messages, "route.primary", { provider: "primary" }), "主路由：primary");
  assert.equal(translateFromMessages(messages, "route.primary"), "主路由：{provider}");
  assert.equal(translateFromMessages(messages, "missing.key"), "missing.key");
  assert.equal(translateFromMessages(null, "app.name"), "app.name");
});

test("runtime theme choices resolve system preference and cycle consistently", () => {
  assert.equal(resolveThemeChoice("system", true), "dark");
  assert.equal(resolveThemeChoice("system", false), "light");
  assert.equal(resolveThemeChoice("light", true), "light");
  assert.equal(resolveThemeChoice("dark", false), "dark");
  assert.equal(nextThemeChoice("system"), "light");
  assert.equal(nextThemeChoice("light"), "dark");
  assert.equal(nextThemeChoice("dark"), "system");
  assert.equal(nextThemeChoice("unknown"), "system");
});

test("runtime maps views and API error codes deterministically", () => {
  const views = ["overview", "routing", "masking"];
  assert.equal(resolveView(views, "routing"), "routing");
  assert.equal(resolveView(views, "unknown"), "overview");
  assert.equal(resolveView([], "masking"), "overview");
  assert.equal(routeErrorKey("gateway_not_configured"), "routing.noGateway");
  assert.equal(routeErrorKey("invalid_model"), "common.requestFailed");
  assert.equal(agentErrorKey("gateway_url_not_configured"), "agents.noGateway");
  assert.equal(agentErrorKey("invalid_gateway_url"), "agents.invalidGateway");
  assert.equal(agentErrorKey("request_failed"), "common.requestFailed");
  assert.equal(
    formatEnvLines({ OPENAI_BASE_URL: "http://127.0.0.1:8787/v1", OPENAI_API_KEY: "baton-local" }),
    "OPENAI_BASE_URL=http://127.0.0.1:8787/v1\nOPENAI_API_KEY=baton-local"
  );
});

test("copy feedback keeps the original label across repeated clicks and clears earlier timers", async () => {
  const button = { textContent: "复制" };
  const timers = new Map();
  const cleared = [];
  let nextTimer = 0;
  const labels = { copied: "已复制", copyFailed: "复制失败" };
  let attempts = 0;
  const feedback = createCopyFeedback({
    writeText: async () => {
      attempts += 1;
      if (attempts === 3) throw new Error("denied");
    },
    setTimeoutFn: (fn, ms) => {
      assert.equal(ms, 1500);
      const id = ++nextTimer;
      timers.set(id, fn);
      return id;
    },
    clearTimeoutFn: (id) => {
      cleared.push(id);
      timers.delete(id);
    },
  });
  await feedback.copy(button, "text", labels);
  assert.equal(button.textContent, "已复制");
  await feedback.copy(button, "text", labels);
  assert.deepEqual(cleared, [1]);
  assert.equal(button.textContent, "已复制");
  timers.get(2)();
  assert.equal(button.textContent, "复制");
  await feedback.copy(button, "text", labels);
  assert.equal(button.textContent, "复制失败");
  timers.get(3)();
  assert.equal(button.textContent, "复制");
});
