const THEME_KEY = "baton.theme";

export function translateFromMessages(messages, key, params) {
  const dictionary = messages && typeof messages === "object" && !Array.isArray(messages) ? messages : {};
  const template = Object.prototype.hasOwnProperty.call(dictionary, key) ? dictionary[key] : key;
  if (typeof template !== "string") return key;
  if (!params) return template;
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (_, name) =>
    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : `{${name}}`
  );
}

export function resolveThemeChoice(choice, prefersDark) {
  if (choice === "light" || choice === "dark") return choice;
  return prefersDark ? "dark" : "light";
}

export function nextThemeChoice(choice) {
  const order = ["system", "light", "dark"];
  const index = order.indexOf(choice);
  return order[(index + 1) % order.length];
}

export function resolveView(views, candidate) {
  if (Array.isArray(views) && views.includes(candidate)) return candidate;
  return Array.isArray(views) && views.length > 0 ? views[0] : "overview";
}

export function routeErrorKey(code) {
  return code === "gateway_not_configured" ? "routing.noGateway" : "common.requestFailed";
}

export function agentErrorKey(code) {
  if (code === "gateway_url_not_configured") return "agents.noGateway";
  if (code === "invalid_gateway_url") return "agents.invalidGateway";
  return "common.requestFailed";
}

export function formatEnvLines(env) {
  return Object.entries(env || {})
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}

export function createCopyFeedback({ writeText, setTimeoutFn, clearTimeoutFn }) {
  const originals = new WeakMap();
  const timers = new WeakMap();
  return {
    async copy(button, text, labels) {
      if (!originals.has(button)) originals.set(button, button.textContent);
      const previous = timers.get(button);
      if (previous !== undefined) clearTimeoutFn(previous);
      let label = labels.copyFailed;
      try {
        await writeText(text);
        label = labels.copied;
      } catch {
        label = labels.copyFailed;
      }
      button.textContent = label;
      const timer = setTimeoutFn(() => {
        button.textContent = originals.get(button);
        timers.delete(button);
      }, 1500);
      timers.set(button, timer);
    },
  };
}

