import assert from "node:assert/strict";
import { createServer } from "node:http";
import { test } from "node:test";
import { defineUpstream, forwardGatewayRequest } from "../src/forwarder.mjs";
import { definePlan } from "../src/entitlements.mjs";
import { createMasker } from "../src/masking.mjs";
import { createBatonServer } from "../src/server.mjs";

const fromCodes = (codes) => String.fromCharCode(...codes);
const apiKey = fromCodes([115, 107, 45]) + "a".repeat(32);

const plans = {
  pro: definePlan({ id: "pro", capabilities: ["api-gateway", "smart-routing"] }),
  free: definePlan({ id: "free", capabilities: [] }),
};

const providers = [
  { id: "primary", models: ["claude-sonnet"], priority: 10, weight: 10, remainingQuota: 10 },
];

const member = { status: "active", planId: "pro" };

function requestWithSecret() {
  return {
    method: "POST",
    path: "/v1/chat/completions",
    body: {
      model: "claude-sonnet",
      messages: [{ role: "user", content: `use ${apiKey}` }],
      temperature: 0,
    },
  };
}

async function readBody(request) {
  const chunks = [];
  for await (const chunk of request) {
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString("utf8");
}

async function startServer(handler) {
  const server = createServer((request, response) => {
    Promise.resolve(handler(request, response)).catch((error) => {
      response.writeHead(500, { "content-type": "application/json" });
      response.end(JSON.stringify({ error: error.message }));
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  return {
    server,
    url: `http://127.0.0.1:${port}`,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

test("forwards masked payload to a real upstream over HTTP and unmasks the response", async () => {
  const received = [];
  const upstream = await startServer(async (request, response) => {
    const raw = await readBody(request);
    received.push({
      method: request.method,
      url: request.url,
      headers: request.headers,
      body: JSON.parse(raw),
    });
    const parsed = JSON.parse(raw);
    response.writeHead(200, { "content-type": "application/json; charset=utf-8" });
    response.end(
      JSON.stringify({
        id: "resp_1",
        echo: parsed.messages,
        providerModel: parsed.model,
      })
    );
  });
  try {
    const result = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers,
      upstreams: { primary: { baseUrl: upstream.url, headers: { "x-upstream-key": "local-test" } } },
      masker: createMasker(),
    });
    assert.equal(result.status, 200);
    assert.equal(result.decision, "forwarded");
    assert.equal(result.provider, "primary");
    assert.equal(result.path, "/v1/chat/completions");
    assert.equal(received.length, 1);
    assert.equal(received[0].method, "POST");
    assert.equal(received[0].url, "/v1/chat/completions");
    assert.equal(received[0].headers["x-upstream-key"], "local-test");
    assert.match(received[0].headers["content-type"], /^application\/json/);
    const forwardedContent = received[0].body.messages[0].content;
    assert.ok(!forwardedContent.includes(apiKey));
    assert.match(forwardedContent, /\{\{BATON_API_KEY_[0-9a-f]{8}_\d+\}\}/);
    assert.equal(received[0].body.temperature, 0);
    assert.equal(result.body.echo[0].content, `use ${apiKey}`);
    assert.equal(result.body.providerModel, "claude-sonnet");
    assert.ok(Object.isFrozen(result));
    assert.deepEqual(result.attempts, []);
  } finally {
    await upstream.close();
  }
});

test("fails over across status, timeout, unconfigured and network errors", async () => {
  const hitting = { 503: 0, 429: 0, fallback: 0 };
  const unavailable = await startServer((_request, response) => {
    hitting[503] += 1;
    response.writeHead(503, { "content-type": "application/json" });
    response.end(JSON.stringify({ error: "overloaded" }));
  });
  const limited = await startServer((_request, response) => {
    hitting[429] += 1;
    response.writeHead(429, { "content-type": "application/json" });
    response.end(JSON.stringify({ error: "rate limited" }));
  });
  const slow = await startServer(async (_request, response) => {
    await new Promise((resolve) => setTimeout(resolve, 150));
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ slow: true }));
  });
  const healthy = await startServer((_request, response) => {
    hitting.fallback += 1;
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ ok: true }));
  });
  const closed = await startServer((_request, response) => {
    response.writeHead(200);
    response.end("{}");
  });
  const closedUrl = closed.url;
  await closed.close();
  try {
    const chain = [
      { id: "a", models: ["claude-sonnet"], priority: 1, weight: 1 },
      { id: "b", models: ["claude-sonnet"], priority: 2, weight: 1 },
      { id: "c", models: ["claude-sonnet"], priority: 3, weight: 1 },
      { id: "d", models: ["claude-sonnet"], priority: 4, weight: 1 },
      { id: "e", models: ["claude-sonnet"], priority: 5, weight: 1 },
      { id: "f", models: ["claude-sonnet"], priority: 6, weight: 1 },
    ];
    const result = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers: chain,
      upstreams: {
        a: { baseUrl: unavailable.url },
        b: { baseUrl: limited.url },
        c: { baseUrl: slow.url, timeoutMs: 30 },
        d: { baseUrl: healthy.url },
        f: { baseUrl: healthy.url },
      },
      masker: createMasker(),
    });
    assert.equal(result.status, 200);
    assert.equal(result.provider, "d");
    assert.deepEqual(
      result.attempts.map((attempt) => `${attempt.provider}:${attempt.outcome}`),
      ["a:status-503", "b:status-429", "c:timeout"]
    );
    assert.equal(hitting[503], 1);
    assert.equal(hitting[429], 1);
    assert.equal(hitting.fallback, 1);

    const network = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers: [
        { id: "closed", models: ["claude-sonnet"], priority: 1, weight: 1 },
        { id: "healthy", models: ["claude-sonnet"], priority: 2, weight: 1 },
      ],
      upstreams: {
        closed: { baseUrl: closedUrl, timeoutMs: 500 },
        healthy: { baseUrl: healthy.url },
      },
    });
    assert.equal(network.provider, "healthy");
    assert.equal(network.attempts[0].outcome, "network-error");

    const failed = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers: [{ id: "a", models: ["claude-sonnet"], priority: 1, weight: 1 }],
      upstreams: { a: { baseUrl: unavailable.url } },
    });
    assert.equal(failed.status, 502);
    assert.equal(failed.decision, "reject");
    assert.equal(failed.error.code, "upstream-unavailable");
    assert.deepEqual(failed.attempts, [{ provider: "a", outcome: "status-503" }]);
  } finally {
    await Promise.all([unavailable.close(), limited.close(), slow.close(), healthy.close()]);
  }
});

