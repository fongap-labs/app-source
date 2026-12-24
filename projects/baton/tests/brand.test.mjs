import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { BRAND_TOKENS } from "../src/tokens.mjs";

const icon = readFileSync(new URL("../assets/icon.svg", import.meta.url), "utf8");

test("brand tokens expose the approved brand palette and are immutable", () => {
  assert.equal(BRAND_TOKENS.color.brand, "#2458CC");
  assert.equal(BRAND_TOKENS.color.onBrand, "#FFFFFF");
  assert.equal(BRAND_TOKENS.icon.size, 1024);
  assert.equal(BRAND_TOKENS.icon.cornerRadius, 232);
  assert.ok(Object.isFrozen(BRAND_TOKENS));
  assert.ok(Object.isFrozen(BRAND_TOKENS.color));
  assert.ok(Object.isFrozen(BRAND_TOKENS.icon));
});

test("app icon uses the brand tokens and stays accessible", () => {
  assert.match(icon, /viewBox="0 0 1024 1024"/);
  assert.match(icon, /role="img"/);
  assert.match(icon, /<title id="baton-icon-title">Baton<\/title>/);
  assert.ok(icon.includes(`fill="${BRAND_TOKENS.color.brand}"`));
  assert.ok(icon.includes(`stroke="${BRAND_TOKENS.color.onBrand}"`));
  assert.ok(icon.includes(`rx="${BRAND_TOKENS.icon.cornerRadius}"`));
  assert.ok(icon.includes('stroke-linecap="round"'));
  assert.ok(icon.includes('stroke-linejoin="round"'));
});
