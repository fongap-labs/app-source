import assert from "node:assert/strict";
import { test } from "node:test";
import { renderClientDocument } from "../src/client.mjs";
import { BRAND_TOKENS } from "../src/tokens.mjs";

test("renders the Chinese minimal client shell with brand icon and navigation", () => {
  const html = renderClientDocument({ locale: "zh-CN", status: "active" });
  assert.match(html, /^<!doctype html>/);
  assert.match(html, /<html lang="zh-CN">/);
  assert.match(html, /<meta name="viewport" content="width=device-width, initial-scale=1">/);
  assert.match(html, /<link rel="icon" href="\.\.\/assets\/icon\.svg" type="image\/svg\+xml">/);
  assert.ok(html.includes('<img class="brand-icon" src="../assets/icon.svg"'));
  assert.ok(html.includes("<h1>Baton</h1>"));
  assert.ok(html.includes("智能 AI 权益网关"));
  assert.ok(html.includes("会员权益"));
  assert.ok(html.includes("API 网关"));
  assert.ok(html.includes("会话脱敏"));
  assert.ok(html.includes("Agent 接入"));
  assert.ok(html.includes("生效中"));
  assert.ok(html.includes('aria-current="true"'));
  assert.ok(html.includes('href="?lang=en"'));
});

test("renders the English shell and blocked status", () => {
  const html = renderClientDocument({ locale: "en", status: "blocked" });
  assert.match(html, /<html lang="en">/);
  assert.ok(html.includes("Smart AI entitlement gateway"));
  assert.ok(html.includes("API Gateway"));
  assert.ok(html.includes("Conversation Masking"));
  assert.ok(html.includes("Agent Access"));
  assert.ok(html.includes("Blocked"));
  assert.ok(html.includes('data-status="blocked"'));
  assert.ok(!html.includes("已阻塞"));
});

test("client styles come from brand tokens and contain no stray hex colors", () => {
  const html = renderClientDocument({ locale: "zh-CN" });
  const style = html.slice(html.indexOf("<style>"), html.indexOf("</style>"));
  const root = style.slice(style.indexOf(":root"), style.indexOf("}") + 1);
  assert.ok(root.includes(`--baton-color-brand: ${BRAND_TOKENS.color.brand}`));
  assert.ok(root.includes(`--baton-color-on-brand: ${BRAND_TOKENS.color.onBrand}`));
  assert.ok(root.includes(`--baton-spacing-md: ${BRAND_TOKENS.spacing.md}`));
  assert.ok(root.includes(`--baton-font-size-md: ${BRAND_TOKENS.fontSize.md}`));
  assert.ok(root.includes(`--baton-radius-md: ${BRAND_TOKENS.radius.md}`));
  assert.equal(root.split("#2458CC").length - 1, 1);
  const rules = style.slice(style.indexOf("}") + 1);
  assert.equal(rules.includes("#"), false, "all colors in rules must use CSS variables");
  assert.ok(rules.includes("var(--baton-color-brand)"));
  assert.ok(rules.includes("var(--baton-color-on-brand)"));
});

test("escapes untrusted gateway URLs and validates options", () => {
  const html = renderClientDocument({
    locale: "en",
    gatewayUrl: 'http://127.0.0.1:8787"><script>alert(1)</script>',
  });
  assert.ok(!html.includes("<script>alert(1)</script>"));
  assert.ok(html.includes("&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;"));
  assert.ok(html.includes("Gateway endpoint"));
  assert.ok(html.includes("Loopback only"));
  assert.equal(renderClientDocument({ locale: "fr" }).includes('<html lang="zh-CN">'), true);
  assert.throws(() => renderClientDocument({ status: "unknown" }), /Unsupported client status/);
  assert.throws(() => renderClientDocument({ gatewayUrl: 42 }), /Gateway URL must be a string/);
});
