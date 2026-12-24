import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const productRoot = new URL("../", import.meta.url);
const manifest = JSON.parse(readFileSync(new URL("upstream.json", productRoot), "utf8"));
const notices = readFileSync(new URL("THIRD_PARTY_NOTICES.md", productRoot), "utf8");

test("upstream pin records the approved MIT project at an immutable commit", () => {
  assert.equal(manifest.schema_version, 1);
  assert.equal(manifest.update_policy, "pull-request-only");
  assert.deepEqual(Object.keys(manifest).sort(), ["schema_version", "update_policy", "upstream"]);
  assert.deepEqual(Object.keys(manifest.upstream).sort(), ["commit", "license", "repository", "url"]);
  assert.equal(manifest.upstream.repository, "yetone/magpie");
  assert.equal(manifest.upstream.url, "https://github.com/yetone/magpie");
  assert.equal(manifest.upstream.license, "MIT");
  assert.match(manifest.upstream.commit, /^[0-9a-f]{40}$/);
});

test("third-party notices mirror the pinned upstream commit and license", () => {
  assert.ok(notices.includes("yetone/magpie"));
  assert.ok(notices.includes(manifest.upstream.commit));
  assert.ok(notices.includes("MIT"));
  assert.ok(notices.includes("upstream.json"));
  assert.ok(notices.includes("https://github.com/yetone/magpie/blob/main/LICENSE"));
});
