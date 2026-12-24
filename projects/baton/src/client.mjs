import { AGENT_PROTOCOLS } from "./agents.mjs";
import { CORE_CAPABILITIES } from "./entitlements.mjs";
import { SUPPORTED_PATHS } from "./gateway.mjs";
import { createTranslator, messagesForLocale } from "./i18n.mjs";
import { BRAND_TOKENS } from "./tokens.mjs";

const STATUSES = new Set(["active", "blocked"]);

const SECTIONS = Object.freeze([
  Object.freeze({ id: "overview", key: "nav.overview" }),
  Object.freeze({ id: "members", key: "nav.members" }),
  Object.freeze({ id: "gateway", key: "nav.gateway" }),
  Object.freeze({ id: "routing", key: "nav.routing" }),
  Object.freeze({ id: "masking", key: "nav.masking" }),
  Object.freeze({ id: "agents", key: "nav.agents" }),
  Object.freeze({ id: "settings", key: "nav.settings" }),
]);

const NAV_ICONS = Object.freeze({
  overview:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="5.5" height="5.5" rx="1.4"/><rect x="11.5" y="3" width="5.5" height="5.5" rx="1.4"/><rect x="3" y="11.5" width="5.5" height="5.5" rx="1.4"/><rect x="11.5" y="11.5" width="5.5" height="5.5" rx="1.4"/></g></svg>',
  members:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="7" r="2.7"/><path d="M3.2 16c.4-2.6 2.2-4 4.8-4s4.4 1.4 4.8 4"/><path d="M13.5 5.2a2.4 2.4 0 0 1 0 4.4M14.4 12.4c1.2.5 2 1.7 2.4 3.6"/></g></svg>',
  gateway:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3v4M6.5 7h7M8 11h4M10 11v6"/><rect x="3" y="3" width="14" height="14" rx="3"/></g></svg>',
  routing:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 5h5l3 5h6M3 15h4l2-3.4M14 7l3 3-3 3"/></g></svg>',
  masking:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 10s2.7-4.5 7.5-4.5S17.5 10 17.5 10 14.8 14.5 10 14.5 2.5 10 2.5 10Z"/><circle cx="10" cy="10" r="2"/><path d="M4 4l12 12"/></g></svg>',
  agents:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="7" width="12" height="9" rx="2.5"/><path d="M10 7V4.5"/><circle cx="10" cy="3.8" r="1"/><path d="M7.7 11v1.2M12.3 11v1.2"/></g></svg>',
  settings:
    '<svg class="nav-icon" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h8M14 6h3M3 14h3M9 14h8"/><circle cx="12.5" cy="6" r="1.8"/><circle cx="7.5" cy="14" r="1.8"/></g></svg>',
});

const CAPABILITY_ICONS = Object.freeze({
  entitlements: "M", "api-gateway": "G", "smart-routing": "R",
  "agent-access": "A", "conversation-masking": "S", "client-ui": "C",
});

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

function colorVariables(color) {
  return [
    ["--baton-color-brand", color.brand],
    ["--baton-color-on-brand", color.onBrand],
    ["--baton-color-brand-hover", color.brandHover],
    ["--baton-color-brand-muted", color.brandMuted],
    ["--baton-color-surface", color.surface],
    ["--baton-color-surface-muted", color.surfaceMuted],
    ["--baton-color-code-surface", color.codeSurface],
    ["--baton-color-text", color.text],
    ["--baton-color-text-muted", color.textMuted],
    ["--baton-color-border", color.border],
    ["--baton-color-success", color.success],
    ["--baton-color-success-muted", color.successMuted],
    ["--baton-color-warning", color.warning],
    ["--baton-color-warning-muted", color.warningMuted],
    ["--baton-color-danger", color.danger],
    ["--baton-color-danger-muted", color.dangerMuted],
  ];
}

function sharedVariables() {
  const { spacing, fontSize, radius, border, layout, shadow } = BRAND_TOKENS;
  return [
    ["--baton-spacing-xxs", spacing.xxs],
    ["--baton-spacing-xs", spacing.xs],
    ["--baton-spacing-sm", spacing.sm],
    ["--baton-spacing-md", spacing.md],
    ["--baton-spacing-lg", spacing.lg],
    ["--baton-spacing-xl", spacing.xl],
    ["--baton-spacing-xxl", spacing.xxl],
    ["--baton-font-size-xs", fontSize.xs],
    ["--baton-font-size-sm", fontSize.sm],
    ["--baton-font-size-md", fontSize.md],
    ["--baton-font-size-lg", fontSize.lg],
    ["--baton-font-size-xl", fontSize.xl],
    ["--baton-font-size-xxl", fontSize.xxl],
    ["--baton-radius-xs", radius.xs],
    ["--baton-radius-sm", radius.sm],
    ["--baton-radius-md", radius.md],
    ["--baton-radius-lg", radius.lg],
    ["--baton-radius-pill", radius.pill],
    ["--baton-border-width", border.width],
    ["--baton-layout-content", layout.content],
    ["--baton-layout-mobile", layout.mobile],
    ["--baton-layout-compact", layout.compact],
    ["--baton-shadow-card", shadow.card],
  ];
}

