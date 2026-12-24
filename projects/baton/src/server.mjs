import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  AGENT_PROTOCOLS,
  createAgentConnection,
  normalizeLoopbackBaseUrl,
} from "./agents.mjs";
import { CLIENT_CSS, renderClientDocument } from "./client.mjs";
import { CORE_CAPABILITIES, definePlan } from "./entitlements.mjs";
import { defineUpstream, forwardGatewayRequest } from "./forwarder.mjs";
import { SUPPORTED_PATHS } from "./gateway.mjs";
import { DEFAULT_LOCALE, messagesForLocale, normalizeLocale } from "./i18n.mjs";
import { createMasker } from "./masking.mjs";
import { defineProvider, planRoute } from "./routing.mjs";

const ICON_SVG = readFileSync(new URL("../assets/icon.svg", import.meta.url));
const CLIENT_APP_SOURCE = readFileSync(new URL("./client-app.mjs", import.meta.url));
const CLIENT_CSS_BUFFER = Buffer.from(CLIENT_CSS);
const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "::1"]);
const HOST_HEADER_NAMES = new Set(["127.0.0.1", "localhost", "::1", "[::1]"]);
const STATUSES = new Set(["active", "blocked"]);
const GATEWAY_PATHS = new Set(SUPPORTED_PATHS);
const MAX_REQUEST_BYTES = 1_048_576;
const MAX_MASK_PREVIEW_CHARS = 20_000;
const CONFIG_KEYS = new Set(["member", "plans", "providers", "upstreams", "masking"]);
const SECURITY_HEADERS = Object.freeze({
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Content-Security-Policy":
    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; form-action 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
});

export function parseServerArgs(argv = [], env = {}) {
  let portValue = env.BATON_PORT;
  let host = env.BATON_HOST ?? "127.0.0.1";
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === "--port") {
      portValue = argv[index + 1];
      index += 1;
    } else if (argument === "--host") {
      host = argv[index + 1];
      index += 1;
    } else {
      throw new RangeError(`Unknown server argument: ${String(argument)}.`);
    }
  }
  if (portValue === undefined || portValue === "") {
    throw new RangeError("Port is required via --port or BATON_PORT.");
  }
  if (!/^\d{1,5}$/.test(String(portValue))) {
    throw new RangeError("Port must be an integer between 0 and 65535.");
  }
  const port = Number(portValue);
  if (port < 0 || port > 65535) {
    throw new RangeError("Port must be an integer between 0 and 65535.");
  }
  if (!LOOPBACK_HOSTS.has(host)) {
    throw new RangeError("Baton only listens on loopback hosts.");
  }
  return Object.freeze({ host, port });
}

function send(response, status, contentType, body, headers, headOnly) {
  response.writeHead(status, {
    ...SECURITY_HEADERS,
    "Content-Type": contentType,
    "Content-Length": body.length,
    ...headers,
  });
  response.end(headOnly ? undefined : body);
}

function sendJson(response, status, payload, headers, headOnly) {
  send(
    response,
    status,
    "application/json; charset=utf-8",
    Buffer.from(JSON.stringify(payload)),
    headers,
    headOnly
  );
}

function sendApiJson(response, status, payload, { headers = {}, headOnly = false } = {}) {
  sendJson(response, status, payload, { "Cache-Control": "no-store", ...headers }, headOnly);
}

