import { resolveEntitlements } from "./entitlements.mjs";

export const ROUTING_CAPABILITY = "smart-routing";

const HEALTH_RANK = Object.freeze({ healthy: 0, degraded: 1 });
const HEALTH_STATES = new Set(["healthy", "degraded", "down"]);

function nonEmptyString(value, label) {
  if (typeof value !== "string" || value.trim() === "") {
    throw new TypeError(`${label} must be a non-empty string.`);
  }
  return value;
}

function integerAtLeast(value, minimum, label) {
  if (!Number.isInteger(value) || value < minimum) {
    throw new RangeError(`${label} must be an integer >= ${minimum}.`);
  }
  return value;
}

export function defineProvider(provider) {
  if (provider === null || typeof provider !== "object" || Array.isArray(provider)) {
    throw new TypeError("Provider must be an object.");
  }
  const id = nonEmptyString(provider.id, "Provider id");
  if (!Array.isArray(provider.models)) {
    throw new TypeError(`Provider ${id} must declare a models array.`);
  }
  const models = [];
  for (const model of provider.models) {
    if (typeof model !== "string" || model.trim() === "") {
      throw new TypeError(`Provider ${id} models must be non-empty strings.`);
    }
    if (!models.includes(model)) {
      models.push(model);
    }
  }
  if (models.length === 0) {
    throw new RangeError(`Provider ${id} must expose at least one model.`);
  }
  const priority = integerAtLeast(provider.priority ?? 100, 0, `Provider ${id} priority`);
  const weight = integerAtLeast(provider.weight ?? 1, 1, `Provider ${id} weight`);
  const health = provider.health ?? "healthy";
  if (!HEALTH_STATES.has(health)) {
    throw new RangeError(`Provider ${id} has an unknown health state: ${String(health)}.`);
  }
  const enabled = provider.enabled ?? true;
  if (typeof enabled !== "boolean") {
    throw new TypeError(`Provider ${id} enabled must be a boolean.`);
  }
  const remainingQuota = provider.remainingQuota ?? null;
  if (
    remainingQuota !== null &&
    (typeof remainingQuota !== "number" || !Number.isFinite(remainingQuota) || remainingQuota < 0)
  ) {
    throw new RangeError(`Provider ${id} remainingQuota must be null or a non-negative number.`);
  }
  return Object.freeze({
    id,
    models: Object.freeze(models),
    priority,
    weight,
    health,
    enabled,
    remainingQuota,
  });
}

function isEligible(provider, model) {
  return (
    provider.enabled &&
    provider.health !== "down" &&
    (provider.remainingQuota === null || provider.remainingQuota > 0) &&
    provider.models.includes(model)
  );
}

function compareProviders(left, right) {
  return (
    left.priority - right.priority ||
    HEALTH_RANK[left.health] - HEALTH_RANK[right.health] ||
    right.weight - left.weight ||
    left.id.localeCompare(right.id)
  );
}

export function planRoute({ member, plans, providers, model } = {}) {
  nonEmptyString(model, "Requested model");
  if (!Array.isArray(providers)) {
    throw new TypeError("Providers must be an array.");
  }
  const entitlements = resolveEntitlements(member, plans);
  if (!entitlements.includes(ROUTING_CAPABILITY)) {
    return Object.freeze({
      decision: "deny",
      reason: "missing-entitlement",
      model,
    });
  }

  const eligible = providers
    .map((provider) => defineProvider(provider))
    .filter((provider) => isEligible(provider, model))
    .sort(compareProviders);

  if (eligible.length === 0) {
    return Object.freeze({
      decision: "deny",
      reason: "no-available-provider",
      model,
    });
  }

  return Object.freeze({
    decision: "route",
    model,
    primary: eligible[0].id,
    fallbacks: Object.freeze(eligible.slice(1).map((provider) => provider.id)),
    candidates: Object.freeze(
      eligible.map((provider) =>
        Object.freeze({
          id: provider.id,
          health: provider.health,
          priority: provider.priority,
          weight: provider.weight,
          remainingQuota: provider.remainingQuota,
        })
      )
    ),
  });
}
