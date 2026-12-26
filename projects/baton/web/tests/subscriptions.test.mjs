import assert from "node:assert/strict";
import { test } from "node:test";
import {
  cancelSubscriptionLogin,
  fetchSubscriptions,
  fetchSubscriptionLoginStatus,
  fetchSubscriptionProviders,
  startSubscriptionLogin,
  subscriptionAction,
} from "../dist/api.js";

test("subscription API covers providers, login, status, cancel, actions and logout", async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (path, options) => {
    calls.push(`${options.method} ${path}`);
    return { ok: true, status: 200, json: async () => ({}) };
  };
  try {
    await fetchSubscriptionProviders();
    await startSubscriptionLogin("chatgpt-siwc");
    await fetchSubscriptionLoginStatus("state-1");
    await cancelSubscriptionLogin("state-1");
    await fetchSubscriptions();
    await subscriptionAction("acc-1", "validate");
    await subscriptionAction("acc-1", "send-request", { model: "m", prompt: "hi" });
    await subscriptionAction("acc-1", "logout");
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(calls, [
    "GET /api/subscriptions/providers",
    "POST /api/subscriptions/login/start",
    "GET /api/subscriptions/login/status?loginId=state-1",
    "POST /api/subscriptions/login/cancel",
    "GET /api/subscriptions",
    "POST /api/subscriptions/acc-1/validate",
    "POST /api/subscriptions/acc-1/send-request",
    "POST /api/subscriptions/acc-1/logout",
  ]);
});