function isRecord(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function isJsonContentType(request) {
  const value = request.headers["content-type"];
  if (typeof value !== "string") return false;
  return value.split(";")[0].trim().toLowerCase() === "application/json";
}

function requestHostValid(request) {
  const host = request.headers.host;
  if (typeof host !== "string" || host === "") return false;
  if (!/^(?:\[[0-9a-fA-F:]+\]|[A-Za-z0-9.-]+)(?::\d{1,5})?$/.test(host)) return false;
  try {
    const url = new URL(`http://${host}`);
    return HOST_HEADER_NAMES.has(url.hostname);
  } catch {
    return false;
  }
}

function requestOriginAllowed(request) {
  const origin = request.headers.origin;
  if (origin !== undefined) {
    if (typeof origin !== "string") return false;
    try {
      const originUrl = new URL(origin);
      const hostUrl = new URL(`http://${request.headers.host}`);
      if (originUrl.protocol !== "http:" && originUrl.protocol !== "https:") return false;
      if (!HOST_HEADER_NAMES.has(originUrl.hostname)) return false;
      if (originUrl.host !== hostUrl.host) return false;
    } catch {
      return false;
    }
  }
  const site = request.headers["sec-fetch-site"];
  if (site !== undefined && site !== "same-origin" && site !== "none") return false;
  return true;
}

export function buildGatewayFromConfig(config) {
  if (!isRecord(config)) {
    throw new TypeError("Gateway configuration must be an object.");
  }
  for (const key of Object.keys(config)) {
    if (!CONFIG_KEYS.has(key)) {
      throw new RangeError(`Unknown gateway configuration key: ${key}.`);
    }
  }
  let member;
  if (config.member !== undefined) {
    if (
      !isRecord(config.member) ||
      typeof config.member.status !== "string" ||
      config.member.status.trim() === "" ||
      typeof config.member.planId !== "string" ||
      config.member.planId.trim() === ""
    ) {
      throw new TypeError("Gateway member must declare non-empty status and planId.");
    }
    member = Object.freeze({ status: config.member.status.trim(), planId: config.member.planId.trim() });
  }
  const plans = {};
  if (config.plans !== undefined) {
    if (!isRecord(config.plans)) {
      throw new TypeError("Gateway plans must be an object.");
    }
    for (const [key, plan] of Object.entries(config.plans)) {
      const normalized = definePlan(plan);
      if (normalized.id !== key) {
        throw new RangeError(`Gateway plan ${key} declares a mismatched id.`);
      }
      plans[key] = normalized;
    }
  }
  const providers = [];
  const providerIds = new Set();
  if (config.providers !== undefined) {
    if (!Array.isArray(config.providers)) {
      throw new TypeError("Gateway providers must be an array.");
    }
    for (const provider of config.providers) {
      const normalized = defineProvider(provider);
      if (providerIds.has(normalized.id)) {
        throw new RangeError(`Duplicate gateway provider id: ${normalized.id}.`);
      }
      providerIds.add(normalized.id);
      providers.push(normalized);
    }
  }
  const upstreams = {};
  if (config.upstreams !== undefined) {
    if (!isRecord(config.upstreams)) {
      throw new TypeError("Gateway upstreams must be an object.");
    }
    for (const [providerId, upstream] of Object.entries(config.upstreams)) {
      if (!providerIds.has(providerId)) {
        throw new RangeError(`Gateway upstream references an unknown provider: ${providerId}.`);
      }
      upstreams[providerId] = defineUpstream(upstream);
    }
  }
  let masker;
  if (config.masking !== undefined) {
    if (typeof config.masking !== "boolean") {
      throw new TypeError("Gateway masking must be a boolean.");
    }
    if (config.masking) masker = createMasker();
  }
  return Object.freeze({
    ...(member ? { member } : {}),
    plans: Object.freeze(plans),
    providers: Object.freeze(providers),
    upstreams: Object.freeze(upstreams),
    ...(masker ? { masker } : {}),
  });
}

export function loadGatewayConfig(path) {
  let raw;
  try {
    raw = readFileSync(path, "utf8");
  } catch {
    throw new Error("Unable to read Baton gateway configuration.");
  }
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch {
    throw new Error("Invalid Baton gateway configuration.");
  }
  try {
    return buildGatewayFromConfig(parsed);
  } catch {
    throw new Error("Invalid Baton gateway configuration.");
  }
}

async function readJsonBody(request) {
  const chunks = [];
  let total = 0;
  let tooLarge = false;
  for await (const chunk of request) {
    total += chunk.length;
    if (total > MAX_REQUEST_BYTES) {
      tooLarge = true;
      continue;
    }
    chunks.push(chunk);
  }
  if (tooLarge) {
    return { ok: false, status: 413, error: "payload_too_large" };
  }
  if (total === 0) {
    return { ok: false, status: 400, error: "invalid_json" };
  }
  try {
    return { ok: true, value: JSON.parse(Buffer.concat(chunks).toString("utf8")) };
  } catch {
    return { ok: false, status: 400, error: "invalid_json" };
  }
}

function summarizeGateway(gateway) {
  if (!isRecord(gateway)) {
    return {
      configured: false,
      member: null,
      plans: [],
      providers: [],
      masking: false,
    };
  }
  const member = isRecord(gateway.member)
    ? {
        status: typeof gateway.member.status === "string" ? gateway.member.status : null,
        planId: typeof gateway.member.planId === "string" ? gateway.member.planId : null,
      }
    : null;
  const plans = [];
  if (isRecord(gateway.plans)) {
    for (const [key, plan] of Object.entries(gateway.plans)) {
      try {
        const normalized = definePlan(plan);
        if (normalized.id === key) {
          plans.push({ id: normalized.id, capabilities: [...normalized.capabilities] });
        }
      } catch {
        continue;
      }
    }
  }
  plans.sort((left, right) => left.id.localeCompare(right.id));
  const upstreams = isRecord(gateway.upstreams) ? gateway.upstreams : {};
  const providers = [];
  if (Array.isArray(gateway.providers)) {
    for (const provider of gateway.providers) {
      try {
        const normalized = defineProvider(provider);
        providers.push({
          id: normalized.id,
          models: [...normalized.models],
          priority: normalized.priority,
          weight: normalized.weight,
          health: normalized.health,
          enabled: normalized.enabled,
          remainingQuota: normalized.remainingQuota,
          upstreamConfigured: Object.hasOwn(upstreams, normalized.id),
        });
      } catch {
        continue;
      }
    }
  }
  providers.sort((left, right) => left.priority - right.priority || left.id.localeCompare(right.id));
  return {
    configured: true,
    member,
    plans,
    providers,
    masking: isRecord(gateway.masker) && typeof gateway.masker.maskMessages === "function",
  };
}

function buildClientState({ status, gatewayUrl, gateway, locale }) {
  const resolved = normalizeLocale(locale) ?? DEFAULT_LOCALE;
  return {
    status,
    gatewayUrl,
    gateway: summarizeGateway(gateway),
    capabilities: CORE_CAPABILITIES,
    endpoints: SUPPORTED_PATHS,
    agentProtocols: AGENT_PROTOCOLS,
    locale: resolved,
    messages: messagesForLocale(resolved),
  };
}

async function readApiBody(request, response) {
  if (!isJsonContentType(request)) {
    sendApiJson(response, 415, { error: "unsupported_media_type" });
    return { ok: false };
  }
  const body = await readJsonBody(request);
  if (!body.ok) {
    sendApiJson(response, body.status, { error: body.error });
    return { ok: false };
  }
  return body;
}

async function handleApi(request, response, url, { status, gatewayUrl, gateway }) {
  const method = request.method ?? "GET";
  const headOnly = method === "HEAD";
  const rejectMethod = (allow) => {
    sendApiJson(response, 405, { error: "method_not_allowed" }, { headers: { Allow: allow }, headOnly });
  };
  if (url.pathname === "/api/state") {
    if (method !== "GET" && method !== "HEAD") {
      rejectMethod("GET, HEAD");
      return;
    }
    const locale = url.searchParams.get("lang") ?? "zh-CN";
    sendApiJson(
      response,
      200,
      buildClientState({ status, gatewayUrl, gateway, locale }),
      { headOnly }
    );
    return;
  }
  if (url.pathname === "/api/mask-preview") {
    if (method !== "POST") {
      rejectMethod("POST");
      return;
    }
    const body = await readApiBody(request, response);
    if (!body.ok) return;
    if (
      !isRecord(body.value) ||
      typeof body.value.text !== "string" ||
      body.value.text.length === 0 ||
      body.value.text.length > MAX_MASK_PREVIEW_CHARS
    ) {
      sendApiJson(response, 400, { error: "invalid_text" });
      return;
    }
    const masker = createMasker();
    sendApiJson(response, 200, { masked: masker.maskText(body.value.text), stats: masker.stats() });
    return;
  }
  if (url.pathname === "/api/route-preview") {
    if (method !== "POST") {
      rejectMethod("POST");
      return;
    }
    const body = await readApiBody(request, response);
    if (!body.ok) return;
    if (
      !isRecord(body.value) ||
      typeof body.value.model !== "string" ||
      body.value.model.trim() === "" ||
      body.value.model.length > 200
    ) {
      sendApiJson(response, 400, { error: "invalid_model" });
      return;
    }
    if (!isRecord(gateway)) {
      sendApiJson(response, 503, { error: "gateway_not_configured" });
      return;
    }
    let result;
    try {
      result = planRoute({
        member: gateway.member,
        plans: gateway.plans,
        providers: Array.isArray(gateway.providers) ? gateway.providers : [],
        model: body.value.model.trim(),
      });
    } catch {
      sendApiJson(response, 422, { error: "invalid_gateway_configuration" });
      return;
    }
    sendApiJson(response, 200, result);
    return;
  }
  if (url.pathname === "/api/agent-config") {
    if (method !== "POST") {
      rejectMethod("POST");
      return;
    }
    const body = await readApiBody(request, response);
    if (!body.ok) return;
    if (
      !isRecord(body.value) ||
      typeof body.value.protocol !== "string" ||
      !AGENT_PROTOCOLS.includes(body.value.protocol)
    ) {
      sendApiJson(response, 400, { error: "unsupported_protocol" });
      return;
    }
    if (typeof gatewayUrl !== "string" || gatewayUrl.trim() === "") {
      sendApiJson(response, 422, { error: "gateway_url_not_configured" });
      return;
    }
    let connection;
    try {
      connection = createAgentConnection({
        protocol: body.value.protocol,
        gatewayUrl,
        apiKey: "baton-local",
      });
    } catch {
      sendApiJson(response, 422, { error: "invalid_gateway_url" });
      return;
    }
    sendApiJson(response, 200, {
      protocol: connection.protocol,
      gatewayUrl: connection.gatewayUrl,
      env: connection.env,
    });
    return;
  }
  sendApiJson(response, 404, { error: "not_found" }, { headOnly });
}

async function handleGateway(request, response, path, gateway) {
  if ((request.method ?? "GET") !== "POST") {
    sendJson(
      response,
      405,
      { error: "method_not_allowed" },
      { Allow: "POST" },
      (request.method ?? "GET") === "HEAD"
    );
    return;
  }
  if (gateway === undefined) {
    sendJson(response, 503, { error: "gateway_not_configured" }, {}, false);
    return;
  }
  if (!isJsonContentType(request)) {
    sendJson(response, 415, { error: "unsupported_media_type" }, {}, false);
    return;
  }
  const body = await readJsonBody(request);
  if (!body.ok) {
    sendJson(response, body.status, { error: body.error }, {}, false);
    return;
  }
  const result = await forwardGatewayRequest({
    request: { method: "POST", path, body: body.value },
    ...gateway,
  });
  if (result.decision === "forwarded") {
    const payload =
      typeof result.body === "string" ? Buffer.from(result.body) : Buffer.from(JSON.stringify(result.body));
    send(response, result.status, result.contentType, payload, {}, false);
    return;
  }
  sendJson(response, result.status, result, {}, false);
}

async function handleRequest(request, response, { status, gatewayUrl, gateway }) {
  const method = request.method ?? "GET";
  const headOnly = method === "HEAD";
  if (!requestHostValid(request)) {
    sendJson(response, 403, { error: "invalid_host" }, {}, headOnly);
    return;
  }
  let url;
  try {
    url = new URL(request.url ?? "/", "http://localhost");
  } catch {
    sendJson(response, 400, { error: "bad_request" }, {}, headOnly);
    return;
  }
  const sensitive = GATEWAY_PATHS.has(url.pathname) || url.pathname.startsWith("/api/");
  if (sensitive && !requestOriginAllowed(request)) {
    sendJson(response, 403, { error: "invalid_origin" }, {}, headOnly);
    return;
  }
  if (GATEWAY_PATHS.has(url.pathname)) {
    await handleGateway(request, response, url.pathname, gateway);
    return;
  }
  if (url.pathname === "/app.js") {
    if (method !== "GET" && method !== "HEAD") {
      sendJson(response, 405, { error: "method_not_allowed" }, { Allow: "GET, HEAD" }, false);
      return;
    }
    send(
      response,
      200,
      "text/javascript; charset=utf-8",
      CLIENT_APP_SOURCE,
      { "Cache-Control": "no-store" },
      headOnly
    );
    return;
  }
  if (url.pathname === "/app.css") {
    if (method !== "GET" && method !== "HEAD") {
      sendJson(response, 405, { error: "method_not_allowed" }, { Allow: "GET, HEAD" }, false);
      return;
    }
    send(
      response,
      200,
      "text/css; charset=utf-8",
      CLIENT_CSS_BUFFER,
      { "Cache-Control": "no-store" },
      headOnly
    );
    return;
  }
  if (url.pathname.startsWith("/api/")) {
    await handleApi(request, response, url, { status, gatewayUrl, gateway });
    return;
  }
  if (method !== "GET" && method !== "HEAD") {
    sendJson(response, 405, { error: "method_not_allowed" }, { Allow: "GET, HEAD" }, false);
    return;
  }
  if (url.pathname === "/") {
    const locale = url.searchParams.get("lang") ?? "zh-CN";
    let html;
    try {
      html = renderClientDocument({ locale, status, gatewayUrl });
    } catch {
      sendJson(response, 500, { error: "internal_error" }, {}, headOnly);
      return;
    }
    send(
      response,
      200,
      "text/html; charset=utf-8",
      Buffer.from(html),
      { "Cache-Control": "no-store" },
      headOnly
    );
    return;
  }
  if (url.pathname === "/icon.svg") {
    send(
      response,
      200,
      "image/svg+xml",
      ICON_SVG,
      { "Cache-Control": "public, max-age=3600" },
      headOnly
    );
    return;
  }
  if (url.pathname === "/healthz") {
    sendJson(response, 200, { status: "ok", service: "baton" }, { "Cache-Control": "no-store" }, headOnly);
    return;
  }
  sendJson(response, 404, { error: "not_found" }, {}, headOnly);
}

export function createBatonServer({ status = "active", gatewayUrl = "", gateway } = {}) {
  if (!STATUSES.has(status)) {
    throw new RangeError(`Unsupported client status: ${String(status)}.`);
  }
  if (typeof gatewayUrl !== "string") {
    throw new TypeError("Gateway URL must be a string.");
  }
  const normalizedGatewayUrl = gatewayUrl.trim() === "" ? "" : normalizeLoopbackBaseUrl(gatewayUrl);
  if (gateway !== undefined && !isRecord(gateway)) {
    throw new TypeError("Gateway configuration must be an object.");
  }
  return createServer((request, response) => {
    handleRequest(request, response, { status, gatewayUrl: normalizedGatewayUrl, gateway }).catch(() => {
      if (!response.headersSent) {
        sendJson(response, 500, { error: "internal_error" }, {}, false);
      } else {
        response.end();
      }
    });
  });
}

async function main() {
  const { host, port } = parseServerArgs(process.argv.slice(2), process.env);
  const configPath = process.env.BATON_GATEWAY_CONFIG;
  const gateway = configPath ? loadGatewayConfig(configPath) : undefined;
  const server = createBatonServer({
    status: process.env.BATON_STATUS ?? "active",
    gatewayUrl: process.env.BATON_GATEWAY_URL ?? "",
    ...(gateway ? { gateway } : {}),
  });
  await new Promise((resolveListen, rejectListen) => {
    server.once("error", rejectListen);
    server.listen(port, host, resolveListen);
  });
  const address = server.address();
  const actualPort = typeof address === "object" && address !== null ? address.port : port;
  process.stdout.write(`Baton listening on http://${host}:${actualPort}\n`);
  const shutdown = () => server.close(() => process.exit(0));
  process.once("SIGINT", shutdown);
  process.once("SIGTERM", shutdown);
}

const isMain =
  process.argv[1] !== undefined &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url;

if (isMain) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(64);
  });
}
