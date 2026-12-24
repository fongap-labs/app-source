export const CORE_CAPABILITIES = Object.freeze([
  "entitlements",
  "api-gateway",
  "smart-routing",
  "agent-access",
  "conversation-masking",
  "client-ui",
]);

const CAPABILITIES = new Set(CORE_CAPABILITIES);
const GRANTING_STATUSES = new Set(["active", "trialing"]);

export function definePlan(plan) {
  if (plan === null || typeof plan !== "object") {
    throw new TypeError("Plan must be an object.");
  }
  const { id, capabilities } = plan;
  if (typeof id !== "string" || id.trim() === "") {
    throw new TypeError("Plan id must be a non-empty string.");
  }
  if (!Array.isArray(capabilities)) {
    throw new TypeError(`Plan ${id} must declare a capabilities array.`);
  }
  const normalized = [];
  for (const capability of capabilities) {
    if (!CAPABILITIES.has(capability)) {
      throw new RangeError(`Plan ${id} declares an unknown capability: ${String(capability)}.`);
    }
    if (!normalized.includes(capability)) {
      normalized.push(capability);
    }
  }
  return Object.freeze({ id, capabilities: Object.freeze(normalized) });
}

export function resolveEntitlements(member, plans) {
  if (member === null || typeof member !== "object") {
    return Object.freeze([]);
  }
  if (!GRANTING_STATUSES.has(member.status)) {
    return Object.freeze([]);
  }
  if (
    typeof member.planId !== "string" ||
    plans === null ||
    typeof plans !== "object" ||
    !Object.hasOwn(plans, member.planId)
  ) {
    return Object.freeze([]);
  }
  const plan = definePlan(plans[member.planId]);
  if (plan.id !== member.planId) {
    throw new RangeError(
      `Plan entry ${member.planId} declares a mismatched id: ${plan.id}.`
    );
  }
  return plan.capabilities;
}
