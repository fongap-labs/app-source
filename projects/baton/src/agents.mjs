const PROTOCOL_ENV = Object.freeze({
  openai: (base, key) => ({ OPENAI_BASE_URL: `${base}/v1`, OPENAI_API_KEY: key }),
  anthropic: (base, key) => ({ ANTHROPIC_BASE_URL: base, ANTHROPIC_API_KEY: key }),
  gemini: (base, key) => ({ GOOGLE_GEMINI_BASE_URL: base, GEMINI_API_KEY: key }),
});

export const AGENT_PROTOCOLS = Object.freeze(Object.keys(PROTOCOL_ENV));

const LOOPBACK_HOSTS = new Set(["localhost", "127.0.0.1", "[::1]", "::1"]);

function normalizeLoopbackBaseUrl(value) {
  if (typeof value !== "string" || value.trim() === "") {
    throw new TypeError("Gateway URL must be a non-empty string.");
  }
  let url;
  try {
    url = new URL(value);
  } catch {
    throw new TypeError(`Gateway URL is invalid: ${value}.`);
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new RangeError("Gateway URL must use http or https.");
  }
  if (url.username !== "" || url.password !== "") {
    throw new RangeError("Gateway URL must not embed credentials.");
  }
  if (!LOOPBACK_HOSTS.has(url.hostname)) {
    throw new RangeError("Gateway URL must point to a loopback host.");
  }
  if (url.pathname !== "/" || url.search !== "" || url.hash !== "") {
    throw new RangeError("Gateway URL must be an origin without path, query or fragment.");
  }
  return url.origin;
}

export function createAgentConnection({ protocol, gatewayUrl, apiKey } = {}) {
  if (typeof protocol !== "string" || !Object.hasOwn(PROTOCOL_ENV, protocol)) {
    throw new RangeError(`Unsupported agent protocol: ${String(protocol)}.`);
  }
  if (typeof apiKey !== "string" || apiKey.trim() === "" || /\s/.test(apiKey)) {
    throw new TypeError("Agent API key must be a non-empty string without whitespace.");
  }
  const base = normalizeLoopbackBaseUrl(gatewayUrl);
  const env = PROTOCOL_ENV[protocol](base, apiKey);
  return Object.freeze({
    protocol,
    gatewayUrl: base,
    env: Object.freeze(env),
  });
}