function declarations(entries) {
  return entries.map(([name, value]) => `${name}: ${value}`).join("; ");
}

function cssVariables() {
  const shared = declarations(sharedVariables());
  const light = declarations(colorVariables(BRAND_TOKENS.color));
  const dark = declarations(colorVariables(BRAND_TOKENS.darkColor));
  return `:root { color-scheme: light; ${shared}; ${light}; }
:root[data-theme="dark"] { color-scheme: dark; ${dark}; }
@media (prefers-color-scheme: dark) {
  :root:not([data-theme]) { color-scheme: dark; ${dark}; }
}`;
}

function clientStyles() {
  return `${cssVariables()}
* { box-sizing: border-box; }
html { scroll-behavior: smooth; }
body {
  margin: 0;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif;
  font-size: var(--baton-font-size-md);
  line-height: 1.55;
  color: var(--baton-color-text);
  background: var(--baton-color-surface-muted);
}
button, input, select, textarea { font: inherit; }
button { cursor: pointer; }
button:disabled { cursor: not-allowed; opacity: 0.55; }
a { color: var(--baton-color-brand); }
[hidden] { display: none !important; }
.topbar {
  position: sticky;
  top: 0;
  z-index: 5;
  display: flex;
  align-items: center;
  gap: var(--baton-spacing-md);
  flex-wrap: wrap;
  padding: var(--baton-spacing-sm) var(--baton-spacing-lg);
  background: var(--baton-color-surface);
  border-bottom: var(--baton-border-width) solid var(--baton-color-border);
}
.brand { display: flex; align-items: center; gap: var(--baton-spacing-sm); text-decoration: none; color: var(--baton-color-text); }
.brand-icon { display: block; border-radius: var(--baton-radius-sm); }
.brand-text { display: grid; line-height: 1.2; }
.brand-name { font-size: var(--baton-font-size-lg); font-weight: 700; }
.brand-tagline { color: var(--baton-color-text-muted); font-size: var(--baton-font-size-xs); }
.nav-seg {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--baton-spacing-xxs);
  margin: 0 auto;
  padding: var(--baton-spacing-xs);
  background: var(--baton-color-surface-muted);
  border-radius: var(--baton-radius-pill);
}
.nav-btn {
  display: inline-flex;
  align-items: center;
  gap: var(--baton-spacing-xs);
  min-height: var(--baton-spacing-xl);
  padding: var(--baton-spacing-xs) var(--baton-spacing-sm);
  color: var(--baton-color-text-muted);
  background: transparent;
  border: 0;
  border-radius: var(--baton-radius-pill);
  font-size: var(--baton-font-size-xs);
  font-weight: 600;
  white-space: nowrap;
}
.nav-btn:hover { color: var(--baton-color-text); background: var(--baton-color-surface); }
.nav-btn[aria-current="page"] { color: var(--baton-color-brand); background: var(--baton-color-surface); box-shadow: var(--baton-shadow-card); }
.nav-icon { flex: 0 0 auto; }
.top-actions { display: flex; align-items: center; gap: var(--baton-spacing-sm); }
.icon-btn {
  display: inline-flex;
  align-items: center;
  gap: var(--baton-spacing-xs);
  min-height: var(--baton-spacing-xl);
  padding: var(--baton-spacing-xs) var(--baton-spacing-sm);
  color: var(--baton-color-text-muted);
  background: var(--baton-color-surface);
  border: var(--baton-border-width) solid var(--baton-color-border);
  border-radius: var(--baton-radius-pill);
  font-size: var(--baton-font-size-xs);
  font-weight: 600;
}
.icon-btn:hover { color: var(--baton-color-text); border-color: var(--baton-color-brand); }
.locales { display: inline-flex; align-items: center; gap: var(--baton-spacing-xxs); }
.locale-link {
  padding: var(--baton-spacing-xs) var(--baton-spacing-sm);
  color: var(--baton-color-text-muted);
  border-radius: var(--baton-radius-pill);
  font-size: var(--baton-font-size-xs);
  text-decoration: none;
}
.locale-link[aria-current="true"] { color: var(--baton-color-brand); background: var(--baton-color-brand-muted); font-weight: 700; }
.page { width: min(100%, var(--baton-layout-content)); margin: 0 auto; padding: var(--baton-spacing-xl) var(--baton-spacing-lg) var(--baton-spacing-xxl); }
.view-head { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--baton-spacing-lg); margin-bottom: var(--baton-spacing-lg); }
.eyebrow { color: var(--baton-color-text-muted); font-size: var(--baton-font-size-xs); font-weight: 700; letter-spacing: 0.08em; }
.view-head h1 { margin: var(--baton-spacing-xs) 0; font-size: var(--baton-font-size-xl); line-height: 1.25; }
.view-head p { max-width: 72ch; margin: 0; color: var(--baton-color-text-muted); }
.service-pill {
  display: inline-flex;
  align-items: center;
  gap: var(--baton-spacing-sm);
  flex: 0 0 auto;
  padding: var(--baton-spacing-sm) var(--baton-spacing-md);
  color: var(--baton-color-success);
  background: var(--baton-color-success-muted);
  border-radius: var(--baton-radius-pill);
  font-size: var(--baton-font-size-sm);
  font-weight: 650;
}
.service-pill[data-status="blocked"] { color: var(--baton-color-warning); background: var(--baton-color-warning-muted); }
.service-dot { width: var(--baton-spacing-sm); height: var(--baton-spacing-sm); border-radius: var(--baton-radius-pill); background: currentColor; }
.grid { display: grid; gap: var(--baton-spacing-md); }
.grid.two { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.grid.three { grid-template-columns: repeat(3, minmax(0, 1fr)); }
.grid.wide-left { grid-template-columns: minmax(0, 1.15fr) minmax(0, 0.85fr); }
.section { margin-top: var(--baton-spacing-xl); }
.section-head { margin-bottom: var(--baton-spacing-md); }
.section-head h2 { margin: 0; font-size: var(--baton-font-size-lg); }
.section-head p { margin: var(--baton-spacing-xs) 0 0; color: var(--baton-color-text-muted); font-size: var(--baton-font-size-sm); }
.card {
  min-width: 0;
  padding: var(--baton-spacing-lg);
  background: var(--baton-color-surface);
  border: var(--baton-border-width) solid var(--baton-color-border);
  border-radius: var(--baton-radius-lg);
  box-shadow: var(--baton-shadow-card);
}
.card h2 { margin: 0 0 var(--baton-spacing-xs); font-size: var(--baton-font-size-md); }
.card h3 { margin: var(--baton-spacing-md) 0 var(--baton-spacing-sm); font-size: var(--baton-font-size-sm); }
.muted { color: var(--baton-color-text-muted); }
.small { font-size: var(--baton-font-size-sm); }
.note { margin: var(--baton-spacing-sm) 0 0; color: var(--baton-color-text-muted); font-size: var(--baton-font-size-xs); }
.service-state { display: flex; align-items: center; gap: var(--baton-spacing-md); margin: var(--baton-spacing-md) 0; }
.service-mark { width: var(--baton-spacing-xxl); height: var(--baton-spacing-xxl); display: grid; place-items: center; color: var(--baton-color-success); background: var(--baton-color-success-muted); border-radius: var(--baton-radius-md); font-size: var(--baton-font-size-lg); font-weight: 750; }
.service-mark[data-status="blocked"] { color: var(--baton-color-warning); background: var(--baton-color-warning-muted); }
.service-state strong { display: block; }
.service-state span { color: var(--baton-color-text-muted); font-size: var(--baton-font-size-sm); }
.endpoint-row { display: flex; align-items: start; gap: var(--baton-spacing-sm); margin: var(--baton-spacing-sm) 0; }
.endpoint {
  display: block;
  flex: 1;
  min-width: 0;
  padding: var(--baton-spacing-sm) var(--baton-spacing-md);
  color: var(--baton-color-brand);
  background: var(--baton-color-brand-muted);
  border-radius: var(--baton-radius-sm);
  font-family: ui-monospace, SFMono-Regular, Consolas, monospace;
  font-size: var(--baton-font-size-sm);
  overflow-wrap: anywhere;
}
.endpoint[data-empty="true"], .code-block[data-empty="true"] { color: var(--baton-color-text-muted); background: var(--baton-color-surface-muted); font-family: inherit; }
.btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: var(--baton-spacing-xs);
  min-height: var(--baton-spacing-xl);
  padding: var(--baton-spacing-sm) var(--baton-spacing-md);
  color: var(--baton-color-text);
  background: var(--baton-color-surface);
  border: var(--baton-border-width) solid var(--baton-color-border);
  border-radius: var(--baton-radius-sm);
  font-size: var(--baton-font-size-sm);
  font-weight: 600;
}
.btn:hover:not(:disabled) { border-color: var(--baton-color-brand); }
.btn.primary { color: var(--baton-color-on-brand); background: var(--baton-color-brand); border-color: var(--baton-color-brand); }
.btn.primary:hover:not(:disabled) { background: var(--baton-color-brand-hover); border-color: var(--baton-color-brand-hover); }
.btn.small { min-height: auto; padding: var(--baton-spacing-xs) var(--baton-spacing-sm); font-size: var(--baton-font-size-xs); }
.plain-list { display: grid; gap: var(--baton-spacing-sm); margin: var(--baton-spacing-sm) 0 0; padding: 0; list-style: none; }
.plain-list li { display: flex; align-items: center; gap: var(--baton-spacing-sm); color: var(--baton-color-text-muted); font-size: var(--baton-font-size-sm); }
.plain-list code { color: var(--baton-color-text); font-family: ui-monospace, SFMono-Regular, Consolas, monospace; overflow-wrap: anywhere; }
.method { flex: 0 0 auto; color: var(--baton-color-success); font-size: var(--baton-font-size-xs); font-weight: 750; }
.quick-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: var(--baton-spacing-md); }
.quick-card {
  display: flex;
  flex-direction: column;
  gap: var(--baton-spacing-sm);
  padding: var(--baton-spacing-lg);
  text-align: left;
  color: var(--baton-color-text);
  background: var(--baton-color-surface);
  border: var(--baton-border-width) solid var(--baton-color-border);
  border-radius: var(--baton-radius-lg);
  box-shadow: var(--baton-shadow-card);
}
.quick-card:hover { border-color: var(--baton-color-brand); }
.quick-card strong { font-size: var(--baton-font-size-md); }
.quick-desc { flex: 1; color: var(--baton-color-text-muted); font-size: var(--baton-font-size-sm); }
.quick-action { color: var(--baton-color-brand); font-size: var(--baton-font-size-sm); font-weight: 650; }
.capability-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: var(--baton-spacing-sm); }
.capability { display: flex; align-items: start; gap: var(--baton-spacing-sm); padding: var(--baton-spacing-md); background: var(--baton-color-surface); border: var(--baton-border-width) solid var(--baton-color-border); border-radius: var(--baton-radius-md); }
.capability-mark { width: var(--baton-spacing-xl); height: var(--baton-spacing-xl); display: grid; place-items: center; flex: 0 0 auto; color: var(--baton-color-brand); background: var(--baton-color-brand-muted); border-radius: var(--baton-radius-sm); font-size: var(--baton-font-size-xs); font-weight: 750; }
.capability strong { display: block; font-size: var(--baton-font-size-sm); }
.capability span { display: block; margin-top: var(--baton-spacing-xxs); color: var(--baton-color-text-muted); font-size: var(--baton-font-size-xs); }
.stack { display: grid; gap: var(--baton-spacing-sm); margin-top: var(--baton-spacing-md); }
.item-row { padding: var(--baton-spacing-md); border: var(--baton-border-width) solid var(--baton-color-border); border-radius: var(--baton-radius-sm); }
.item-head { display: flex; align-items: center; justify-content: space-between; gap: var(--baton-spacing-sm); }
.item-row p { margin: var(--baton-spacing-xs) 0 0; }
.chips { display: flex; flex-wrap: wrap; gap: var(--baton-spacing-xs); margin-top: var(--baton-spacing-sm); }
.chip { display: inline-flex; align-items: center; padding: var(--baton-spacing-xxs) var(--baton-spacing-sm); color: var(--baton-color-text-muted); background: var(--baton-color-surface-muted); border-radius: var(--baton-radius-pill); font-size: var(--baton-font-size-xs); }
.badge { display: inline-flex; align-items: center; padding: var(--baton-spacing-xxs) var(--baton-spacing-sm); border-radius: var(--baton-radius-pill); font-size: var(--baton-font-size-xs); font-weight: 650; }
.badge.ok { color: var(--baton-color-success); background: var(--baton-color-success-muted); }
.badge.warn { color: var(--baton-color-warning); background: var(--baton-color-warning-muted); }
.badge.danger { color: var(--baton-color-danger); background: var(--baton-color-danger-muted); }
.empty-state { padding: var(--baton-spacing-lg); color: var(--baton-color-text-muted); background: var(--baton-color-surface-muted); border-radius: var(--baton-radius-sm); font-size: var(--baton-font-size-sm); }
.form { display: grid; gap: var(--baton-spacing-sm); margin-top: var(--baton-spacing-md); }
.form label { font-size: var(--baton-font-size-sm); font-weight: 600; }
.form input, .form select, .form textarea {
  width: 100%;
  min-width: 0;
  padding: var(--baton-spacing-sm) var(--baton-spacing-md);
  color: var(--baton-color-text);
  background: var(--baton-color-surface);
  border: var(--baton-border-width) solid var(--baton-color-border);
  border-radius: var(--baton-radius-sm);
}
.form textarea { resize: vertical; min-height: calc(var(--baton-spacing-xxl) * 2.75); }
.form input:focus, .form select:focus, .form textarea:focus, button:focus-visible, a:focus-visible { outline: 2px solid var(--baton-color-brand); outline-offset: var(--baton-spacing-xxs); }
.form-actions { display: flex; align-items: center; flex-wrap: wrap; gap: var(--baton-spacing-sm); }
.form-error { margin: var(--baton-spacing-xs) 0 0; color: var(--baton-color-danger); font-size: var(--baton-font-size-sm); }
.result { margin-top: var(--baton-spacing-md); }
.result-card { padding: var(--baton-spacing-md); background: var(--baton-color-surface-muted); border-radius: var(--baton-radius-sm); }
.result-card p { margin: var(--baton-spacing-sm) 0 0; font-size: var(--baton-font-size-sm); }
.code-block {
  margin: var(--baton-spacing-sm) 0 0;
  padding: var(--baton-spacing-md);
  color: var(--baton-color-text);
  background: var(--baton-color-code-surface);
  border-radius: var(--baton-radius-sm);
  font-family: ui-monospace, SFMono-Regular, Consolas, monospace;
  font-size: var(--baton-font-size-sm);
  line-height: 1.6;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.facts { margin: var(--baton-spacing-md) 0 0; display: grid; gap: var(--baton-spacing-sm); }
.facts div { display: flex; align-items: baseline; justify-content: space-between; gap: var(--baton-spacing-md); padding-bottom: var(--baton-spacing-sm); border-bottom: var(--baton-border-width) solid var(--baton-color-border); }
.facts div:last-child { padding-bottom: 0; border-bottom: 0; }
.facts dt { color: var(--baton-color-text-muted); font-size: var(--baton-font-size-sm); }
.facts dd { margin: 0; text-align: right; font-size: var(--baton-font-size-sm); font-weight: 600; }
.seg { display: inline-flex; flex-wrap: wrap; gap: var(--baton-spacing-xxs); padding: var(--baton-spacing-xs); background: var(--baton-color-surface-muted); border-radius: var(--baton-radius-pill); }
.option-btn { padding: var(--baton-spacing-xs) var(--baton-spacing-md); color: var(--baton-color-text-muted); background: transparent; border: 0; border-radius: var(--baton-radius-pill); font-size: var(--baton-font-size-sm); font-weight: 600; }
.option-btn[aria-pressed="true"] { color: var(--baton-color-brand); background: var(--baton-color-surface); box-shadow: var(--baton-shadow-card); }
.settings-links { display: flex; flex-wrap: wrap; gap: var(--baton-spacing-sm); margin-top: var(--baton-spacing-sm); }
.settings-links .locale-link { border: var(--baton-border-width) solid var(--baton-color-border); }
.settings-links .locale-link[aria-current="true"] { border-color: var(--baton-color-brand); }
.visually-hidden { position: absolute; width: var(--baton-border-width); height: var(--baton-border-width); padding: 0; margin: calc(-1 * var(--baton-border-width)); overflow: hidden; clip: rect(0, 0, 0, 0); white-space: nowrap; border: 0; }
@media (max-width: ${BRAND_TOKENS.layout.mobile}) {
  .grid.two, .grid.three, .grid.wide-left, .quick-grid, .capability-grid { grid-template-columns: 1fr; }
  .page { padding: var(--baton-spacing-lg) var(--baton-spacing-md) var(--baton-spacing-xl); }
  .nav-seg { order: 3; width: 100%; margin: 0; border-radius: var(--baton-radius-md); }
}
@media (max-width: ${BRAND_TOKENS.layout.compact}) {
  .topbar { padding: var(--baton-spacing-sm) var(--baton-spacing-md); gap: var(--baton-spacing-sm); }
  .top-actions { margin-left: auto; }
  .view-head { flex-direction: column; gap: var(--baton-spacing-sm); }
  .view-head h1 { font-size: var(--baton-font-size-lg); }
  .card, .quick-card { padding: var(--baton-spacing-md); }
  .nav-btn { flex: 1 1 auto; justify-content: center; }
  .facts div { align-items: flex-start; flex-direction: column; gap: var(--baton-spacing-xxs); }
  .facts dd { text-align: left; }
}`;
}

