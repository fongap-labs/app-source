import assert from "node:assert/strict";
import { test } from "node:test";
import {
  createTranslator,
  DEFAULT_LOCALE,
  normalizeLocale,
  SUPPORTED_LOCALES,
  translationKeys,
} from "../src/i18n.mjs";

test("supported locales are Chinese and English with identical key sets", () => {
  assert.deepEqual([...SUPPORTED_LOCALES], ["zh-CN", "en"]);
  assert.equal(DEFAULT_LOCALE, "zh-CN");
  assert.deepEqual(translationKeys("zh-CN"), translationKeys("en"));
  assert.ok(translationKeys("zh-CN").includes("app.name"));
});

test("translates Chinese and English strings", () => {
  const zh = createTranslator("zh-CN");
  const en = createTranslator("en");
  assert.equal(zh.locale, "zh-CN");
  assert.equal(en.locale, "en");
  assert.equal(zh.t("app.tagline"), "智能 AI 权益网关");
  assert.equal(en.t("app.tagline"), "Smart AI entitlement gateway");
  assert.equal(zh.t("status.blocked"), "已阻塞");
  assert.equal(en.t("status.blocked"), "Blocked");
  assert.ok(Object.isFrozen(zh));
  assert.ok(Object.isFrozen(en));
});

test("normalizes locale variants and falls back to the default locale", () => {
  assert.equal(normalizeLocale("zh"), "zh-CN");
  assert.equal(normalizeLocale("zh-cn"), "zh-CN");
  assert.equal(normalizeLocale("zh-TW"), "zh-CN");
  assert.equal(normalizeLocale("en-US"), "en");
  assert.equal(normalizeLocale("EN"), "en");
  assert.equal(normalizeLocale("fr"), null);
  assert.equal(normalizeLocale(null), null);
  assert.equal(createTranslator("fr-FR").locale, DEFAULT_LOCALE);
  assert.equal(createTranslator(undefined).locale, DEFAULT_LOCALE);
  assert.equal(createTranslator("en-GB").t("nav.settings"), "Settings");
});

test("interpolates parameters and fails closed on missing keys or parameters", () => {
  const zh = createTranslator("zh-CN");
  const en = createTranslator("en");
  assert.equal(zh.t("route.primary", { provider: "primary" }), "主路由：primary");
  assert.equal(en.t("route.fallback", { provider: "secondary" }), "Fallback: secondary");
  assert.throws(() => en.t("missing.key"), /Unknown translation key/);
  assert.throws(() => en.t(""), /Translation key must be a non-empty string/);
  assert.throws(() => en.t("route.primary"), /Missing translation parameter: provider/);
  assert.throws(() => en.t("app.name", null), /Translation parameters must be an object/);
  assert.throws(() => en.t("app.name", []), /Translation parameters must be an object/);
});