test("returns upstream 4xx responses without retrying fallback providers", async () => {
  let fallbackHits = 0;
  const rejecting = await startServer((_request, response) => {
    response.writeHead(400, { "content-type": "application/json" });
    response.end(JSON.stringify({ error: { message: "bad model" } }));
  });
  const fallback = await startServer((_request, response) => {
    fallbackHits += 1;
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ ok: true }));
  });
  try {
    const result = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers: [
        { id: "primary", models: ["claude-sonnet"], priority: 1, weight: 1 },
        { id: "fallback", models: ["claude-sonnet"], priority: 2, weight: 1 },
      ],
      upstreams: {
        primary: { baseUrl: rejecting.url },
        fallback: { baseUrl: fallback.url },
      },
    });
    assert.equal(result.status, 400);
    assert.equal(result.decision, "forwarded");
    assert.equal(result.provider, "primary");
    assert.equal(result.body.error.message, "bad model");
    assert.equal(fallbackHits, 0);
  } finally {
    await Promise.all([rejecting.close(), fallback.close()]);
  }
});

test("keeps the upstream timeout active until the response body is complete", async () => {
  const partial = await startServer(async (_request, response) => {
    response.writeHead(200, { "content-type": "application/json" });
    response.flushHeaders();
    await new Promise((resolve) => setTimeout(resolve, 120));
    if (!response.destroyed) {
      response.end(JSON.stringify({ late: true }));
    }
  });
  const healthy = await startServer((_request, response) => {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ ok: true }));
  });
  try {
    const result = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers: [
        { id: "partial", models: ["claude-sonnet"], priority: 1, weight: 1 },
        { id: "healthy", models: ["claude-sonnet"], priority: 2, weight: 1 },
      ],
      upstreams: {
        partial: { baseUrl: partial.url, timeoutMs: 30 },
        healthy: { baseUrl: healthy.url },
      },
    });
    assert.equal(result.status, 200);
    assert.equal(result.provider, "healthy");
    assert.deepEqual(result.body, { ok: true });
    assert.deepEqual(result.attempts, [{ provider: "partial", outcome: "timeout" }]);
  } finally {
    await Promise.all([partial.close(), healthy.close()]);
  }
});

test("fails over when the upstream connection drops while reading the response body", async () => {
  const interrupted = await startServer((_request, response) => {
    response.writeHead(200, { "content-type": "application/json" });
    response.flushHeaders();
    response.write('{"partial":');
    response.destroy();
  });
  const healthy = await startServer((_request, response) => {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ ok: true }));
  });
  try {
    const result = await forwardGatewayRequest({
      request: requestWithSecret(),
      member,
      plans,
      providers: [
        { id: "interrupted", models: ["claude-sonnet"], priority: 1, weight: 1 },
        { id: "healthy", models: ["claude-sonnet"], priority: 2, weight: 1 },
      ],
      upstreams: {
        interrupted: { baseUrl: interrupted.url, timeoutMs: 500 },
        healthy: { baseUrl: healthy.url },
      },
    });
    assert.equal(result.status, 200);
    assert.equal(result.provider, "healthy");
    assert.deepEqual(result.body, { ok: true });
    assert.deepEqual(result.attempts, [{ provider: "interrupted", outcome: "network-error" }]);
  } finally {
    await Promise.all([interrupted.close(), healthy.close()]);
  }
});

