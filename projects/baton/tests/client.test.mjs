import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { CLIENT_CSS, renderClientDocument } from "../src/client.mjs";
import { BRAND_TOKENS } from "../src/tokens.mjs";

test("renders the Chinese console with real navigation and interactive tools", () => {
  const html = renderClientDocument({ locale: "zh-CN", status: "active" });
  assert.match(html, /^<!doctype html>/);
  assert.match(html, /<html lang="zh-CN">/);
  assert.match(html, /<meta name="viewport" content="width=device-width, initial-scale=1">/);
  assert.match(html, /<link rel="icon" href="\/icon\.svg" type="image\/svg\+xml">/);
  assert.match(html, /<link rel="stylesheet" href="\/app\.css">/);
  assert.ok(html.includes('<script type="module" src="/app.js"></script>'));
  assert.ok(html.includes('<script type="application/json" id="baton-messages">'));
  assert.equal(html.includes("<style>"), false);
  assert.equal(html.includes("onclick="), false);
  const embedded = html.match(/<script type="application\/json" id="baton-messages">([\s\S]*?)<\/script>/);
  assert.ok(embedded);
  const messages = JSON.parse(embedded[1]);
  assert.equal(messages["nav.settings"], "设置");
  assert.equal(messages["routing.title"], "智能分流");
  assert.ok(!embedded[1].includes("</script>"));
  assert.ok(html.includes('<img class="brand-icon" src="/icon.svg"'));
  assert.ok(html.includes("智能 AI 权益网关"));
  assert.ok(html.includes("运行概览"));
  assert.ok(html.includes("会员权益"));
  assert.ok(html.includes("API 网关"));
  assert.ok(html.includes("智能分流"));
  assert.ok(html.includes("会话脱敏"));
  assert.ok(html.includes("Agent 接入"));
  assert.ok(html.includes("生效中"));
  assert.ok(html.includes("BATON_GATEWAY_CONFIG"));
  for (const view of ["overview", "members", "gateway", "routing", "masking", "agents", "settings"]) {
    assert.ok(html.includes(`data-view="${view}"`));
  }
  assert.ok(html.includes('id="routeForm"'));
  assert.ok(html.includes('id="maskForm"'));
  assert.ok(html.includes('id="agentForm"'));
  assert.ok(html.includes('data-goto="masking"'));
  assert.ok(html.includes('aria-current="true"'));
  assert.ok(html.includes('href="/?lang=en"'));
  assert.ok(html.includes('class="quick-desc"'));
  assert.ok(html.includes('id="themeToggle"'));
  assert.equal(html.includes('id="themeToggle" aria-label='), false);
  const ids = [...html.matchAll(/\sid="([^"]+)"/g)].map((match) => match[1]);
  assert.equal(new Set(ids).size, ids.length, "document element ids must be unique");
});

test("renders the English console and blocked status", () => {
  const html = renderClientDocument({ locale: "en", status: "blocked" });
  assert.match(html, /<html lang="en">/);
  assert.ok(html.includes("Smart AI entitlement gateway"));
  assert.ok(html.includes("Overview"));
  assert.ok(html.includes("API Gateway"));
  assert.ok(html.includes("Conversation Masking"));
  assert.ok(html.includes("Agent Access"));
  assert.ok(html.includes("Blocked"));
  assert.ok(html.includes('data-status="blocked"'));
  assert.ok(!html.includes("已阻塞"));
});

test("client stylesheet comes from brand tokens and contains no stray hex colors", () => {
  const tokenBlocks =
    CLIENT_CSS.match(/:root(?::not\(\[data-theme\]\)|\[data-theme="dark"\])?\s*\{[^}]*\}/g) ?? [];
  assert.equal(tokenBlocks.length, 3);
  assert.ok(tokenBlocks[0].includes("color-scheme: light"));
  assert.ok(tokenBlocks[0].includes(`--baton-color-brand: ${BRAND_TOKENS.color.brand}`));
  assert.ok(tokenBlocks[0].includes(`--baton-spacing-md: ${BRAND_TOKENS.spacing.md}`));
  assert.ok(tokenBlocks[0].includes(`--baton-font-size-md: ${BRAND_TOKENS.fontSize.md}`));
  assert.ok(tokenBlocks[0].includes(`--baton-radius-md: ${BRAND_TOKENS.radius.md}`));
  assert.ok(tokenBlocks[1].includes("color-scheme: dark"));
  assert.ok(tokenBlocks[1].includes(`--baton-color-brand: ${BRAND_TOKENS.darkColor.brand}`));
  assert.ok(tokenBlocks[2].includes(`--baton-color-brand: ${BRAND_TOKENS.darkColor.brand}`));
  let rules = CLIENT_CSS;
  for (const block of tokenBlocks) {
    rules = rules.replace(block, "");
  }
  assert.equal(rules.includes("#"), false, "all colors in rules must use CSS variables");
  assert.ok(rules.includes("var(--baton-color-brand)"));
  assert.ok(rules.includes("var(--baton-color-success)"));
  assert.ok(rules.includes("var(--baton-color-warning)"));
  assert.ok(rules.includes("var(--baton-color-danger)"));
});

test("escapes untrusted gateway URLs and validates options", () => {
  const html = renderClientDocument({
    locale: "en",
    gatewayUrl: 'http://127.0.0.1:8787"><script>alert(1)</script>',
  });
  assert.ok(!html.includes("<script>alert(1)</script>"));
  assert.ok(html.includes("http://127.0.0.1:8787&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;"));
  assert.ok(html.includes("Gateway connection"));
  assert.ok(html.includes("Local address") === false);
  assert.equal(renderClientDocument({ locale: "fr" }).includes('<html lang="zh-CN">'), true);
  assert.throws(() => renderClientDocument({ status: "unknown" }), /Unsupported client status/);
  assert.throws(() => renderClientDocument({ gatewayUrl: 42 }), /Gateway URL must be a string/);
});

test("client runtime source is external and has no unsafe HTML insertion", () => {
  const source = readFileSync(new URL("../src/client-app.mjs", import.meta.url), "utf8");
  for (const endpoint of ["/api/state", "/api/mask-preview", "/api/route-preview", "/api/agent-config"]) {
    assert.ok(source.includes(endpoint), `runtime must call ${endpoint}`);
  }
  assert.ok(source.includes("fetchImpl("));
  assert.ok(source.includes('addEventListener("submit"'));
  assert.ok(source.includes("localStorage"));
  assert.equal(source.includes("innerHTML"), false);
  assert.equal(source.includes("eval("), false);
  assert.equal(source.includes("insertAdjacentHTML"), false);
});
