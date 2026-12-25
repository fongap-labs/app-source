import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const webRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(webRoot, "dist");
const tokens = JSON.parse(readFileSync(join(webRoot, "design", "tokens.json"), "utf8"));
const styles = readFileSync(join(webRoot, "src", "styles.css"), "utf8")
  .replaceAll("__baton-mobile__", tokens.layout.mobile)
  .replaceAll("__baton-compact__", tokens.layout.compact);
const indexTemplate = readFileSync(join(webRoot, "src", "index.html"), "utf8");

if (/#[0-9a-fA-F]{3,8}\b/.test(styles)) {
  console.error("web/src/styles.css must use design tokens instead of literal colors.");
  process.exit(65);
}

if (tokens.brand?.primary?.toUpperCase() !== "#005A9C") {
  console.error("Brand primary token must remain #005A9C.");
  process.exit(65);
}
if (tokens.color.light?.brand?.toUpperCase() !== tokens.brand.primary.toUpperCase()) {
  console.error("Light brand palette token must match brand.primary.");
  process.exit(65);
}
for (const [mode, palette] of Object.entries(tokens.color)) {
  checkContrast(mode, palette.text, palette.surface, "text/surface", 4.5);
  checkContrast(mode, palette.textMuted, palette.surface, "textMuted/surface", 4.5);
  checkContrast(mode, palette.textMuted, palette.surfaceMuted, "textMuted/surfaceMuted", 4.5);
  checkContrast(mode, palette.onBrand, palette.brand, "onBrand/brand", 4.5);
  checkContrast(mode, palette.danger, palette.dangerMuted, "danger/dangerMuted", 4.5);
  checkContrast(mode, palette.warning, palette.warningMuted, "warning/warningMuted", 4.5);
  checkContrast(mode, palette.success, palette.successMuted, "success/successMuted", 4.5);
}

rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });

const css = renderTokens(tokens) + "\n" + styles;
writeFileSync(join(dist, "app.css"), css, "utf8");
writeFileSync(join(dist, "icon.svg"), renderIcon(tokens.brand.primary, tokens.color.light.onBrand), "utf8");
writeFileSync(join(dist, "index.html"), indexTemplate, "utf8");

const tscPath = join(webRoot, "node_modules", "typescript", "bin", "tsc");
const result = spawnSync(process.execPath, [tscPath, "-p", join(webRoot, "tsconfig.json")], {
  cwd: webRoot,
  stdio: "inherit",
});
if (result.error) {
  console.error(`Unable to run TypeScript compiler: ${result.error.message}`);
  process.exit(65);
}
if (result.status !== 0) {
  process.exit(result.status ?? 65);
}
for (const file of ["app.js", "app.css", "index.html", "icon.svg"]) {
  if (!existsSync(join(dist, file))) {
    console.error(`Web build is missing dist/${file}.`);
    process.exit(65);
  }
}
const jsFiles = readdirSync(dist).filter((name) => name.endsWith(".js"));
process.stdout.write(`Built console assets: ${jsFiles.length} JS files.\n`);

function renderTokens(value) {
  const light = value.color.light;
  const dark = value.color.dark;
  const lines = [":root {"];
  lines.push(`  color-scheme: light;`);
  lines.push(`  --baton-brand-primary: ${value.brand.primary};`);
  for (const [key, token] of Object.entries(light)) {
    lines.push(`  --baton-color-${kebab(key)}: ${token};`);
  }
  for (const [key, token] of Object.entries(value.spacing)) {
    lines.push(`  --baton-space-${kebab(key)}: ${token};`);
  }
  for (const [key, token] of Object.entries(value.typography.size)) {
    lines.push(`  --baton-text-${kebab(key)}: ${token};`);
  }
  lines.push(`  --baton-font-sans: ${value.typography.fontFamily};`);
  lines.push(`  --baton-font-mono: ${value.typography.monoFamily};`);
  lines.push(`  --baton-line-tight: ${value.typography.lineTight};`);
  lines.push(`  --baton-line-normal: ${value.typography.lineNormal};`);
  for (const [key, token] of Object.entries(value.radius)) {
    lines.push(`  --baton-radius-${kebab(key)}: ${token};`);
  }
  for (const [key, token] of Object.entries(value.border)) {
    lines.push(`  --baton-border-${kebab(key)}: ${token};`);
  }
  for (const [key, token] of Object.entries(value.layout)) {
    lines.push(`  --baton-layout-${kebab(key)}: ${token};`);
  }
  for (const [key, token] of Object.entries(value.component ?? {})) {
    lines.push(`  --baton-component-${kebab(key)}: ${token};`);
  }
  for (const [key, token] of Object.entries(value.motion)) {
    lines.push(`  --baton-motion-${kebab(key)}: ${token};`);
  }
  lines.push("}");
  lines.push(':root[data-theme="dark"] {');
  lines.push(`  color-scheme: dark;`);
  for (const [key, token] of Object.entries(dark)) {
    lines.push(`  --baton-color-${kebab(key)}: ${token};`);
  }
  lines.push("}");
  lines.push("@media (prefers-color-scheme: dark) {");
  lines.push('  :root:not([data-theme]) {');
  lines.push(`    color-scheme: dark;`);
  for (const [key, token] of Object.entries(dark)) {
    lines.push(`    --baton-color-${kebab(key)}: ${token};`);
  }
  lines.push("  }");
  lines.push("}");
  return lines.join("\n");
}

function kebab(value) {
  return value.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
}

function renderIcon(color, stroke) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024" role="img" aria-labelledby="baton-icon-title">
  <title id="baton-icon-title">Baton</title>
  <rect width="1024" height="1024" rx="232" fill="${color}"/>
  <g fill="none" stroke="${stroke}" stroke-width="64" stroke-linecap="round" stroke-linejoin="round">
    <path d="M512 856 L506 598"/>
    <path d="M464 600 L208 328"/>
    <path d="M550 592 L816 322"/>
    <path d="M492 588 C486 462 508 312 606 182"/>
  </g>
</svg>
`;
}

function checkContrast(mode, foreground, background, label, minimum) {
  const ratio = contrastRatio(foreground, background);
  if (ratio < minimum) {
    console.error(`Token contrast failure (${mode}) ${label}: ${ratio.toFixed(2)} < ${minimum}`);
    process.exit(65);
  }
}

function contrastRatio(first, second) {
  const a = luminance(first);
  const b = luminance(second);
  const lighter = Math.max(a, b);
  const darker = Math.min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

function luminance(hex) {
  const value = hex.replace("#", "");
  const normalized = value.length === 3 ? value.split("").map((c) => c + c).join("") : value;
  const channels = [0, 2, 4].map((offset) => parseInt(normalized.slice(offset, offset + 2), 16) / 255);
  const linear = channels.map((channel) => (channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4));
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
}
