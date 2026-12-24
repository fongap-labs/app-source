import assert from "node:assert/strict";
import { test } from "node:test";
import { definePlan, resolveEntitlements } from "../src/entitlements.mjs";
import { defineProvider, planRoute, ROUTING_CAPABILITY } from "../src/routing.mjs";

const plans = {
  free: definePlan({ id: "free", capabilities: [] }),
  pro: definePlan({ id: "pro", capabilities: ["api-gateway", ROUTING_CAPABILITY] }),
};

const providers = [
  {
    id: "primary",
    models: ["claude-sonnet", "gpt-5"],
    priority: 10,
    weight: 10,
    remainingQuota: 100,
  },
  {
    id: "secondary",
    models: ["claude-sonnet"],
    priority: 10,
    weight: 50,
    remainingQuota: null,
  },
  {
    id: "backup",
    models: ["claude-sonnet"],
    priority: 20,
    weight: 100,
    remainingQuota: 5,
    health: "degraded",
  },
  {
    id: "disabled",
    models: ["claude-sonnet"],
    priority: 1,
    enabled: false,
  },
  {
    id: "down",
    models: ["claude-sonnet"],
    priority: 1,
    health: "down",
  },
  {
    id: "exhausted",
    models: ["claude-sonnet"],
    priority: 1,
    remainingQuota: 0,
  },
  {
    id: "other-model",
    models: ["gemini-pro"],
    priority: 1,
  },
];

test("members without smart-routing entitlement are denied", () => {
  const denied = planRoute({
    member: { status: "active", planId: "free" },
    plans,
    providers,
    model: "claude-sonnet",
  });
  assert.deepEqual(denied, {
    decision: "deny",
    reason: "missing-entitlement",
    model: "claude-sonnet",
  });
  assert.ok(Object.isFrozen(denied));
  assert.deepEqual(
    [...resolveEntitlements({ status: "active", planId: "pro" }, plans)],
    ["api-gateway", ROUTING_CAPABILITY]
  );
});

test("eligible providers are ordered by priority, health, weight and id with fallbacks", () => {
  const routed = planRoute({
    member: { status: "active", planId: "pro" },
    plans,
    providers,
    model: "claude-sonnet",
  });
  assert.equal(routed.decision, "route");
  assert.equal(routed.primary, "secondary");
  assert.deepEqual(routed.fallbacks, ["primary", "backup"]);
  assert.deepEqual(
    routed.candidates.map((candidate) => candidate.id),
    ["secondary", "primary", "backup"]
  );
  assert.ok(Object.isFrozen(routed));
  assert.ok(Object.isFrozen(routed.fallbacks));
  assert.ok(Object.isFrozen(routed.candidates));
  assert.ok(Object.isFrozen(routed.candidates[0]));
});

test("priority wins before health and weight, and ids break ties deterministically", () => {
  const routed = planRoute({
    member: { status: "trialing", planId: "pro" },
    plans,
    providers: [
      { id: "z", models: ["m"], priority: 5, weight: 10 },
      { id: "a", models: ["m"], priority: 5, weight: 10 },
      { id: "degraded", models: ["m"], priority: 5, weight: 99, health: "degraded" },
      { id: "lower", models: ["m"], priority: 9, weight: 1000 },
    ],
    model: "m",
  });
  assert.equal(routed.primary, "a");
  assert.deepEqual(routed.fallbacks, ["z", "degraded", "lower"]);
});

test("no eligible provider denies without inventing a route", () => {
  const routed = planRoute({
    member: { status: "active", planId: "pro" },
    plans,
    providers: providers.filter((provider) =>
      ["disabled", "down", "exhausted", "other-model"].includes(provider.id)
    ),
    model: "claude-sonnet",
  });
  assert.deepEqual(routed, {
    decision: "deny",
    reason: "no-available-provider",
    model: "claude-sonnet",
  });
  assert.ok(Object.isFrozen(routed));
});

test("provider and request definitions fail closed on invalid input", () => {
  assert.throws(() => defineProvider(null), /Provider must be an object/);
  assert.throws(() => defineProvider({ id: "x", models: [] }), /at least one model/);
  assert.throws(
    () => defineProvider({ id: "x", models: ["m"], priority: -1 }),
    /priority must be an integer/
  );
  assert.throws(
    () => defineProvider({ id: "x", models: ["m"], weight: 0 }),
    /weight must be an integer/
  );
  assert.throws(
    () => defineProvider({ id: "x", models: ["m"], health: "unknown" }),
    /unknown health state/
  );
  assert.throws(
    () => defineProvider({ id: "x", models: ["m"], remainingQuota: -1 }),
    /remainingQuota/
  );
  assert.throws(
    () =>
      planRoute({
        member: { status: "active", planId: "pro" },
        plans,
        providers: "all",
        model: "m",
      }),
    /Providers must be an array/
  );
  assert.throws(
    () =>
      planRoute({
        member: { status: "active", planId: "pro" },
        plans,
        providers: [],
        model: "",
      }),
    /Requested model/
  );
  assert.throws(
    () =>
      planRoute({
        member: { status: "active", planId: "pro" },
        plans: { pro: { id: "pro", capabilities: ["not-a-capability"] } },
        providers: [],
        model: "m",
      }),
    /unknown capability/
  );
});
