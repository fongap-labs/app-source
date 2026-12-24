import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { scanPrivacy } from "../scripts/privacy-check.mjs";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const fromCodes = (codes) => String.fromCharCode(...codes);

test("product files pass the privacy scan", () => {
  assert.deepEqual(scanPrivacy(productRoot), []);
});

test("privacy scan flags forbidden files and secret-like content", () => {
  const directory = mkdtempSync(join(productRoot, ".tmp-privacy-"));
  try {
    mkdirSync(join(directory, "nested"));
    writeFileSync(join(directory, ".env"), "TOKEN=value\n");
    writeFileSync(join(directory, "nested", "id_rsa"), "not a real key\n");
    writeFileSync(join(directory, "cert.pem"), "not a real cert\n");
    writeFileSync(join(directory, "credentials.json"), "{}\n");
    writeFileSync(
      join(directory, "leak.txt"),
      [
        fromCodes([45, 45, 45, 45, 45, 66, 69, 71, 73, 78, 32, 79, 80, 69, 78, 83, 83, 72, 32, 80, 82, 73, 86, 65, 84, 69, 32, 75, 69, 89, 45, 45, 45, 45, 45]),
        fromCodes([65, 75, 73, 65, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80]),
        "ghp_" + "a".repeat(24),
        "xoxb-" + "b".repeat(24),
        "sk-ant-" + "c".repeat(24),
        "C:" + String.fromCharCode(92) + "Users" + String.fromCharCode(92) + "alice" + String.fromCharCode(92) + "project",
        fromCodes([47, 104, 111, 109, 101, 47, 97, 108, 105, 99, 101, 47, 112, 114, 111, 106, 101, 99, 116]),
      ].join("\n")
    );
    writeFileSync(join(directory, "clean.md"), "clean documentation\n");

    const findings = scanPrivacy(directory);
    const pairs = findings.map((finding) => `${finding.file}:${finding.rule}`);
    for (const expected of [
      ".env:forbidden-file",
      "nested/id_rsa:forbidden-file",
      "cert.pem:forbidden-file",
      "credentials.json:forbidden-file",
      "leak.txt:private-key",
      "leak.txt:aws-access-key",
      "leak.txt:github-token",
      "leak.txt:slack-token",
      "leak.txt:api-key",
      "leak.txt:windows-home-path",
      "leak.txt:unix-home-path",
    ]) {
      assert.ok(pairs.includes(expected), `missing finding ${expected}`);
    }
    assert.ok(!pairs.some((pair) => pair.startsWith("clean.md")));
    assert.ok(Object.isFrozen(findings));
    assert.ok(Object.isFrozen(findings[0]));
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("privacy scan skips test directories and temporary build directories", () => {
  const directory = mkdtempSync(join(productRoot, ".tmp-privacy-skip-"));
  try {
    mkdirSync(join(directory, "tests"));
    writeFileSync(join(directory, "tests", "fixture.txt"), "ghp_" + "d".repeat(24));
    mkdirSync(join(directory, ".tmp-build-1"));
    writeFileSync(join(directory, ".tmp-build-1", "out.txt"), "sk-ant-" + "e".repeat(24));
    writeFileSync(join(directory, "ok.txt"), "clean\n");
    assert.deepEqual(scanPrivacy(directory), []);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