test("upstream definitions reject invalid URLs, headers and timeouts", () => {
  assert.deepEqual(defineUpstream({ baseUrl: "https://api.example.test/" }), {
    baseUrl: "https://api.example.test",
    headers: { "content-type": "application/json", accept: "application/json" },
    timeoutMs: 30_000,
  });
  for (const baseUrl of [
    "ftp://127.0.0.1:1",
    "http://user:pass@127.0.0.1:1",
    "http://127.0.0.1:1?x=1",
    "http://127.0.0.1:1#frag",
    "not a url",
    "",
    null,
  ]) {
    assert.throws(() => defineUpstream({ baseUrl }), /baseUrl/);
  }
  for (const headers of [
    { host: "evil.test" },
    { connection: "close" },
    { "content-length": "1" },
    { "bad header": "x" },
    { "x-test": "bad\r\nvalue" },
    "headers",
  ]) {
    assert.throws(() => defineUpstream({ baseUrl: "http://127.0.0.1:1", headers }), /header/);
  }
  for (const timeoutMs of [0, -1, 1.5, 120_001, "10"]) {
    assert.throws(
      () => defineUpstream({ baseUrl: "http://127.0.0.1:1", timeoutMs }),
      /timeoutMs/
    );
  }
  assert.throws(() => defineUpstream(null), /Upstream must be an object/);
});

test("Baton server proxies gateway POST requests through the configured upstream", async () => {
  const upstream = await startServer(async (request, response) => {
    const raw = await readBody(request);
    const parsed = JSON.parse(raw);
    response.writeHead(200, { "content-type": "application/json; charset=utf-8" });
    response.end(JSON.stringify({ echo: parsed.messages, path: request.url }));
  });
  const gateway = {
    member,
    plans,
    providers,
    upstreams: { primary: { baseUrl: upstream.url } },
    masker: createMasker(),
  };
  const batonServer = createBatonServer({ gateway });
  const unconfiguredServer = createBatonServer();
  await new Promise((resolve) => batonServer.listen(0, "127.0.0.1", resolve));
  await new Promise((resolve) => unconfiguredServer.listen(0, "127.0.0.1", resolve));
  const baton = {
    url: `http://127.0.0.1:${batonServer.address().port}`,
    close: () => new Promise((resolve) => batonServer.close(resolve)),
  };
  const unconfigured = {
    url: `http://127.0.0.1:${unconfiguredServer.address().port}`,
    close: () => new Promise((resolve) => unconfiguredServer.close(resolve)),
  };
  try {
    const response = await fetch(`${baton.url}/v1/chat/completions`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(requestWithSecret().body),
    });
    assert.equal(response.status, 200);
    const body = await response.json();
    assert.equal(body.path, "/v1/chat/completions");
    assert.equal(body.echo[0].content, `use ${apiKey}`);

    const messages = await fetch(`${baton.url}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(requestWithSecret().body),
    });
    assert.equal(messages.status, 200);
    assert.equal((await messages.json()).path, "/v1/messages");

    const invalid = await fetch(`${baton.url}/v1/chat/completions`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: "{not-json",
    });
    assert.equal(invalid.status, 400);
    assert.deepEqual(await invalid.json(), { error: "invalid_json" });

    const crossSite = await fetch(`${baton.url}/v1/chat/completions`, {
      method: "POST",
      headers: { "content-type": "application/json", Origin: "http://evil.example" },
      body: JSON.stringify(requestWithSecret().body),
    });
    assert.equal(crossSite.status, 403);
    assert.deepEqual(await crossSite.json(), { error: "invalid_origin" });

    const plain = await fetch(`${baton.url}/v1/chat/completions`, {
      method: "POST",
      headers: { "content-type": "text/plain" },
      body: JSON.stringify(requestWithSecret().body),
    });
    assert.equal(plain.status, 415);
    assert.deepEqual(await plain.json(), { error: "unsupported_media_type" });

    const wrongMethod = await fetch(`${baton.url}/v1/chat/completions`);
    assert.equal(wrongMethod.status, 405);
    assert.equal(wrongMethod.headers.get("allow"), "POST");

    const noGateway = await fetch(`${unconfigured.url}/v1/chat/completions`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(requestWithSecret().body),
    });
    assert.equal(noGateway.status, 503);
    assert.deepEqual(await noGateway.json(), { error: "gateway_not_configured" });
  } finally {
    await Promise.all([upstream.close(), baton.close(), unconfigured.close()]);
  }
});
