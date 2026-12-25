import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SKIPPED_DIRECTORIES = new Set([
  "tests",
  "node_modules",
  ".git",
  "target",
  "dist",
  "__pycache__",
]);
const SKIPPED_FILES = new Set(["scripts/privacy-check.mjs"]);

const FORBIDDEN_NAMES = Object.freeze([
  /(?:^|\/)\.env(?:\.|$)/,
  /(?:^|\/)id_(?:rsa|ed25519)$/,
  /\.(?:pem|p12|pfx|key)$/,
  /(?:^|\/)(?:credentials?|secrets?)\.json$/,
]);

const FORBIDDEN_CONTENT = Object.freeze([
  { rule: "private-key", pattern: /-----BEGIN [A-Z ]*PRIVATE KEY-----/ },
  { rule: "aws-access-key", pattern: /\b(?:AKIA|ASIA)[0-9A-Z]{16}\b/ },
  { rule: "github-token", pattern: /\bgh[pousr]_[A-Za-z0-9]{20,}\b/ },
  { rule: "slack-token", pattern: /\bxox[baprs]-[A-Za-z0-9-]{20,}\b/ },
  { rule: "api-key", pattern: /\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}\b/ },
  { rule: "windows-home-path", pattern: /[A-Za-z]:\\Users\\[^\\\s]+/ },
  { rule: "unix-home-path", pattern: /\/home\/[a-z][a-z0-9_-]+\// },
]);

export function scanPrivacy(root = productRoot) {
  const findings = [];
  walk(root, root, findings);
  return Object.freeze(findings.map((finding) => Object.freeze(finding)));
}

function walk(root, directory, findings) {
  const entries = readdirSync(directory, { withFileTypes: true }).sort((left, right) =>
    left.name < right.name ? -1 : left.name > right.name ? 1 : 0,
  );
  for (const entry of entries) {
    const fullPath = join(directory, entry.name);
    const relativePath = relative(root, fullPath).replaceAll("\\", "/");
    if (entry.isDirectory()) {
      if (SKIPPED_DIRECTORIES.has(entry.name) || entry.name.startsWith(".tmp-")) {
        continue;
      }
      walk(root, fullPath, findings);
      continue;
    }
    if (!entry.isFile() || SKIPPED_FILES.has(relativePath)) {
      continue;
    }
    if (FORBIDDEN_NAMES.some((pattern) => pattern.test(relativePath))) {
      findings.push({ file: relativePath, rule: "forbidden-file" });
    }
    if (/\.(?:png|jpg|jpeg|ico|woff2?|bin|exe)$/i.test(relativePath)) {
      continue;
    }
    const content = readFileSync(fullPath, "utf8");
    for (const { rule, pattern } of FORBIDDEN_CONTENT) {
      if (pattern.test(content)) {
        findings.push({ file: relativePath, rule });
      }
    }
  }
}

function main() {
  const findings = scanPrivacy(productRoot);
  if (findings.length > 0) {
    for (const finding of findings) {
      process.stderr.write(`Baton privacy check failed: ${finding.file} (${finding.rule})\n`);
    }
    process.exit(65);
  }
  process.stdout.write("Baton privacy check passed.\n");
}

const isMain =
  process.argv[1] !== undefined &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url;

if (isMain) {
  main();
}