export const CLIENT_CSS = clientStyles();

function jsonForHtml(value) {
  return JSON.stringify(value).replace(/</g, "\\u003c");
}

function renderNav(t) {
  return SECTIONS.map(({ id, key }) => {
    const current = id === "overview" ? ' aria-current="page"' : "";
    return `<button type="button" class="nav-btn" data-view="${id}"${current}>${NAV_ICONS[id]}<span>${escapeHtml(t(key))}</span></button>`;
  }).join("");
}

function renderLocaleLinks(t, resolved, className) {
  return [
    ["zh-CN", "language.zh"],
    ["en", "language.en"],
  ]
    .map(
      ([code, key]) =>
        `<a class="locale-link ${className}" data-locale="${code}" href="/?lang=${code}" hreflang="${code}" lang="${code}"${
          resolved === code ? ' aria-current="true"' : ""
        }>${escapeHtml(t(key))}</a>`
    )
    .join("");
}

function renderCapabilities(t) {
  return CORE_CAPABILITIES.map((capability) => {
    const title = t(`capability.${capability}.title`);
    const description = t(`capability.${capability}.description`);
    return `<article class="capability"><span class="capability-mark" aria-hidden="true">${CAPABILITY_ICONS[capability] ?? "•"}</span><div><strong>${escapeHtml(title)}</strong><span>${escapeHtml(description)}</span></div></article>`;
  }).join("");
}

