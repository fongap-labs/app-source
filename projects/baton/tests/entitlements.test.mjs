import assert from "node:assert/strict";
import { test } from "node:test";
import {
  CORE_CAPABILITIES,
  definePlan,
  resolveEntitlements,
} from "../src/entitlements.mjs";

const plans = Object.fromEntries(
  [
    definePlan({ id: "free", capabilities: [] }),
    definePlan({
      id: "pro",
      capabilities: ["api-gateway", "smart-routing", "conversation-masking", "api-gateway"],
    }),
    definePlan({ id: "team", capabilities: CORE_CAPABILITIES }),
  ].map((plan) => [plan.id, plan])
);

test("active and trialing members receive their normalized plan capabilities", () => {
  assert.deepEqual([...resolveEntitlements({ status: "active", planId: "pro" }, plans)], [
    "api-gateway",
    "smart-routing",
    "conversation-masking",
  ]);
  assert.deepEqual(
    [...resolveEntitlements({ status: "trialing", planId: "team" }, plans)],
    [...CORE_CAPABILITIES]
  );
  assert.deepEqual([...resolveEntitlements({ status: "active", planId: "free" }, plans)], []);
});

test("non-granting statuses, missing members and unknown plans receive nothing", () => {
  for (const status of ["past_due", "canceled", "expired", "unknown"]) {
    assert.deepEqual([...resolveEntitlements({ status, planId: "team" }, plans)], []);
  }
  assert.deepEqual([...resolveEntitlements(null, plans)], []);
  assert.deepEqual([...resolveEntitlements({ planId: "team" }, plans)], []);
  assert.deepEqual([...resolveEntitlements({ status: "active", planId: "missing" }, plans)], []);
  assert.deepEqual(
    [...resolveEntitlements({ status: "active", planId: "toString" }, plans)],
    []
  );
});

test("entitlements are immutable and unknown capabilities fail closed", () => {
  const resolved = resolveEntitlements({ status: "active", planId: "team" }, plans);
  assert.ok(Object.isFrozen(resolved));
  assert.throws(
    () => definePlan({ id: "broken", capabilities: ["not-a-baton-capability"] }),
    /unknown capability/
  );
  assert.throws(
    () =>
      resolveEntitlements(
        { status: "active", planId: "broken" },
        { broken: { id: "broken", capabilities: ["not-a-baton-capability"] } }
      ),
    /unknown capability/
  );
  assert.throws(
    () =>
      resolveEntitlements(
        { status: "active", planId: "pro" },
        { pro: { id: "other", capabilities: ["api-gateway"] } }
      ),
    /mismatched id/
  );
});
