import assert from "node:assert/strict";
import { test } from "node:test";
import { definePlan } from "../src/entitlements.mjs";
import { handleGatewayRequest, SUPPORTED_PATHS } from "../src/gateway.mjs";

const plans = {
  free: definePlan({ id: "free", capabilities: [] }),
  "gateway-only": definePlan({ id: "gateway-only", capabilities: ["api-gateway"] }),
  pro: definePlan({ id: "pro", capabilities: ["api-gateway", "smart-routing"] }),
};

const providers = [
  { id: "primary", models: ["claude-sonnet"], priority: 10, weight: 10, remainingQuota: 10 },
  { id: "secondary", models: ["claude-sonnet"], priority: 20, weight: 50, remainingQuota: null },
  { id: "down", models: ["claude-sonnet"], priority: 1, health: "down" },
];

const activePro = { status: "active", planId: "pro" };

function chatRequest(overrides = {}) {
  return {
    method: "POST",
    path: "/v1/chat/completions",
    body: {
      model: "claude-sonnet",
      messages: [{ role: "user", content: "hello" }],
      temperature: 0.2,
    },
    ...overrides,
  };
}

test("supported gateway paths cover OpenAI chat and Anthropic messages endpoints", () => {
  assert.deepEqual([...SUPPORTED_PATHS], ["/v1/chat/completions", "/v1/messages"]);
});

test("valid requests with api-gateway and smart-routing are forwarded with route targets", () => {
  const result = handleGatewayRequest({
    request: chatRequest({ path: "/v1/messages" }),
    member: activePro,
    plans,
    providers,
  });
  assert.equal(result.status, 200);
  assert.equal(result.decision, "forward");
  assert.equal(result.path, "/v1/messages");
  assert.equal(result.model, "claude-sonnet");
  assert.equal(result.target.primary, "primary");
  assert.deepEqual(result.target.fallbacks, ["secondary"]);
  assert.equal(result.payload.temperature, 0.2);
  assert.equal(result.payload.messages.length, 1);
  assert.ok(Object.isFrozen(result));
  assert.ok(Object.isFrozen(result.target));
  assert.ok(Object.isFrozen(result.payload));
});

test("gateway masks messages through the provided masker before forwarding", () => {
  const masker = {
    maskMessages(messages) {
      return messages.map((message) => ({
        ...message,
        content: typeof message.content === "string" ? "[masked]" : message.content,
      }));
    },
  };
  const result = handleGatewayRequest({
    request: chatRequest(),
    member: activePro,
    plans,
    providers,
    masker,
  });
  assert.equal(result.status, 200);
  assert.equal(result.payload.messages[0].content, "[masked]");
  assert.throws(
    () =>
      handleGatewayRequest({
        request: chatRequest(),
        member: activePro,
        plans,
        providers,
        masker: {},
      }),
    /Masker must expose maskMessages/
  );
});

test("gateway rejects missing entitlement, invalid method, unknown path and malformed bodies", () => {
  assert.deepEqual(
    handleGatewayRequest({
      request: chatRequest(),
      member: { status: "active", planId: "free" },
      plans,
      providers,
    }),
    {
      status: 403,
      decision: "reject",
      error: { code: "missing-entitlement", message: "Member lacks api-gateway entitlement." },
    }
  );
  assert.deepEqual(
    handleGatewayRequest({
      request: chatRequest({ method: "GET" }),
      member: activePro,
      plans,
      providers,
    }),
    {
      status: 405,
      decision: "reject",
      error: { code: "method-not-allowed", message: "Gateway only accepts POST requests." },
    }
  );
  const notFound = handleGatewayRequest({
    request: chatRequest({ path: "/v1/unknown" }),
    member: activePro,
    plans,
    providers,
  });
  assert.equal(notFound.status, 404);
  assert.equal(notFound.error.code, "not-found");

  for (const body of [
    null,
    "text",
    { messages: [{ role: "user", content: "hi" }] },
    { model: "claude-sonnet", messages: [] },
    { model: "claude-sonnet", messages: [{ role: "", content: "hi" }] },
    { model: "claude-sonnet", messages: [{ role: "user", content: 42 }] },
    { model: "claude-sonnet", messages: [null] },
  ]) {
    const result = handleGatewayRequest({
      request: chatRequest({ body }),
      member: activePro,
      plans,
      providers,
    });
    assert.equal(result.status, 400);
    assert.equal(result.error.code, "invalid-request");
  }
  assert.throws(
    () => handleGatewayRequest({ request: null, member: activePro, plans, providers }),
    /Request must be an object/
  );
});

test("gateway fails closed without smart-routing or an available provider", () => {
  const gatewayOnly = handleGatewayRequest({
    request: chatRequest(),
    member: { status: "active", planId: "gateway-only" },
    plans,
    providers,
  });
  assert.equal(gatewayOnly.status, 403);
  assert.equal(gatewayOnly.error.code, "missing-entitlement");

  const noProvider = handleGatewayRequest({
    request: chatRequest(),
    member: activePro,
    plans,
    providers: [{ id: "down", models: ["claude-sonnet"], health: "down" }],
  });
  assert.equal(noProvider.status, 503);
  assert.equal(noProvider.error.code, "no-available-provider");

  const unavailable = handleGatewayRequest({
    request: chatRequest({ body: { model: "unknown-model", messages: [{ role: "user", content: "hi" }] } }),
    member: activePro,
    plans,
    providers,
  });
  assert.equal(unavailable.status, 503);
  assert.equal(unavailable.error.code, "no-available-provider");
});
