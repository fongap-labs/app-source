import { handleGatewayRequest } from "./gateway.mjs";

const DEFAULT_TIMEOUT_MS = 30_000;
const MAX_TIMEOUT_MS = 120_000;
const FORBIDDEN_HEADERS = new Set([
  "host",
  "connection",
  "content-length",
  "transfer-encoding",
  "upgrade",
]);

function isRecord(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function normalizeBaseUrl(value) {
  if (typeof value !== "string" || value.trim() === "") {
    throw new TypeError("Upstream baseUrl must be a non-empty string.");
  }
  let url;
  try {
    url = new URL(value);
  } catch {
    throw new TypeError(`Upstream baseUrl is invalid: ${value}.`);
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new RangeError("Upstream baseUrl must use http or https.");
  }
  if (url.username !== "" || url.password !== "") {
    throw new RangeError("Upstream baseUrl must not embed credentials.");
  }
  if (url.search !== "" || url.hash !== "") {
    throw new RangeError("Upstream baseUrl must not include query or fragment.");
  }
  const path = url.pathname.replace(/\/+$/, "");
  return `${url.origin}${path}`;
}

function normalizeHeaders(value) {
  if (!isRecord(value)) {
    throw new TypeError("Upstream headers must be an object.");
  }
  const headers = {};
  for (const [name, headerValue] of Object.entries(value)) {
    const lowered = name.toLowerCase();
    if (!/^[a-z0-9-]+$/.test(lowered) || FORBIDDEN_HEADERS.has(lowered)) {
      throw new RangeError(`Upstream header is not allowed: ${name}.`);
    }
    if (typeof headerValue !== "string" || /[\r\n]/.test(headerValue)) {
      throw new TypeError(`Upstream header value is invalid: ${name}.`);
    }
    headers[lowered] = headerValue;
  }
  if (!Object.hasOwn(headers, "content-type")) {
    headers["content-type"] = "application/json";
  }
  if (!Object.hasOwn(headers, "accept")) {
    headers.accept = "application/json";
  }
  return Object.freeze(headers);
}

export function defineUpstream(upstream) {
  if (!isRecord(upstream)) {
    throw new TypeError("Upstream must be an object.");
  }
  const baseUrl = normalizeBaseUrl(upstream.baseUrl);
  const headers = normalizeHeaders(upstream.headers ?? {});
  const timeoutMs = upstream.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  if (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > MAX_TIMEOUT_MS) {
    throw new RangeError(`Upstream timeoutMs must be an integer between 1 and ${MAX_TIMEOUT_MS}.`);
  }
  return Object.freeze({ baseUrl, headers, timeoutMs });
}

function rejected(status, code, message, attempts) {
  return Object.freeze({
    status,
    decision: "reject",
    error: Object.freeze({ code, message }),
    attempts: Object.freeze(attempts.map((attempt) => Object.freeze(attempt))),
  });
}

function parseBody(text, contentType) {
  if (text === "") {
    return "";
  }
  const trimmed = text.trim();
  if (
    contentType.includes("application/json") ||
    trimmed.startsWith("{") ||
    trimmed.startsWith("[")
  ) {
    try {
      return JSON.parse(text);
    } catch {
      return text;
    }
  }
  return text;
}

export async function forwardGatewayRequest({
  request,
  member,
  plans,
  providers,
  upstreams,
  masker,
  fetchImpl = globalThis.fetch,
} = {}) {
  const routed = handleGatewayRequest({ request, member, plans, providers, masker });
  if (routed.decision !== "forward") {
    return routed;
  }
  if (!isRecord(upstreams)) {
    throw new TypeError("Upstreams must be an object keyed by provider id.");
  }
  if (typeof fetchImpl !== "function") {
    throw new TypeError("fetchImpl must be a function.");
  }

  const attempts = [];
  const candidates = [routed.target.primary, ...routed.target.fallbacks];
  for (const providerId of candidates) {
    if (!Object.hasOwn(upstreams, providerId)) {
      attempts.push({ provider: providerId, outcome: "unconfigured" });
      continue;
    }
    const upstream = defineUpstream(upstreams[providerId]);
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), upstream.timeoutMs);
    let response;
    try {
      response = await fetchImpl(`${upstream.baseUrl}${routed.path}`, {
        method: "POST",
        headers: upstream.headers,
        body: JSON.stringify(routed.payload),
        signal: controller.signal,
        redirect: "manual",
      });
      if (response.status === 429 || response.status >= 500) {
        attempts.push({ provider: providerId, outcome: `status-${response.status}` });
        await response.body?.cancel().catch(() => {});
        continue;
      }
      const contentType = response.headers.get("content-type") ?? "application/json";
      const raw = await response.text();
      const parsed = parseBody(raw, contentType);
      const body = masker === undefined ? parsed : masker.unmaskValue(parsed);
      return Object.freeze({
        status: response.status,
        decision: "forwarded",
        provider: providerId,
        path: routed.path,
        contentType,
        body,
        attempts: Object.freeze(attempts.map((attempt) => Object.freeze(attempt))),
      });
    } catch (error) {
      const timedOut = error?.name === "AbortError";
      attempts.push({ provider: providerId, outcome: timedOut ? "timeout" : "network-error" });
      continue;
    } finally {
      clearTimeout(timer);
    }
  }
  return rejected(502, "upstream-unavailable", "No configured upstream succeeded.", attempts);
}
