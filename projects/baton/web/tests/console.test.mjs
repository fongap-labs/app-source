import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import {
  SUPPORTED_LOCALES,
  createTranslator,
  errorMessageKey,
  hasPlaceholderParity,
  messagesKeys,
  normalizeLocale,
} from "../dist/i18n.js";
import { formatDuration, formatNumber, formatPercent, formatUptime, protocolLabel } from "../dist/format.js";
import { nextThemeChoice, resolveTheme } from "../dist/theme.js";

const webRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(webRoot, "dist");

test("locales are limited to zh-CN and en-US with identical keys and placeholders", () => {
  assert.deepEqual([...SUPPORTED_LOCALES], ["zh-CN", "en-US"]);
  assert.deepEqual(messagesKeys("zh-CN"), messagesKeys("en-US"));
  assert.equal(hasPlaceholderParity("zh-CN"), true);
  assert.equal(hasPlaceholderParity("en-US"), true);
  assert.equal(normalizeLocale("zh-Hans"), "zh-CN");
  assert.equal(normalizeLocale("en"), "en-US");
  assert.equal(normalizeLocale("fr"), null);
  const zh = createTranslator("zh-CN");
  assert.equal(zh("nav.overview"), "概览");
  const en = createTranslator("en-US");
  assert.equal(en("theme.toggleLabel", { theme: en("theme.dark") }), "Appearance: Dark");
  assert.equal(errorMessageKey("UNAUTHORIZED"), "errors.UNAUTHORIZED");
  assert.equal(errorMessageKey("UNKNOWN_CODE"), "errors.requestFailed");
  const navKeys = ["nav.overview", "nav.accounts", "nav.providers", "nav.models", "nav.routing", "nav.access", "nav.privacy", "nav.observability", "nav.settings"];
  const zhLabels = navKeys.map((key) => zh(key));
  assert.deepEqual(zhLabels, ["概览", "账号", "上游", "模型", "路由", "接入", "隐私", "观测", "设置"]);
  assert.ok(zhLabels.every((label) => [...label].length === 2));
  const enLabels = navKeys.map((key) => en(key));
  assert.deepEqual(enLabels, ["Overview", "Accounts", "Upstreams", "Models", "Routing", "Access", "Privacy", "Insights", "Settings"]);
});

test("formatting helpers keep values bounded and readable", () => {
  assert.equal(formatNumber(2486), "2,486");
  assert.equal(formatPercent(99, 100), "99.0%");
  assert.equal(formatPercent(1, 0), "—");
  assert.equal(formatDuration(43), "43 ms");
  assert.equal(formatDuration(2500), "2.5 s");
  assert.equal(formatUptime(3_900_000), "1h 5m");
  assert.equal(protocolLabel("anthropic"), "Anthropic");
});

test("theme choices resolve deterministic light and dark modes", () => {
  assert.equal(resolveTheme("system", true), "dark");
  assert.equal(resolveTheme("system", false), "light");
  assert.equal(resolveTheme("light", true), "light");
  assert.equal(nextThemeChoice("system"), "light");
  assert.equal(nextThemeChoice("light"), "dark");
  assert.equal(nextThemeChoice("dark"), "system");
});

test("built console uses token-driven Baton brand and avoids old stack references", () => {
  const tokens = JSON.parse(readFileSync(join(webRoot, "design", "tokens.json"), "utf8"));
  assert.equal(tokens.brand.primary.toUpperCase(), "#005A9C");
  const css = readFileSync(join(dist, "app.css"), "utf8");
  assert.ok(css.includes("--baton-brand-primary: #005A9C"));
  assert.ok(css.includes("prefers-reduced-motion"));
  assert.ok(css.includes(":focus-visible"));
  assert.ok(css.includes("--baton-color-surface"));
  const html = readFileSync(join(dist, "index.html"), "utf8");
  assert.ok(html.includes('type="module" src="/app.js?client_token=__BATON_CLIENT_TOKEN__"'));
  assert.ok(html.includes('href="/app.css"'));
  assert.ok(html.includes('href="/logo.png" type="image/png"'));
  assert.ok(!/<script(?![^>]*\bsrc=)[^>]*>/i.test(html));
  assert.ok(!/tauri|mihomo|electron/i.test(html));
  const icon = readFileSync(join(dist, "icon.svg"), "utf8");
  assert.ok(icon.includes("#005A9C"));
  assert.deepEqual(
    readFileSync(join(dist, "logo.png")),
    readFileSync(join(webRoot, "..", "assets", "branding", "logo-512.png")),
  );
  const jsFiles = readdirSync(dist).filter((name) => name.endsWith(".js"));
  assert.ok(jsFiles.length >= 6);
  for (const file of jsFiles) {
    const content = readFileSync(join(dist, file), "utf8");
    assert.ok(!/tauri|mihomo|electron/i.test(content), `${file} should not reference excluded runtimes`);
  }
});
