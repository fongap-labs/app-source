import assert from "node:assert/strict";
import { test } from "node:test";
import { AGENT_PROTOCOLS, createAgentConnection } from "../src/agents.mjs";

test("supported agent protocols cover OpenAI, Anthropic and Gemini compatible clients", () => {
  assert.deepEqual([...AGENT_PROTOCOLS], ["openai", "anthropic", "gemini"]);
});

test("generates protocol-specific loopback environment variables", () => {
  const openai = createAgentConnection({
    protocol: "openai",
    gatewayUrl: "http://127.0.0.1:8787/",
    apiKey: "baton-local",
  });
  assert.deepEqual(openai, {
    protocol: "openai",
    gatewayUrl: "http://127.0.0.1:8787",
    env: { OPENAI_BASE_URL: "http://127.0.0.1:8787/v1", OPENAI_API_KEY: "baton-local" },
  });
  assert.ok(Object.isFrozen(openai));
  assert.ok(Object.isFrozen(openai.env));

  assert.deepEqual(
    createAgentConnection({
      protocol: "anthropic",
      gatewayUrl: "http://localhost:8787",
      apiKey: "baton-local",
    }).env,
    { ANTHROPIC_BASE_URL: "http://localhost:8787", ANTHROPIC_API_KEY: "baton-local" }
  );
  assert.deepEqual(
    createAgentConnection({
      protocol: "gemini",
      gatewayUrl: "https://[::1]:8787",
      apiKey: "baton-local",
    }).env,
    { GOOGLE_GEMINI_BASE_URL: "https://[::1]:8787", GEMINI_API_KEY: "baton-local" }
  );
});

test("rejects remote hosts, credentials in URLs, paths and non-http schemes", () => {
  for (const gatewayUrl of [
    "https://api.example.com",
    "http://192.168.1.10:8787",
    "http://user:pass@127.0.0.1:8787",
    "http://127.0.0.1:8787/v1",
    "http://127.0.0.1:8787?x=1",
    "http://127.0.0.1:8787#frag",
    "ftp://127.0.0.1:8787",
    "not a url",
    "",
    null,
  ]) {
    assert.throws(
      () =>
        createAgentConnection({
          protocol: "openai",
          gatewayUrl,
          apiKey: "baton-local",
        }),
      /Gateway URL|http or https|credentials|loopback|origin without/,
      String(gatewayUrl)
    );
  }
});

test("rejects unknown protocols and invalid API keys", () => {
  assert.throws(
    () =>
      createAgentConnection({
        protocol: "unknown",
        gatewayUrl: "http://127.0.0.1:8787",
        apiKey: "baton-local",
      }),
    /Unsupported agent protocol/
  );
  for (const apiKey of ["", "   ", "bad key", "bad\nkey", null]) {
    assert.throws(
      () =>
        createAgentConnection({
          protocol: "openai",
          gatewayUrl: "http://127.0.0.1:8787",
          apiKey,
        }),
      /API key must be a non-empty string without whitespace/
    );
  }
});