function createElement(document, tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

function readEmbeddedMessages(document) {
  const node = document.getElementById("baton-messages");
  if (!node) return {};
  try {
    const parsed = JSON.parse(node.textContent || "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

export async function startClient({
  document: doc = globalThis.document,
  window: win = globalThis.window,
  fetchImpl = globalThis.fetch,
} = {}) {
  const root = doc.documentElement;
  const views = Array.from(doc.querySelectorAll(".view"))
    .map((section) => section.getAttribute("data-view"))
    .filter(Boolean);
  let messages = readEmbeddedMessages(doc);
  let state = null;
  let theme = "system";
  const $ = (selector, scope) => (scope || doc).querySelector(selector);
  const $$ = (selector, scope) => Array.from((scope || doc).querySelectorAll(selector));
  const t = (key, params) => translateFromMessages(state && state.messages ? state.messages : messages, key, params);
  const el = (tag, className, text) => createElement(doc, tag, className, text);
  const chip = (text) => el("span", "chip", text);
  const badge = (text, kind) => el("span", `badge ${kind}`, text);
  const clear = (node) => {
    while (node.firstChild) node.removeChild(node.firstChild);
  };
  const emptyState = (text) => el("div", "empty-state", text);
  const setText = (selector, text) => {
    const node = $(selector);
    if (node) {
      node.textContent = text;
      node.removeAttribute("data-loading");
    }
    return node;
  };
  const showError = (node, message) => {
    if (!node) return;
    node.textContent = message || "";
    node.hidden = !message;
  };

  async function api(path, options = {}) {
    const headers = { Accept: "application/json" };
    if (options.body !== undefined) headers["Content-Type"] = "application/json";
    const response = await fetchImpl(path, {
      method: options.method || "GET",
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
    });
    let payload = null;
    try {
      payload = await response.json();
    } catch {}
    if (!response.ok) {
      const code = payload && payload.error ? payload.error : "request_failed";
      const error = new Error(code);
      error.code = code;
      throw error;
    }
    return payload;
  }

  function storedTheme() {
    try {
      const value = win.localStorage.getItem(THEME_KEY);
      if (value === "system" || value === "light" || value === "dark") return value;
    } catch {}
    return "system";
  }

  function prefersDark() {
    return Boolean(win.matchMedia && win.matchMedia("(prefers-color-scheme: dark)").matches);
  }

  function applyTheme(choice) {
    theme = choice === "light" || choice === "dark" ? choice : "system";
    root.dataset.theme = resolveThemeChoice(theme, prefersDark());
    try {
      win.localStorage.setItem(THEME_KEY, theme);
    } catch {}
    setText("#themeToggleText", t("theme.toggleLabel", { theme: t(`theme.${theme}`) }));
    $$("[data-theme-choice]").forEach((button) => {
      const active = button.getAttribute("data-theme-choice") === theme;
      button.setAttribute("aria-pressed", active ? "true" : "false");
    });
  }

  function syncLocaleLinks(view) {
    const hash = view === "overview" ? "" : `#${view}`;
    $$(".locale-link").forEach((link) => {
      const code = link.getAttribute("data-locale");
      if (code) link.setAttribute("href", `/?lang=${encodeURIComponent(code)}${hash}`);
    });
  }

  function activateView(candidate, focusHeading) {
    const next = resolveView(views, candidate);
    $$(".view").forEach((section) => {
      section.hidden = section.getAttribute("data-view") !== next;
    });
    $$(".nav-btn").forEach((button) => {
      if (button.getAttribute("data-view") === next) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
    });
    syncLocaleLinks(next);
    if (focusHeading) {
      win.scrollTo(0, 0);
      const heading = $(`#view-${next} h1`);
      if (heading) heading.focus();
    }
  }

  function updateLocation(view) {
    const hash = view === "overview" ? "" : `#${view}`;
    if (win.location.hash !== hash) {
      win.history.replaceState(null, "", win.location.pathname + win.location.search + hash);
    }
  }

  function capabilityLabel(capability) {
    const key = `capability.${capability}.title`;
    const label = t(key);
    return label === key ? capability : label;
  }

  function renderProviderRow(provider) {
    const row = el("article", "item-row");
    const head = el("div", "item-head");
    head.append(el("strong", "", provider.id));
    const healthKind = provider.health === "healthy" ? "ok" : provider.health === "degraded" ? "warn" : "danger";
    head.append(badge(t(`routing.health.${provider.health}`), healthKind));
    row.append(head);
    row.append(el("p", "muted small", provider.models.join(", ")));
    const chips = el("div", "chips");
    chips.append(chip(`${t("routing.candidatePriority")}: ${provider.priority}`));
    chips.append(chip(`${t("routing.candidateWeight")}: ${provider.weight}`));
    chips.append(chip(`${t("routing.candidateQuota")}: ${provider.remainingQuota === null ? t("routing.none") : provider.remainingQuota}`));
    if (!provider.enabled) chips.append(chip(t("routing.providerDisabled")));
    chips.append(chip(provider.upstreamConfigured ? t("routing.upstreamReady") : t("routing.upstreamMissing")));
    row.append(chips);
    return row;
  }

  function renderGateway() {
    const gateway = state.gateway || { configured: false, providers: [], masking: false };
    const address = typeof state.gatewayUrl === "string" ? state.gatewayUrl.trim() : "";
    $$("[data-gateway-address]").forEach((node) => {
      node.textContent = address || t("gateway.addressEmpty");
      node.setAttribute("data-empty", address ? "false" : "true");
    });
    $$("[data-gateway-copy]").forEach((button) => {
      button.hidden = !address;
    });
    const list = $("#gatewayProviders");
    if (list) {
      clear(list);
      if (!gateway.providers.length) list.append(emptyState(t("gateway.providersEmpty")));
      else gateway.providers.forEach((provider) => list.append(renderProviderRow(provider)));
    }
    setText("#gatewayMasking", gateway.masking ? t("gateway.maskingEnabled") : t("gateway.maskingDisabled"));
    setText("#settingsGateway", address || t("common.notConfigured"));
    setText("#settingsMasking", gateway.masking ? t("settings.maskingEnabled") : t("settings.maskingDisabled"));
  }

  function renderMembers() {
    const gateway = state.gateway || { member: null, plans: [] };
    const current = $("#membersCurrent");
    if (current) {
      clear(current);
      if (!gateway.member) {
        current.append(emptyState(t("members.currentEmpty")));
      } else {
        const row = el("article", "item-row");
        const chips = el("div", "chips");
        chips.append(chip(`${t("members.statusLabel")}: ${gateway.member.status || t("routing.none")}`));
        chips.append(chip(`${t("members.planLabel")}: ${gateway.member.planId || t("members.planEmpty")}`));
        row.append(chips);
        current.append(row);
      }
    }
    const plans = $("#membersPlans");
    if (plans) {
      clear(plans);
      if (!gateway.plans || !gateway.plans.length) {
        plans.append(emptyState(t("members.plansEmpty")));
      } else {
        gateway.plans.forEach((plan) => {
          const row = el("article", "item-row");
          row.append(el("strong", "", plan.id));
          const chips = el("div", "chips");
          plan.capabilities.forEach((capability) => chips.append(chip(capabilityLabel(capability))));
          if (!plan.capabilities.length) chips.append(chip(t("routing.none")));
          row.append(chips);
          plans.append(row);
        });
      }
    }
  }

  function renderRoutingProviders() {
    const list = $("#routeProviders");
    if (!list) return;
    clear(list);
    const providers = state.gateway && state.gateway.providers ? state.gateway.providers : [];
    if (!providers.length) list.append(emptyState(t("routing.providersEmpty")));
    else providers.forEach((provider) => list.append(renderProviderRow(provider)));
  }

  function renderRouteResult(result) {
    const node = $("#routeResult");
    clear(node);
    const card = el("div", "result-card");
    const head = el("div", "item-head");
    if (result.decision === "route") {
      head.append(el("strong", "", t("routing.routeDecision")));
      head.append(badge(result.model, "ok"));
      card.append(head);
      const facts = el("dl", "facts");
      const primary = el("div");
      primary.append(el("dt", "", t("routing.primary")));
      primary.append(el("dd", "", result.primary));
      facts.append(primary);
      const fallback = el("div");
      fallback.append(el("dt", "", t("routing.fallbacks")));
      fallback.append(el("dd", "", result.fallbacks && result.fallbacks.length ? result.fallbacks.join(", ") : t("routing.none")));
      facts.append(fallback);
      card.append(facts);
      if (result.candidates && result.candidates.length) {
        card.append(el("h3", "", t("routing.candidatesTitle")));
        const chips = el("div", "chips");
        result.candidates.forEach((candidate, index) => {
          const label = `${index + 1}. ${candidate.id} · ${t(`routing.health.${candidate.health}`)} · ${t("routing.candidatePriority")}: ${candidate.priority}`;
          chips.append(chip(label));
        });
        card.append(chips);
      }
    } else {
      head.append(el("strong", "", t("routing.denyDecision")));
      head.append(badge(result.model || "", "danger"));
      card.append(head);
      const reasonKey = `routing.reason.${result.reason}`;
      const reason = t(reasonKey);
      card.append(el("p", "", reason === reasonKey ? result.reason : reason));
    }
    node.append(card);
  }

  function renderMaskResult(result) {
    const output = $("#maskOutput");
    output.textContent = result.masked;
    output.setAttribute("data-empty", "false");
    const stats = $("#maskStats");
    clear(stats);
    const entries = Object.entries(result.stats || {});
    if (!entries.length) {
      stats.append(el("span", "muted small", t("masking.statsEmpty")));
      return;
    }
    entries.forEach(([kind, count]) => {
      const key = `masking.kind.${kind}`;
      const label = t(key);
      stats.append(chip(`${label === key ? kind : label} × ${count}`));
    });
  }

  function renderAgentResult(result) {
    const output = $("#agentOutput");
    output.textContent = formatEnvLines(result.env);
    output.setAttribute("data-empty", "false");
    const copyButton = $("#agentCopy");
    if (copyButton) copyButton.disabled = false;
  }

  const copyFeedback = createCopyFeedback({
    writeText: async (text) => {
      if (!win.navigator || !win.navigator.clipboard || !win.navigator.clipboard.writeText) {
        throw new Error("clipboard_unavailable");
      }
      await win.navigator.clipboard.writeText(text);
    },
    setTimeoutFn: (fn, ms) => win.setTimeout(fn, ms),
    clearTimeoutFn: (id) => win.clearTimeout(id),
  });

  function wireCopyButtons() {
    $$("[data-copy-target]").forEach((button) => {
      button.addEventListener("click", async () => {
        const target = doc.getElementById(button.getAttribute("data-copy-target"));
        if (!target || target.getAttribute("data-empty") === "true") return;
        await copyFeedback.copy(button, target.textContent, {
          copied: t("action.copied"),
          copyFailed: t("action.copyFailed"),
        });
      });
    });
  }

  function wireRouteForm() {
    const form = $("#routeForm");
    if (!form) return;
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const input = $("#routeModel");
      const errorNode = $("#routeError");
      const button = $("#routeSubmit");
      const model = input.value.trim();
      showError(errorNode, "");
      if (!model) {
        showError(errorNode, t("routing.invalidModel"));
        return;
      }
      button.disabled = true;
      button.textContent = t("routing.checking");
      try {
        const result = await api("/api/route-preview", { method: "POST", body: { model } });
        renderRouteResult(result);
      } catch (error) {
        showError(errorNode, t(routeErrorKey(error.code)));
      } finally {
        button.disabled = false;
        button.textContent = t("routing.check");
      }
    });
  }

  function wireMaskForm() {
    const form = $("#maskForm");
    if (!form) return;
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const input = $("#maskInput");
      const errorNode = $("#maskError");
      const button = $("#maskSubmit");
      const text = input.value;
      showError(errorNode, "");
      if (!text.trim()) {
        showError(errorNode, t("masking.pleaseEnter"));
        return;
      }
      button.disabled = true;
      button.textContent = t("masking.running");
      try {
        const result = await api("/api/mask-preview", { method: "POST", body: { text } });
        renderMaskResult(result);
      } catch {
        showError(errorNode, t("common.requestFailed"));
      } finally {
        button.disabled = false;
        button.textContent = t("masking.run");
      }
    });
  }

  function wireAgentForm() {
    const form = $("#agentForm");
    if (!form) return;
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const protocol = $("#agentProtocol").value;
      const errorNode = $("#agentError");
      const button = $("#agentSubmit");
      showError(errorNode, "");
      button.disabled = true;
      button.textContent = t("agents.generating");
      try {
        const result = await api("/api/agent-config", { method: "POST", body: { protocol } });
        renderAgentResult(result);
      } catch (error) {
        showError(errorNode, t(agentErrorKey(error.code)));
      } finally {
        button.disabled = false;
        button.textContent = t("agents.generate");
      }
    });
  }

  function showLoadFailure() {
    $$("[data-loading]").forEach((node) => {
      node.textContent = t("common.requestFailed");
    });
  }

  theme = storedTheme();
  applyTheme(theme);
  $$(".nav-btn").forEach((button) => {
    button.addEventListener("click", () => {
      const view = resolveView(views, button.getAttribute("data-view"));
      activateView(view, true);
      updateLocation(view);
    });
  });
  $$("[data-goto]").forEach((button) => {
    button.addEventListener("click", () => {
      const view = resolveView(views, button.getAttribute("data-goto"));
      activateView(view, true);
      updateLocation(view);
    });
  });
  $$("[data-theme-choice]").forEach((button) => {
    button.addEventListener("click", () => applyTheme(button.getAttribute("data-theme-choice")));
  });
  const themeToggle = $("#themeToggle");
  if (themeToggle) {
    themeToggle.addEventListener("click", () => applyTheme(nextThemeChoice(theme)));
  }
  if (win.matchMedia) {
    const media = win.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => {
      if (theme === "system") applyTheme("system");
    };
    if (media.addEventListener) media.addEventListener("change", onChange);
  }
  win.addEventListener("hashchange", () => activateView(win.location.hash.slice(1), true));
  wireCopyButtons();
  wireRouteForm();
  wireMaskForm();
  wireAgentForm();
  activateView(win.location.hash.slice(1), false);
  try {
    const loaded = await api(`/api/state?lang=${encodeURIComponent(root.lang || "zh-CN")}`);
    if (!loaded || typeof loaded !== "object" || Array.isArray(loaded)) {
      throw new Error("invalid_state");
    }
    state = loaded;
    if (state.messages && typeof state.messages === "object" && !Array.isArray(state.messages)) {
      messages = state.messages;
    }
    applyTheme(theme);
    renderGateway();
    renderMembers();
    renderRoutingProviders();
    activateView(win.location.hash.slice(1), false);
  } catch {
    showLoadFailure();
  }
}

if (typeof document !== "undefined" && typeof window !== "undefined") {
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => {
      void startClient();
    });
  } else {
    void startClient();
  }
}
