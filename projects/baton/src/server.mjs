import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { renderClientDocument } from "./client.mjs";
import { forwardGatewayRequest } from "./forwarder.mjs";
import { SUPPORTED_PATHS } from "./gateway.mjs";

const ICON_SVG = readFileSync(new URL("../assets/icon.svg", import.meta.url));
const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "::1"]);
const STATUSES = new Set(["active", "blocked"]);
const GATEWAY_PATHS = new Set(SUPPORTED_PATHS);
const MAX_REQUEST_BYTES = 1_048_576;
const SECURITY_HEADERS = Object.freeze({
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Content-Security-Policy":
    "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; base-uri 'none'; frame-ancestors 'none'",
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

async function readJsonBody(request) {
  const chunks = [];
  let total = 0;
  for await (const chunk of request) {
    total += chunk.length;
    if (total > MAX_REQUEST_BYTES) {
      return { ok: false, status: 413, error: "payload_too_large" };
    }
    chunks.push(chunk);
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

async function handleGateway(request, response, path, gateway) {
  if ((request.method ?? "GET") !== "POST") {
    sendJson(response, 405, { error: "method_not_allowed" }, { Allow: "POST" }, false);
    return;
  }
  if (gateway === undefined) {
    sendJson(response, 503, { error: "gateway_not_configured" }, {}, false);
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
  let url;
  try {
    url = new URL(request.url ?? "/", "http://localhost");
  } catch {
    sendJson(response, 400, { error: "bad_request" }, {}, method === "HEAD");
    return;
  }
  if (GATEWAY_PATHS.has(url.pathname)) {
    await handleGateway(request, response, url.pathname, gateway);
    return;
  }
  if (method !== "GET" && method !== "HEAD") {
    sendJson(response, 405, { error: "method_not_allowed" }, { Allow: "GET, HEAD" }, false);
    return;
  }
  const headOnly = method === "HEAD";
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
  if (gateway !== undefined && (gateway === null || typeof gateway !== "object" || Array.isArray(gateway))) {
    throw new TypeError("Gateway configuration must be an object.");
  }
  return createServer((request, response) => {
    handleRequest(request, response, { status, gatewayUrl, gateway }).catch(() => {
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
  const server = createBatonServer({
    status: process.env.BATON_STATUS ?? "active",
    gatewayUrl: process.env.BATON_GATEWAY_URL ?? "",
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
