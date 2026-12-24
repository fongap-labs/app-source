import { createTranslator } from "./i18n.mjs";
import { BRAND_TOKENS } from "./tokens.mjs";

const STATUSES = new Set(["active", "blocked"]);

const SECTIONS = Object.freeze([
  "nav.overview",
  "nav.members",
  "nav.gateway",
  "nav.routing",
  "nav.masking",
  "nav.agents",
  "nav.settings",
]);

const ENTITIES = Object.freeze({
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
});

export function escapeHtml(value) {
  return String(value).replace(/[&<>"']/g, (character) => ENTITIES[character]);
}

function cssVariables() {
  const { color, spacing, fontSize, radius } = BRAND_TOKENS;
  return [
    ["--baton-color-brand", color.brand],
    ["--baton-color-on-brand", color.onBrand],
    ["--baton-color-surface", color.surface],
    ["--baton-color-surface-muted", color.surfaceMuted],
    ["--baton-color-text", color.text],
    ["--baton-color-text-muted", color.textMuted],
    ["--baton-color-border", color.border],
    ["--baton-spacing-xs", spacing.xs],
    ["--baton-spacing-sm", spacing.sm],
    ["--baton-spacing-md", spacing.md],
    ["--baton-spacing-lg", spacing.lg],
    ["--baton-spacing-xl", spacing.xl],
    ["--baton-font-size-sm", fontSize.sm],
    ["--baton-font-size-md", fontSize.md],
    ["--baton-font-size-lg", fontSize.lg],
    ["--baton-font-size-xl", fontSize.xl],
    ["--baton-radius-sm", radius.sm],
    ["--baton-radius-md", radius.md],
    ["--baton-radius-pill", radius.pill],
  ]
    .map(([name, value]) => `${name}: ${value}`)
    .join("; ");
}

function clientStyles() {
  return `:root { ${cssVariables()}; }
* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: system-ui, -apple-system, "Segoe UI", sans-serif;
  font-size: var(--baton-font-size-md);
  line-height: 1.5;
  color: var(--baton-color-text);
  background: var(--baton-color-surface-muted);
}
.shell {
  max-width: 920px;
  margin: 0 auto;
  padding: var(--baton-spacing-xl) var(--baton-spacing-lg);
}
.brand {
  display: flex;
  align-items: center;
  gap: var(--baton-spacing-md);
  padding-bottom: var(--baton-spacing-lg);
  border-bottom: 1px solid var(--baton-color-border);
}
.brand-icon { border-radius: var(--baton-radius-md); }
.brand h1 {
  margin: 0;
  font-size: var(--baton-font-size-xl);
  color: var(--baton-color-brand);
}
.tagline {
  margin: var(--baton-spacing-xs) 0 0;
  color: var(--baton-color-text-muted);
}
.locales {
  margin-left: auto;
  display: flex;
  gap: var(--baton-spacing-sm);
}
.locales a {
  padding: var(--baton-spacing-xs) var(--baton-spacing-sm);
  border: 1px solid var(--baton-color-border);
  border-radius: var(--baton-radius-pill);
  color: var(--baton-color-text);
  text-decoration: none;
  font-size: var(--baton-font-size-sm);
}
.locales a[aria-current="true"] {
  background: var(--baton-color-brand);
  border-color: var(--baton-color-brand);
  color: var(--baton-color-on-brand);
}
main {
  display: grid;
  gap: var(--baton-spacing-lg);
  padding-top: var(--baton-spacing-lg);
}
.sections ul {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: var(--baton-spacing-sm);
  margin: 0;
  padding: 0;
  list-style: none;
}
.sections a {
  display: block;
  padding: var(--baton-spacing-md);
  background: var(--baton-color-surface);
  border: 1px solid var(--baton-color-border);
  border-radius: var(--baton-radius-md);
  color: var(--baton-color-text);
  text-decoration: none;
  font-weight: 600;
}
.sections a:focus-visible,
.locales a:focus-visible {
  outline: 2px solid var(--baton-color-brand);
  outline-offset: 2px;
}
.status,
.endpoint {
  padding: var(--baton-spacing-md);
  background: var(--baton-color-surface);
  border: 1px solid var(--baton-color-border);
  border-radius: var(--baton-radius-md);
}
.status {
  display: inline-flex;
  align-items: center;
  gap: var(--baton-spacing-sm);
  justify-self: start;
}
.status-dot {
  width: 10px;
  height: 10px;
  border-radius: var(--baton-radius-pill);
  background: var(--baton-color-brand);
}
.status[data-status="blocked"] .status-dot {
  background: var(--baton-color-text-muted);
}
.endpoint h2 {
  margin: 0 0 var(--baton-spacing-sm);
  font-size: var(--baton-font-size-lg);
}
.endpoint code {
  display: inline-block;
  padding: var(--baton-spacing-xs) var(--baton-spacing-sm);
  border-radius: var(--baton-radius-sm);
  background: var(--baton-color-surface-muted);
}
.endpoint p {
  margin: var(--baton-spacing-sm) 0 0;
  color: var(--baton-color-text-muted);
  font-size: var(--baton-font-size-sm);
}`;
}

export function renderClientDocument({ locale = "zh-CN", status = "active", gatewayUrl = "" } = {}) {
  if (!STATUSES.has(status)) {
    throw new RangeError(`Unsupported client status: ${String(status)}.`);
  }
  if (typeof gatewayUrl !== "string") {
    throw new TypeError("Gateway URL must be a string.");
  }
  const { locale: resolved, t } = createTranslator(locale);
  const nav = SECTIONS.map((key) => {
    const id = key.slice("nav.".length);
    return `<li><a href="#${id}">${escapeHtml(t(key))}</a></li>`;
  }).join("");
  const localeLink = (code, key) =>
    `<a href="?lang=${code}" hreflang="${code}" lang="${code}"${
      resolved === code ? ' aria-current="true"' : ""
    }>${escapeHtml(t(key))}</a>`;
  const statusLabel = t(status === "active" ? "status.active" : "status.blocked");
  const endpoint =
    gatewayUrl === ""
      ? ""
      : `<section class="endpoint" aria-label="${escapeHtml(t("gateway.label"))}">
  <h2>${escapeHtml(t("gateway.label"))}</h2>
  <code>${escapeHtml(gatewayUrl)}</code>
  <p>${escapeHtml(t("gateway.loopback"))}</p>
</section>`;

  return `<!doctype html>
<html lang="${resolved}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(t("app.name"))} · ${escapeHtml(t("app.tagline"))}</title>
<link rel="icon" href="../assets/icon.svg" type="image/svg+xml">
<style>
${clientStyles()}
</style>
</head>
<body>
<div class="shell">
<header class="brand">
<img class="brand-icon" src="../assets/icon.svg" alt="" width="48" height="48">
<div>
<h1>${escapeHtml(t("app.name"))}</h1>
<p class="tagline">${escapeHtml(t("app.tagline"))}</p>
</div>
<nav class="locales" aria-label="${escapeHtml(t("language.label"))}">
${localeLink("zh-CN", "language.zh")}
${localeLink("en", "language.en")}
</nav>
</header>
<main>
<nav class="sections" aria-label="${escapeHtml(t("nav.label"))}">
<ul>${nav}</ul>
</nav>
<section class="status" data-status="${status}">
<span class="status-dot" aria-hidden="true"></span>
<span class="status-label">${escapeHtml(statusLabel)}</span>
</section>
${endpoint}
</main>
</div>
</body>
</html>
`;
}
