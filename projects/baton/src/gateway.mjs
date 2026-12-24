import { resolveEntitlements } from "./entitlements.mjs";
import { planRoute } from "./routing.mjs";

export const GATEWAY_CAPABILITY = "api-gateway";
export const SUPPORTED_PATHS = Object.freeze(["/v1/chat/completions", "/v1/messages"]);

const SUPPORTED = new Set(SUPPORTED_PATHS);

function isRecord(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function reject(status, code, message) {
  return Object.freeze({
    status,
    decision: "reject",
    error: Object.freeze({ code, message }),
  });
}

function isValidMessage(message) {
  return (
    isRecord(message) &&
    typeof message.role === "string" &&
    message.role.trim() !== "" &&
    (typeof message.content === "string" || Array.isArray(message.content))
  );
}

export function handleGatewayRequest({ request, member, plans, providers, masker } = {}) {
  if (!isRecord(request)) {
    throw new TypeError("Request must be an object.");
  }
  const method = typeof request.method === "string" ? request.method.toUpperCase() : "";
  if (method !== "POST") {
    return reject(405, "method-not-allowed", "Gateway only accepts POST requests.");
  }
  const path = typeof request.path === "string" ? request.path : "";
  if (!SUPPORTED.has(path)) {
    return reject(404, "not-found", `Unsupported gateway path: ${path || "(empty)"}.`);
  }
  const entitlements = resolveEntitlements(member, plans);
  if (!entitlements.includes(GATEWAY_CAPABILITY)) {
    return reject(403, "missing-entitlement", "Member lacks api-gateway entitlement.");
  }
  const body = request.body;
  if (!isRecord(body)) {
    return reject(400, "invalid-request", "Request body must be a JSON object.");
  }
  if (typeof body.model !== "string" || body.model.trim() === "") {
    return reject(400, "invalid-request", "Request body must declare a non-empty model.");
  }
  if (!Array.isArray(body.messages) || body.messages.length === 0) {
    return reject(400, "invalid-request", "Request body must include a non-empty messages array.");
  }
  if (!body.messages.every(isValidMessage)) {
    return reject(
      400,
      "invalid-request",
      "Every message must declare a role and string or array content."
    );
  }
  if (masker !== undefined && typeof masker?.maskMessages !== "function") {
    throw new TypeError("Masker must expose maskMessages(messages).");
  }
  const messages = masker === undefined ? body.messages : masker.maskMessages(body.messages);
  const route = planRoute({ member, plans, providers, model: body.model });
  if (route.decision !== "route") {
    if (route.reason === "missing-entitlement") {
      return reject(403, "missing-entitlement", "Member lacks smart-routing entitlement.");
    }
    return reject(503, "no-available-provider", "No provider is available for the requested model.");
  }
  return Object.freeze({
    status: 200,
    decision: "forward",
    path,
    model: route.model,
    target: Object.freeze({ primary: route.primary, fallbacks: route.fallbacks }),
    payload: Object.freeze({ ...body, messages }),
  });
}