function renderEndpoints(t) {
  return SUPPORTED_PATHS.map(
    (path) => `<li><span class="method">POST</span><code>${escapeHtml(path)}</code></li>`
  ).join("");
}

export function renderClientDocument({ locale = "zh-CN", status = "active", gatewayUrl = "" } = {}) {
  if (!STATUSES.has(status)) {
    throw new RangeError(`Unsupported client status: ${String(status)}.`);
  }
  if (typeof gatewayUrl !== "string") {
    throw new TypeError("Gateway URL must be a string.");
  }
  const { locale: resolved, t } = createTranslator(locale);
  const active = status === "active";
  const endpoint = gatewayUrl.trim();
  const statusLabel = t(active ? "status.active" : "status.blocked");
  const statusTitle = t(active ? "overview.serviceActive" : "overview.serviceBlocked");
  const agentOptions = AGENT_PROTOCOLS.map(
    (protocol) => `<option value="${protocol}">${escapeHtml(t(`agents.protocol.${protocol}`))}</option>`
  ).join("");
  const endpointText = endpoint ? escapeHtml(endpoint) : escapeHtml(t("gateway.addressEmpty"));
  const overviewEndpoint = `<code class="endpoint" id="overviewGatewayAddress" data-gateway-address${endpoint ? "" : ' data-empty="true"'}>${endpointText}</code>`;
  const gatewayEndpoint = `<code class="endpoint" id="gatewayAddress" data-gateway-address${endpoint ? "" : ' data-empty="true"'}>${endpointText}</code>`;

  return `<!doctype html>
<html lang="${resolved}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>${escapeHtml(t("app.name"))} · ${escapeHtml(t("nav.overview"))}</title>
<link rel="icon" href="/icon.svg" type="image/svg+xml">
<link rel="stylesheet" href="/app.css">
<script type="application/json" id="baton-messages">${jsonForHtml(messagesForLocale(resolved))}</script>
<script type="module" src="/app.js"></script>
</head>
<body>
<header class="topbar">
  <a class="brand" href="#overview" aria-label="Baton">
    <img class="brand-icon" src="/icon.svg" alt="" width="34" height="34">
    <span class="brand-text"><strong class="brand-name">${escapeHtml(t("app.name"))}</strong><span class="brand-tagline">${escapeHtml(t("app.tagline"))}</span></span>
  </a>
  <nav class="nav-seg" id="nav" aria-label="${escapeHtml(t("nav.label"))}">${renderNav(t)}</nav>
  <div class="top-actions">
    <button type="button" class="icon-btn" id="themeToggle">
      <svg viewBox="0 0 20 20" width="14" height="14" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><circle cx="10" cy="10" r="3.2"/><path d="M10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M15.3 4.7l-1.4 1.4M6.1 13.9l-1.4 1.4"/></g></svg>
      <span id="themeToggleText" aria-live="polite">${escapeHtml(t("theme.label"))}</span>
    </button>
    <nav class="locales" aria-label="${escapeHtml(t("language.label"))}">${renderLocaleLinks(t, resolved, "top-locale")}</nav>
  </div>
</header>
<main class="page">
  <section class="view" data-view="overview" id="view-overview" aria-labelledby="overview-title">
    <div class="view-head">
      <div><span class="eyebrow">${escapeHtml(t("overview.eyebrow"))}</span><h1 id="overview-title" tabindex="-1">${escapeHtml(t("overview.title"))}</h1><p>${escapeHtml(t("overview.description"))}</p></div>
      <span class="service-pill" data-status="${status}"><span class="service-dot" aria-hidden="true"></span>${escapeHtml(statusLabel)}</span>
    </div>
    <div class="grid two">
      <article class="card">
        <h2>${escapeHtml(t("overview.serviceTitle"))}</h2>
        <div class="service-state"><span class="service-mark" data-status="${status}" aria-hidden="true">${active ? "✓" : "!"}</span><div><strong>${escapeHtml(statusTitle)}</strong><span>${escapeHtml(t("overview.serviceHint"))}</span></div></div>
      </article>
      <article class="card">
        <h2>${escapeHtml(t("overview.gatewayTitle"))}</h2>
        <div class="endpoint-row">${overviewEndpoint}<button type="button" class="btn small" data-gateway-copy data-copy-target="overviewGatewayAddress"${endpoint ? "" : " hidden"}>${escapeHtml(t("action.copy"))}</button></div>
        <p class="note">${escapeHtml(t("overview.gatewayHint"))}</p>
      </article>
    </div>
    <section class="section" aria-labelledby="quick-title">
      <div class="section-head"><h2 id="quick-title">${escapeHtml(t("overview.quickTitle"))}</h2><p>${escapeHtml(t("overview.quickDescription"))}</p></div>
      <div class="quick-grid">
        <button type="button" class="quick-card" data-goto="masking"><strong>${escapeHtml(t("quick.masking.title"))}</strong><span class="quick-desc">${escapeHtml(t("quick.masking.description"))}</span><span class="quick-action">${escapeHtml(t("quick.masking.action"))} →</span></button>
        <button type="button" class="quick-card" data-goto="routing"><strong>${escapeHtml(t("quick.routing.title"))}</strong><span class="quick-desc">${escapeHtml(t("quick.routing.description"))}</span><span class="quick-action">${escapeHtml(t("quick.routing.action"))} →</span></button>
        <button type="button" class="quick-card" data-goto="agents"><strong>${escapeHtml(t("quick.agents.title"))}</strong><span class="quick-desc">${escapeHtml(t("quick.agents.description"))}</span><span class="quick-action">${escapeHtml(t("quick.agents.action"))} →</span></button>
      </div>
    </section>
    <section class="section" aria-labelledby="capabilities-title">
      <div class="section-head"><h2 id="capabilities-title">${escapeHtml(t("overview.capabilitiesTitle"))}</h2><p>${escapeHtml(t("overview.capabilitiesDescription"))}</p></div>
      <div class="capability-grid">${renderCapabilities(t)}</div>
    </section>
  </section>

  <section class="view" data-view="members" id="view-members" aria-labelledby="members-title" hidden>
    <div class="view-head"><div><h1 id="members-title" tabindex="-1">${escapeHtml(t("members.title"))}</h1><p>${escapeHtml(t("members.description"))}</p></div></div>
    <div class="grid two">
      <article class="card"><h2>${escapeHtml(t("members.currentTitle"))}</h2><div id="membersCurrent" class="stack"><p class="muted" data-loading>${escapeHtml(t("common.loading"))}</p></div></article>
      <article class="card"><h2>${escapeHtml(t("members.plansTitle"))}</h2><div id="membersPlans" class="stack"><p class="muted" data-loading>${escapeHtml(t("common.loading"))}</p></div></article>
    </div>
  </section>

  <section class="view" data-view="gateway" id="view-gateway" aria-labelledby="gateway-title" hidden>
    <div class="view-head"><div><h1 id="gateway-title" tabindex="-1">${escapeHtml(t("gateway.title"))}</h1><p>${escapeHtml(t("gateway.description"))}</p></div></div>
    <div class="grid two">
      <article class="card">
        <h2>${escapeHtml(t("gateway.addressTitle"))}</h2>
        <div class="endpoint-row">${gatewayEndpoint}<button type="button" class="btn small" data-gateway-copy data-copy-target="gatewayAddress"${endpoint ? "" : " hidden"}>${escapeHtml(t("action.copy"))}</button></div>
        <p class="note">${escapeHtml(t("gateway.loopbackHint"))}</p>
      </article>
      <article class="card">
        <h2>${escapeHtml(t("gateway.endpointsTitle"))}</h2>
        <ul class="plain-list">${renderEndpoints(t)}</ul>
      </article>
    </div>
    <div class="grid two section">
      <article class="card"><h2>${escapeHtml(t("gateway.providersTitle"))}</h2><div id="gatewayProviders" class="stack"><p class="muted" data-loading>${escapeHtml(t("common.loading"))}</p></div></article>
      <article class="card"><h2>${escapeHtml(t("gateway.maskingLabel"))}</h2><p class="muted" id="gatewayMasking" data-loading>${escapeHtml(t("common.loading"))}</p></article>
    </div>
  </section>

  <section class="view" data-view="routing" id="view-routing" aria-labelledby="routing-title" hidden>
    <div class="view-head"><div><h1 id="routing-title" tabindex="-1">${escapeHtml(t("routing.title"))}</h1><p>${escapeHtml(t("routing.description"))}</p></div></div>
    <div class="grid wide-left">
      <article class="card">
        <h2>${escapeHtml(t("routing.tryTitle"))}</h2><p class="muted small">${escapeHtml(t("routing.tryDescription"))}</p>
        <form id="routeForm" class="form" method="post">
          <label for="routeModel">${escapeHtml(t("routing.modelLabel"))}</label>
          <input id="routeModel" name="model" type="text" maxlength="200" autocomplete="off" placeholder="${escapeHtml(t("routing.modelPlaceholder"))}" required>
          <div class="form-actions"><button type="submit" class="btn primary" id="routeSubmit">${escapeHtml(t("routing.check"))}</button></div>
          <p class="form-error" id="routeError" role="alert" hidden></p>
        </form>
        <div class="result" aria-live="polite"><h3>${escapeHtml(t("routing.resultTitle"))}</h3><div id="routeResult"><p class="muted small">${escapeHtml(t("routing.resultEmpty"))}</p></div></div>
      </article>
      <article class="card"><h2>${escapeHtml(t("routing.providersTitle"))}</h2><div id="routeProviders" class="stack"><p class="muted" data-loading>${escapeHtml(t("common.loading"))}</p></div></article>
    </div>
  </section>

  <section class="view" data-view="masking" id="view-masking" aria-labelledby="masking-title" hidden>
    <div class="view-head"><div><h1 id="masking-title" tabindex="-1">${escapeHtml(t("masking.title"))}</h1><p>${escapeHtml(t("masking.description"))}</p></div></div>
    <div class="grid wide-left">
      <article class="card">
        <h2>${escapeHtml(t("masking.tryTitle"))}</h2><p class="muted small">${escapeHtml(t("masking.tryDescription"))}</p>
        <form id="maskForm" class="form" method="post">
          <label for="maskInput">${escapeHtml(t("masking.inputLabel"))}</label>
          <textarea id="maskInput" name="text" rows="6" maxlength="20000" spellcheck="false" placeholder="${escapeHtml(t("masking.placeholder"))}"></textarea>
          <div class="form-actions"><button type="submit" class="btn primary" id="maskSubmit">${escapeHtml(t("masking.run"))}</button></div>
          <p class="form-error" id="maskError" role="alert" hidden></p>
        </form>
        <p class="note">${escapeHtml(t("masking.note"))}</p>
      </article>
      <article class="card">
        <h2>${escapeHtml(t("masking.outputTitle"))}</h2>
        <pre class="code-block" id="maskOutput" data-empty="true" aria-live="polite">${escapeHtml(t("masking.outputEmpty"))}</pre>
        <h3>${escapeHtml(t("masking.statsTitle"))}</h3>
        <div class="chips" id="maskStats"><span class="muted small">${escapeHtml(t("masking.statsEmpty"))}</span></div>
      </article>
    </div>
  </section>

  <section class="view" data-view="agents" id="view-agents" aria-labelledby="agents-title" hidden>
    <div class="view-head"><div><h1 id="agents-title" tabindex="-1">${escapeHtml(t("agents.title"))}</h1><p>${escapeHtml(t("agents.description"))}</p></div></div>
    <div class="grid two">
      <article class="card">
        <form id="agentForm" class="form" method="post">
          <label for="agentProtocol">${escapeHtml(t("agents.protocolLabel"))}</label>
          <select id="agentProtocol" name="protocol">${agentOptions}</select>
          <div class="form-actions"><button type="submit" class="btn primary" id="agentSubmit">${escapeHtml(t("agents.generate"))}</button></div>
          <p class="form-error" id="agentError" role="alert" hidden></p>
        </form>
        <p class="note">${escapeHtml(t("agents.note"))}</p>
      </article>
      <article class="card">
        <div class="item-head"><h2>${escapeHtml(t("agents.resultTitle"))}</h2><button type="button" class="btn small" id="agentCopy" data-copy-target="agentOutput" disabled>${escapeHtml(t("action.copy"))}</button></div>
        <pre class="code-block" id="agentOutput" data-empty="true" aria-live="polite">${escapeHtml(t("agents.resultEmpty"))}</pre>
      </article>
    </div>
  </section>

  <section class="view" data-view="settings" id="view-settings" aria-labelledby="settings-title" hidden>
    <div class="view-head"><div><h1 id="settings-title" tabindex="-1">${escapeHtml(t("settings.title"))}</h1><p>${escapeHtml(t("settings.description"))}</p></div></div>
    <div class="grid two">
      <article class="card">
        <h2>${escapeHtml(t("settings.appearanceTitle"))}</h2><p class="muted small">${escapeHtml(t("settings.appearanceDescription"))}</p>
        <div class="seg" role="group" aria-label="${escapeHtml(t("theme.label"))}">
          <button type="button" class="option-btn" data-theme-choice="system" aria-pressed="false">${escapeHtml(t("theme.system"))}</button>
          <button type="button" class="option-btn" data-theme-choice="light" aria-pressed="false">${escapeHtml(t("theme.light"))}</button>
          <button type="button" class="option-btn" data-theme-choice="dark" aria-pressed="false">${escapeHtml(t("theme.dark"))}</button>
        </div>
      </article>
      <article class="card">
        <h2>${escapeHtml(t("settings.languageTitle"))}</h2><p class="muted small">${escapeHtml(t("settings.languageDescription"))}</p>
        <div class="settings-links">${renderLocaleLinks(t, resolved, "settings-locale")}</div>
      </article>
      <article class="card">
        <h2>${escapeHtml(t("settings.runtimeTitle"))}</h2>
        <dl class="facts">
          <div><dt>${escapeHtml(t("settings.runtimeMode"))}</dt><dd>${escapeHtml(statusTitle)} · ${escapeHtml(t("settings.runtimeModeValue"))}</dd></div>
          <div><dt>${escapeHtml(t("settings.gatewayMode"))}</dt><dd id="settingsGateway" data-loading>${escapeHtml(t("common.loading"))}</dd></div>
          <div><dt>${escapeHtml(t("settings.maskingLabel"))}</dt><dd id="settingsMasking" data-loading>${escapeHtml(t("common.loading"))}</dd></div>
        </dl>
      </article>
    </div>
  </section>
</main>
</body>
</html>
`;
}
