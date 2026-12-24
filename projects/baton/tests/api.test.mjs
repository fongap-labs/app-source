import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { request as httpRequest } from "node:http";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { definePlan } from "../src/entitlements.mjs";
import { createMasker } from "../src/masking.mjs";
import {
  buildGatewayFromConfig,
  createBatonServer,
  loadGatewayConfig,
} from "../src/server.mjs";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const serverEntry = join(productRoot, "src", "server.mjs");
const gatewayUrl = "http://127.0.0.1:8787";

const plans = {
  pro: definePlan({ id: "pro", capabilities: ["api-gateway", "smart-routing"] }),
  free: definePlan({ id: "free", capabilities: ["api-gateway"] }),
};

const providers = [
  { id: "primary", models: ["claude-sonnet"], priority: 10, weight: 10, remainingQuota: 10 },
  { id: "fallback", models: ["claude-sonnet"], priority: 20, weight: 1, health: "degraded" },
];

async function withServer(options, run) {
  const server = createBatonServer(options);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;
  try {
    return await run(base);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}

function post(base, path, body, raw) {
  return fetch(`${base}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: raw ?? JSON.stringify(body),
  });
}

function rawRequest(base, method, path, headers, body) {
  const url = new URL(base);
  return new Promise((resolvePromise, rejectPromise) => {
    const request = httpRequest(
      { hostname: url.hostname, port: url.port, method, path, headers },
      (response) => {
        const chunks = [];
        response.on("data", (chunk) => chunks.push(chunk));
        response.on("end", () => {
          resolvePromise({
            status: response.statusCode,
            headers: response.headers,
            body: Buffer.concat(chunks).toString("utf8"),
          });
        });
      }
    );
    request.on("error", rejectPromise);
    if (body !== undefined) request.write(body);
    request.end();
  });
}

async function withTempDir(run) {
  const directory = mkdtempSync(join(productRoot, ".tmp-config-"));
  try {
    return await run(directory);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

async function startCli(env) {
  const child = spawn(process.execPath, [serverEntry, "--port", "0"], {
    env: { ...process.env, ...env },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  let errors = "";
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk) => {
    errors += chunk;
  });
  try {
    const base = await new Promise((resolvePromise, rejectPromise) => {
      const timer = setTimeout(() => rejectPromise(new Error("server startup timed out")), 10_000);
      child.stdout.setEncoding("utf8");
      child.stdout.on("data", (chunk) => {
        output += chunk;
        const match = output.match(/Baton listening on (http:\/\/127\.0\.0\.1:\d+)/);
        if (match) {
          clearTimeout(timer);
          resolvePromise(match[1]);
        }
      });
      child.once("exit", (code) => {
        clearTimeout(timer);
        rejectPromise(new Error(`server exited early with code ${code}: ${errors.trim()}`));
      });
    });
    return { child, base };
  } catch (error) {
    child.kill();
    throw error;
  }
}

test("serves the interactive script, strict CSP, and sanitized gateway state", async () => {
  const gateway = {
    member: { status: "active", planId: "pro" },
    plans,
    providers,
    upstreams: { primary: { baseUrl: "http://127.0.0.1:9999", headers: { "x-secret": "hidden" } } },
    masker: createMasker(),
  };
  await withServer({ status: "active", gatewayUrl, gateway }, async (base) => {
    const home = await fetch(`${base}/`);
    assert.match(home.headers.get("content-security-policy"), /default-src 'none'/);
    assert.match(home.headers.get("content-security-policy"), /script-src 'self'/);
    assert.match(home.headers.get("content-security-policy"), /style-src 'self'/);
    assert.match(home.headers.get("content-security-policy"), /connect-src 'self'/);
    assert.match(home.headers.get("content-security-policy"), /form-action 'self'/);
    assert.match(home.headers.get("content-security-policy"), /object-src 'none'/);
    assert.equal(home.headers.get("content-security-policy").includes("unsafe-inline"), false);
    const homeHtml = await home.text();
    assert.ok(homeHtml.includes('<script type="module" src="/app.js"></script>'));
    assert.ok(homeHtml.includes('<link rel="stylesheet" href="/app.css">'));
    assert.equal(homeHtml.includes("<style>"), false);

    const stylesheet = await fetch(`${base}/app.css`);
    assert.equal(stylesheet.status, 200);
    assert.match(stylesheet.headers.get("content-type"), /^text\/css/);
    assert.ok((await stylesheet.text()).includes("--baton-color-brand"));
    assert.equal((await fetch(`${base}/app.css`, { method: "HEAD" })).status, 200);
    assert.equal((await fetch(`${base}/app.css`, { method: "POST" })).status, 405);

    const script = await fetch(`${base}/app.js`);
    assert.equal(script.status, 200);
    assert.match(script.headers.get("content-type"), /^text\/javascript/);
    const scriptText = await script.text();
    assert.ok(scriptText.includes("/api/state"));
    assert.ok(scriptText.includes("export async function startClient"));
    assert.equal((await fetch(`${base}/app.js`, { method: "HEAD" })).status, 200);
    assert.equal((await fetch(`${base}/app.js`, { method: "POST" })).status, 405);

    const stateResponse = await fetch(`${base}/api/state?lang=en`);
    assert.equal(stateResponse.status, 200);
    assert.equal(stateResponse.headers.get("cache-control"), "no-store");
    const stateText = await stateResponse.text();
    assert.equal(stateText.includes("http://127.0.0.1:9999"), false);
    assert.equal(stateText.includes("x-secret"), false);
    const state = JSON.parse(stateText);
    assert.equal(state.locale, "en");
    assert.equal(state.messages["overview.title"], "Overview");
    assert.equal(state.status, "active");
    assert.equal(state.gatewayUrl, gatewayUrl);
    assert.equal(state.gateway.configured, true);
    assert.equal(state.gateway.masking, true);
    assert.deepEqual(state.gateway.member, { status: "active", planId: "pro" });
    assert.deepEqual(state.gateway.plans.map((plan) => plan.id), ["free", "pro"]);
    assert.deepEqual(
      state.gateway.providers.map((provider) => [provider.id, provider.upstreamConfigured]),
      [
        ["primary", true],
        ["fallback", false],
      ]
    );
    assert.ok(state.endpoints.includes("/v1/messages"));
    assert.deepEqual(state.agentProtocols, ["openai", "anthropic", "gemini"]);

    const zhState = await (await fetch(`${base}/api/state`)).json();
    assert.equal(zhState.locale, "zh-CN");
    assert.equal(zhState.messages["overview.title"], "运行概览");

    const rejected = await post(base, "/api/state", {});
    assert.equal(rejected.status, 405);
    assert.equal(rejected.headers.get("allow"), "GET, HEAD");
    assert.equal((await fetch(`${base}/api/unknown`)).status, 404);
  });
});

test("mask preview uses the real masker and never echoes original secrets", async () => {
  await withServer({ status: "active", gatewayUrl: "" }, async (base) => {
    const apiKey = "sk-" + "a".repeat(24);
    const email = "ops" + "@" + "example.com";
    const text = `Deploy with ${apiKey} and mail ${email}`;
    const response = await post(base, "/api/mask-preview", { text });
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    const payload = await response.json();
    assert.equal(payload.masked.includes(apiKey), false);
    assert.equal(payload.masked.includes(email), false);
    assert.match(payload.masked, /\{\{BATON_API_KEY_[0-9a-f]{8}_1\}\}/);
    assert.match(payload.masked, /\{\{BATON_EMAIL_[0-9a-f]{8}_2\}\}/);
    assert.deepEqual(payload.stats, { API_KEY: 1, EMAIL: 1 });
    assert.equal((await post(base, "/api/mask-preview", { text: "" })).status, 400);
    assert.equal((await post(base, "/api/mask-preview", { text: "x".repeat(20_001) })).status, 400);
    assert.equal((await post(base, "/api/mask-preview", null, "{not-json")).status, 400);
    const wrongMethod = await fetch(`${base}/api/mask-preview`);
    assert.equal(wrongMethod.status, 405);
    assert.equal(wrongMethod.headers.get("allow"), "POST");
  });
});

test("route preview uses configured member, plans, and providers", async () => {
  const gateway = { member: { status: "active", planId: "pro" }, plans, providers };
  await withServer({ status: "active", gatewayUrl, gateway }, async (base) => {
    const response = await post(base, "/api/route-preview", { model: "claude-sonnet" });
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    const result = await response.json();
    assert.equal(result.decision, "route");
    assert.equal(result.primary, "primary");
    assert.deepEqual(result.fallbacks, ["fallback"]);
    assert.deepEqual(result.candidates.map((candidate) => candidate.id), ["primary", "fallback"]);
    assert.equal((await post(base, "/api/route-preview", { model: "   " })).status, 400);
  });
  await withServer(
    { status: "active", gatewayUrl, gateway: { member: { status: "active", planId: "free" }, plans, providers } },
    async (base) => {
      const result = await (await post(base, "/api/route-preview", { model: "claude-sonnet" })).json();
      assert.deepEqual(result, { decision: "deny", reason: "missing-entitlement", model: "claude-sonnet" });
    }
  );
  await withServer({ status: "active", gatewayUrl: "" }, async (base) => {
    const response = await post(base, "/api/route-preview", { model: "claude-sonnet" });
    assert.equal(response.status, 503);
    assert.deepEqual(await response.json(), { error: "gateway_not_configured" });
  });
});

test("agent config uses real connection rules and local placeholder key", async () => {
  await withServer({ status: "active", gatewayUrl, gateway: {} }, async (base) => {
    const openai = await post(base, "/api/agent-config", { protocol: "openai" });
    assert.equal(openai.status, 200);
    assert.equal(openai.headers.get("cache-control"), "no-store");
    assert.deepEqual(await openai.json(), {
      protocol: "openai",
      gatewayUrl,
      env: {
        OPENAI_BASE_URL: `${gatewayUrl}/v1`,
        OPENAI_API_KEY: "baton-local",
      },
    });
    const anthropic = await post(base, "/api/agent-config", { protocol: "anthropic" });
    assert.deepEqual((await anthropic.json()).env, {
      ANTHROPIC_BASE_URL: gatewayUrl,
      ANTHROPIC_API_KEY: "baton-local",
    });
    assert.equal((await post(base, "/api/agent-config", { protocol: "unknown" })).status, 400);
    const wrongMethod = await fetch(`${base}/api/agent-config`);
    assert.equal(wrongMethod.status, 405);
    assert.equal(wrongMethod.headers.get("allow"), "POST");
  });
  await withServer({ status: "active", gatewayUrl: "" }, async (base) => {
    const response = await post(base, "/api/agent-config", { protocol: "openai" });
    assert.equal(response.status, 422);
    assert.deepEqual(await response.json(), { error: "gateway_url_not_configured" });
  });
  assert.throws(
    () => createBatonServer({ status: "active", gatewayUrl: "http://192.168.1.8:8787" }),
    /loopback/
  );
  assert.throws(
    () => createBatonServer({ status: "active", gatewayUrl: "http://user:pass@127.0.0.1:8787" }),
    /credentials/
  );
});

test("rejects invalid Host, cross-site origins, non-JSON bodies, and oversized payloads", async () => {
  const gateway = { member: { status: "active", planId: "pro" }, plans, providers };
  await withServer({ status: "active", gatewayUrl, gateway }, async (base) => {
    const badHost = await rawRequest(base, "GET", "/api/state", { Host: "evil.example" });
    assert.equal(badHost.status, 403);
    assert.deepEqual(JSON.parse(badHost.body), { error: "invalid_host" });
    const badHostRoot = await rawRequest(base, "GET", "/", { Host: "127.0.0.1.evil.example" });
    assert.equal(badHostRoot.status, 403);
    const validHost = await rawRequest(base, "GET", "/healthz", {});
    assert.equal(validHost.status, 200);

    const badOrigin = await rawRequest(
      base,
      "POST",
      "/api/mask-preview",
      { "content-type": "application/json", Origin: "http://evil.example" },
      JSON.stringify({ text: "secret" })
    );
    assert.equal(badOrigin.status, 403);
    assert.deepEqual(JSON.parse(badOrigin.body), { error: "invalid_origin" });

    const crossSite = await rawRequest(
      base,
      "POST",
      "/api/route-preview",
      { "content-type": "application/json", "sec-fetch-site": "cross-site" },
      JSON.stringify({ model: "claude-sonnet" })
    );
    assert.equal(crossSite.status, 403);

    const sameOrigin = await rawRequest(
      base,
      "POST",
      "/api/route-preview",
      { "content-type": "application/json", Origin: base, "sec-fetch-site": "same-origin" },
      JSON.stringify({ model: "claude-sonnet" })
    );
    assert.equal(sameOrigin.status, 200);
    assert.equal(JSON.parse(sameOrigin.body).decision, "route");

    const wrongType = await rawRequest(
      base,
      "POST",
      "/api/mask-preview",
      { "content-type": "text/plain" },
      JSON.stringify({ text: "secret" })
    );
    assert.equal(wrongType.status, 415);
    assert.deepEqual(JSON.parse(wrongType.body), { error: "unsupported_media_type" });
    const missingType = await rawRequest(
      base,
      "POST",
      "/api/agent-config",
      {},
      JSON.stringify({ protocol: "openai" })
    );
    assert.equal(missingType.status, 415);

    const head = await rawRequest(base, "HEAD", "/api/mask-preview", {});
    assert.equal(head.status, 405);
    assert.equal(head.headers.allow, "POST");
    assert.equal(head.body, "");

    const large = await post(base, "/api/mask-preview", { text: "x".repeat(1_048_576) });
    assert.equal(large.status, 413);
    assert.deepEqual(await large.json(), { error: "payload_too_large" });
  });
});

test("gateway config is validated, loaded from BATON_GATEWAY_CONFIG, and hidden from state", async () => {
  assert.throws(() => buildGatewayFromConfig(null), /must be an object/);
  assert.throws(() => buildGatewayFromConfig({ unknown: 1 }), /Unknown gateway configuration key/);
  assert.throws(
    () => buildGatewayFromConfig({ member: { status: "", planId: "pro" } }),
    /member/
  );
  assert.throws(
    () => buildGatewayFromConfig({ plans: { pro: { id: "other", capabilities: [] } } }),
    /mismatched id/
  );
  const provider = { id: "primary", models: ["claude-sonnet"], priority: 10 };
  assert.throws(
    () => buildGatewayFromConfig({ providers: [provider, provider] }),
    /Duplicate gateway provider/
  );
  assert.throws(
    () => buildGatewayFromConfig({ upstreams: { missing: { baseUrl: "http://127.0.0.1:1" } } }),
    /unknown provider/
  );
  assert.throws(
    () =>
      buildGatewayFromConfig({
        providers: [provider],
        upstreams: { primary: { baseUrl: "ftp://127.0.0.1:1" } },
      }),
    /http or https/
  );
  assert.throws(
    () =>
      buildGatewayFromConfig({
        providers: [provider],
        upstreams: { primary: { baseUrl: "http://user:pass@127.0.0.1:1" } },
      }),
    /credentials/
  );
  assert.throws(() => buildGatewayFromConfig({ masking: "yes" }), /boolean/);
  const built = buildGatewayFromConfig({
    member: { status: "active", planId: "pro" },
    plans: { pro: { id: "pro", capabilities: ["api-gateway", "smart-routing"] } },
    providers: [provider],
    upstreams: { primary: { baseUrl: "http://127.0.0.1:1" } },
    masking: true,
  });
  assert.ok(Object.isFrozen(built));
  assert.ok(Object.isFrozen(built.providers));
  assert.ok(built.masker);

  await withTempDir(async (directory) => {
    const invalidPath = join(directory, "invalid.json");
    writeFileSync(invalidPath, "{ invalid secret-marker");
    assert.throws(
      () => loadGatewayConfig(invalidPath),
      (error) =>
        error.message === "Invalid Baton gateway configuration." &&
        !error.message.includes("secret-marker")
    );

    const configPath = join(directory, "gateway.json");
    writeFileSync(
      configPath,
      JSON.stringify({
        member: { status: "active", planId: "pro" },
        plans: { pro: { id: "pro", capabilities: ["api-gateway", "smart-routing"] } },
        providers: [
          {
            id: "primary",
            models: ["claude-sonnet"],
            priority: 10,
            weight: 10,
            remainingQuota: 5,
          },
        ],
        upstreams: { primary: { baseUrl: "http://127.0.0.1:9999", headers: { "x-secret": "hidden" } } },
        masking: true,
      })
    );
    const { child, base } = await startCli({
      BATON_GATEWAY_CONFIG: configPath,
      BATON_GATEWAY_URL: gatewayUrl,
    });
    try {
      const stateText = await (await fetch(`${base}/api/state`)).text();
      assert.equal(stateText.includes("http://127.0.0.1:9999"), false);
      assert.equal(stateText.includes("hidden"), false);
      const state = JSON.parse(stateText);
      assert.equal(state.gateway.configured, true);
      assert.deepEqual(state.gateway.member, { status: "active", planId: "pro" });
      assert.equal(state.gateway.plans[0].id, "pro");
      assert.equal(state.gateway.providers[0].id, "primary");
      assert.equal(state.gateway.providers[0].upstreamConfigured, true);
      assert.equal(state.gateway.masking, true);
      const route = await post(base, "/api/route-preview", { model: "claude-sonnet" });
      assert.equal(route.status, 200);
      const result = await route.json();
      assert.equal(result.decision, "route");
      assert.equal(result.primary, "primary");
    } finally {
      if (child.exitCode === null) {
        await new Promise((resolveExit) => {
          child.once("exit", resolveExit);
          child.kill();
        });
      }
    }

    const badConfigPath = join(directory, "bad-config.json");
    writeFileSync(badConfigPath, JSON.stringify({ masking: "not-a-boolean-secret-marker" }));
    const failure = await new Promise((resolveFailure) => {
      const child = spawn(process.execPath, [serverEntry, "--port", "0"], {
        env: { ...process.env, BATON_GATEWAY_CONFIG: badConfigPath },
        stdio: ["ignore", "pipe", "pipe"],
      });
      let stderr = "";
      child.stderr.setEncoding("utf8");
      child.stderr.on("data", (chunk) => {
        stderr += chunk;
      });
      child.once("exit", (code) => resolveFailure({ code, stderr }));
    });
    assert.equal(failure.code, 64);
    assert.match(failure.stderr, /Invalid Baton gateway configuration/);
    assert.equal(failure.stderr.includes("not-a-boolean-secret-marker"), false);
  });
});
