import assert from "node:assert/strict";
import { test } from "node:test";
import { startClient } from "../src/client-app.mjs";

const messagesZh = {
  "theme.label": "外观",
  "theme.system": "跟随系统",
  "theme.light": "浅色",
  "theme.dark": "深色",
  "theme.toggleLabel": "外观：{theme}",
  "action.copy": "复制",
  "action.copied": "已复制",
  "action.copyFailed": "复制失败",
  "common.loading": "正在读取…",
  "common.requestFailed": "请求失败，请重试。",
  "common.notConfigured": "尚未配置",
  "gateway.addressEmpty": "尚未配置网关地址",
  "gateway.providersEmpty": "尚未配置服务商",
  "gateway.maskingEnabled": "已开启",
  "gateway.maskingDisabled": "未开启",
  "members.currentEmpty": "尚未配置会员",
  "members.statusLabel": "会员状态",
  "members.planLabel": "所属计划",
  "members.planEmpty": "未设置",
  "members.plansEmpty": "尚未配置计划",
  "routing.title": "智能分流",
  "routing.check": "检查路由",
  "routing.checking": "正在检查…",
  "routing.invalidModel": "请输入模型名。",
  "routing.noGateway": "尚未配置网关，无法计算路由。",
  "routing.routeDecision": "可以路由",
  "routing.denyDecision": "拒绝请求",
  "routing.primary": "主路由",
  "routing.fallbacks": "回退顺序",
  "routing.none": "无",
  "routing.candidatesTitle": "候选项",
  "routing.candidatePriority": "优先级",
  "routing.candidateWeight": "权重",
  "routing.candidateQuota": "剩余配额",
  "routing.providerDisabled": "已禁用",
  "routing.upstreamReady": "上游已配置",
  "routing.upstreamMissing": "缺少上游地址",
  "routing.health.healthy": "健康",
  "routing.health.degraded": "降级",
  "routing.health.down": "下线",
  "routing.providersEmpty": "尚未配置服务商",
  "routing.reason.missing-entitlement": "缺少权益。",
  "masking.pleaseEnter": "请输入要预览脱敏的文本。",
  "masking.run": "预览脱敏",
  "masking.running": "正在预览…",
  "masking.statsEmpty": "没有需要脱敏的内容",
  "masking.kind.API_KEY": "API Key",
  "masking.kind.EMAIL": "邮箱地址",
  "agents.noGateway": "尚未配置网关地址，无法生成配置。",
  "agents.invalidGateway": "网关地址无效。",
  "agents.generate": "生成配置",
  "agents.generating": "正在生成…",
  "settings.maskingEnabled": "已开启",
  "settings.maskingDisabled": "未开启",
};

class FakeNode {
  constructor(tag, attributes = {}) {
    this.tagName = tag.toUpperCase();
    this.attributes = { ...attributes };
    this.children = [];
    this.parent = null;
    this.listeners = new Map();
    this._text = "";
    this.hidden = false;
    this.disabled = false;
    this.value = "";
    this.className = attributes.class ?? "";
    this.id = attributes.id ?? "";
    this.dataset = {};
  }
  get textContent() {
    return this.children.length > 0 ? this.children.map((child) => child.textContent).join("") : this._text;
  }
  set textContent(value) {
    this._text = String(value);
    this.children = [];
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
  append(...nodes) {
    for (const node of nodes) {
      node.parent = this;
      this.children.push(node);
    }
  }
  removeChild(node) {
    const index = this.children.indexOf(node);
    if (index >= 0) this.children.splice(index, 1);
  }
  setAttribute(name, value) {
    this.attributes[name] = String(value);
    if (name === "id") this.id = String(value);
    if (name === "class") this.className = String(value);
  }
  getAttribute(name) {
    if (name === "id") return this.id || null;
    if (name === "class") return this.className || null;
    return Object.prototype.hasOwnProperty.call(this.attributes, name) ? this.attributes[name] : null;
  }
  removeAttribute(name) {
    delete this.attributes[name];
  }
  addEventListener(type, listener) {
    const list = this.listeners.get(type) ?? [];
    list.push(listener);
    this.listeners.set(type, list);
  }
  async dispatch(type) {
    const event = { type, target: this, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
    const listeners = this.listeners.get(type) ?? [];
    for (const listener of listeners) await listener(event);
    return event;
  }
  async click() {
    return this.dispatch("click");
  }
  focus() {
    this.ownerDocument.activeElement = this;
  }
  querySelectorAll(selector) {
    const results = [];
    const visit = (node) => {
      for (const child of node.children) {
        if (matchesSelector(child, selector)) results.push(child);
        visit(child);
      }
    };
    visit(this);
    return results;
  }
  querySelector(selector) {
    return this.querySelectorAll(selector)[0] ?? null;
  }
}

function matchesSimple(node, selector) {
  if (node.tagName === "#TEXT") return false;
  const attribute = selector.match(/^\[([^=\]]+)(?:="([^"]*)")?\]$/);
  if (attribute) {
    if (!Object.prototype.hasOwnProperty.call(node.attributes, attribute[1])) return false;
    return attribute[2] === undefined || node.attributes[attribute[1]] === attribute[2];
  }
  if (selector.startsWith("#")) return node.id === selector.slice(1);
  if (selector.startsWith(".")) return node.className.split(/\s+/).includes(selector.slice(1));
  return node.tagName === selector.toUpperCase();
}

function matchesSelector(node, selector) {
  const parts = selector.trim().split(/\s+/);
  if (parts.length > 1) {
    const leaf = parts.pop();
    if (!matchesSimple(node, leaf)) return false;
    let ancestor = node.parent;
    while (ancestor) {
      if (matchesSelector(ancestor, parts.join(" "))) return true;
      ancestor = ancestor.parent;
    }
    return false;
  }
  return matchesSimple(node, selector);
}

function makeDocument() {
  const root = new FakeNode("html");
  root.ownerDocument = null;
  const doc = {
    documentElement: root,
    activeElement: null,
    createElement(tag) {
      const node = new FakeNode(tag);
      node.ownerDocument = doc;
      return node;
    },
    getElementById(id) {
      return root.querySelector(`#${id}`);
    },
    querySelector(selector) {
      return root.querySelector(selector);
    },
    querySelectorAll(selector) {
      return root.querySelectorAll(selector);
    },
  };
  root.ownerDocument = doc;
  doc.createElement = doc.createElement.bind(doc);
  return doc;
}

function append(doc, parent, tag, attributes = {}, text) {
  const node = doc.createElement(tag);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
  if (text !== undefined) node.textContent = text;
  parent.append(node);
  return node;
}

function buildDom() {
  const doc = makeDocument();
  const root = doc.documentElement;
  root.lang = "zh-CN";
  const messagesNode = append(doc, root, "script", { id: "baton-messages", type: "application/json" });
  messagesNode.textContent = JSON.stringify(messagesZh);
  const themeToggle = append(doc, root, "button", { id: "themeToggle" });
  const themeText = append(doc, themeToggle, "span", { id: "themeToggleText" }, "外观");
  const themeChoices = ["system", "light", "dark"].map((choice) =>
    append(doc, root, "button", { "data-theme-choice": choice, "aria-pressed": "false" }, messagesZh[`theme.${choice}`])
  );
  const navButtons = ["overview", "routing", "masking", "agents", "settings"].map((view) =>
    append(doc, root, "button", { class: "nav-btn", "data-view": view }, view)
  );
  const views = {};
  for (const view of ["overview", "routing", "masking", "agents", "settings"]) {
    const section = append(doc, root, "section", { class: "view", "data-view": view, id: `view-${view}` });
    const heading = append(doc, section, "h1", { id: `${view}-title` }, view);
    heading.focus = () => { doc.activeElement = heading; };
    views[view] = section;
  }
  const gatewayAddress = append(doc, views.overview, "code", { "data-gateway-address": "", id: "gatewayAddress", "data-empty": "true" }, "尚未配置网关地址");
  const gatewayCopy = append(doc, views.overview, "button", { "data-gateway-copy": "", "data-copy-target": "gatewayAddress" }, "复制");
  gatewayCopy.hidden = true;
  const gatewayProviders = append(doc, views.overview, "div", { id: "gatewayProviders" });
  append(doc, gatewayProviders, "p", { "data-loading": "" }, "正在读取…");
  const routeProviders = append(doc, views.routing, "div", { id: "routeProviders" });
  append(doc, routeProviders, "p", { "data-loading": "" }, "正在读取…");
  append(doc, views.routing, "p", { id: "gatewayMasking", "data-loading": "" }, "正在读取…");
  const settingsGateway = append(doc, views.settings, "dd", { id: "settingsGateway", "data-loading": "" }, "正在读取…");
  const settingsMasking = append(doc, views.settings, "dd", { id: "settingsMasking", "data-loading": "" }, "正在读取…");
  const routeForm = append(doc, views.routing, "form", { id: "routeForm" });
  const routeModel = append(doc, routeForm, "input", { id: "routeModel" });
  const routeSubmit = append(doc, routeForm, "button", { id: "routeSubmit", type: "submit" }, "检查路由");
  const routeError = append(doc, routeForm, "p", { id: "routeError", role: "alert" }, "");
  routeError.hidden = true;
  const routeResult = append(doc, views.routing, "div", { id: "routeResult" }, "还没有检查结果。");
  const maskForm = append(doc, views.masking, "form", { id: "maskForm" });
  const maskInput = append(doc, maskForm, "textarea", { id: "maskInput" });
  const maskSubmit = append(doc, maskForm, "button", { id: "maskSubmit", type: "submit" }, "预览脱敏");
  const maskError = append(doc, maskForm, "p", { id: "maskError", role: "alert" }, "");
  maskError.hidden = true;
  const maskOutput = append(doc, views.masking, "pre", { id: "maskOutput", "data-empty": "true" }, "还没有结果。");
  const maskStats = append(doc, views.masking, "div", { id: "maskStats" }, "没有需要脱敏的内容");
  const agentForm = append(doc, views.agents, "form", { id: "agentForm" });
  const agentProtocol = append(doc, agentForm, "select", { id: "agentProtocol" });
  agentProtocol.value = "openai";
  const agentSubmit = append(doc, agentForm, "button", { id: "agentSubmit", type: "submit" }, "生成配置");
  const agentError = append(doc, agentForm, "p", { id: "agentError", role: "alert" }, "");
  agentError.hidden = true;
  const agentCopy = append(doc, views.agents, "button", { id: "agentCopy", "data-copy-target": "agentOutput" }, "复制");
  agentCopy.disabled = true;
  const agentOutput = append(doc, views.agents, "pre", { id: "agentOutput", "data-empty": "true" }, "尚无配置");
  const localeLinks = ["zh-CN", "en"].map((locale) =>
    append(doc, root, "a", { class: "locale-link", "data-locale": locale }, locale)
  );
  return {
    doc,
    win: null,
    elements: {
      themeToggle, themeText, themeChoices, navButtons, views, gatewayAddress, gatewayCopy,
      gatewayProviders, settingsGateway, settingsMasking,
      routeForm, routeModel, routeSubmit, routeError, routeResult, routeProviders,
      gatewayMasking: doc.getElementById("gatewayMasking"), maskForm, maskInput, maskSubmit, maskError,
      maskOutput, maskStats, agentForm, agentProtocol, agentSubmit, agentError, agentCopy, agentOutput,
      localeLinks,
    },
  };
}

function makeWindow() {
  const storage = new Map();
  const location = { hash: "", pathname: "/", search: "" };
  const calls = [];
  let nextTimer = 0;
  const timers = new Map();
  return {
    localStorage: {
      getItem: (key) => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, String(value)),
    },
    matchMedia: () => ({ matches: false, addEventListener() {} }),
    location,
    history: {
      replaceState(_state, _title, url) {
        const hashIndex = url.indexOf("#");
        location.hash = hashIndex >= 0 ? url.slice(hashIndex) : "";
      },
    },
    scrollTo(x, y) {
      calls.push(["scrollTo", x, y]);
    },
    addEventListener() {},
    setTimeout(fn, ms) {
      const id = ++nextTimer;
      timers.set(id, { fn, ms });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
    navigator: {
      clipboard: {
        writeText: async () => {},
      },
    },
    calls,
    storage,
    timers,
  };
}

function statePayload(overrides = {}) {
  return {
    status: "active",
    gatewayUrl: "http://127.0.0.1:8787",
    gateway: {
      configured: true,
      member: { status: "active", planId: "pro" },
      plans: [{ id: "pro", capabilities: ["api-gateway", "smart-routing"] }],
      providers: [
        { id: "primary", models: ["claude-sonnet"], priority: 10, weight: 10, health: "healthy", enabled: true, remainingQuota: 10, upstreamConfigured: true },
      ],
      masking: true,
    },
    messages: { ...messagesZh, ...overrides.messages },
  };
}

function makeFetch(handler) {
  const calls = [];
  async function fetchImpl(path, options = {}) {
    calls.push({ path, options });
    if (path.startsWith("/api/state")) {
      return {
        ok: true,
        async json() {
          return statePayload();
        },
      };
    }
    return handler(path, options, calls);
  }
  fetchImpl.calls = calls;
  return fetchImpl;
}

test("startClient hydrates state, switches views with focus, and drives real forms", async () => {
  const { doc, elements } = buildDom();
  const win = makeWindow();
  const fetchImpl = makeFetch(async (path, options) => {
    if (path === "/api/route-preview") {
      assert.equal(options.body, JSON.stringify({ model: "claude-sonnet" }));
      return {
        ok: true,
        async json() {
          return {
            decision: "route",
            model: "claude-sonnet",
            primary: "primary",
            fallbacks: ["fallback"],
            candidates: [{ id: "primary", health: "healthy", priority: 10 }],
          };
        },
      };
    }
    if (path === "/api/mask-preview") {
      return {
        ok: true,
        async json() {
          return { masked: "Use {{BATON_API_KEY_abc_1}}", stats: { API_KEY: 1 } };
        },
      };
    }
    if (path === "/api/agent-config") {
      return {
        ok: true,
        async json() {
          return {
            protocol: "openai",
            gatewayUrl: "http://127.0.0.1:8787",
            env: { OPENAI_BASE_URL: "http://127.0.0.1:8787/v1", OPENAI_API_KEY: "baton-local" },
          };
        },
      };
    }
    throw new Error("unexpected request");
  });

  await startClient({ document: doc, window: win, fetchImpl });
  assert.equal(elements.themeText.textContent, "外观：跟随系统");
  assert.equal(elements.gatewayAddress.textContent, "http://127.0.0.1:8787");
  assert.equal(elements.gatewayCopy.hidden, false);
  assert.equal(elements.gatewayProviders.textContent.includes("primary"), true);
  assert.equal(elements.routeProviders.textContent.includes("primary"), true);
  assert.equal(elements.settingsGateway.textContent, "http://127.0.0.1:8787");
  assert.equal(elements.settingsMasking.textContent, "已开启");
  assert.equal(doc.querySelectorAll("[data-loading]").length, 0);

  await elements.navButtons[1].click();
  assert.equal(elements.views.overview.hidden, true);
  assert.equal(elements.views.routing.hidden, false);
  assert.equal(elements.navButtons[1].getAttribute("aria-current"), "page");
  assert.equal(win.location.hash, "#routing");
  assert.equal(doc.activeElement, elements.views.routing.children[0]);
  assert.deepEqual(win.calls.at(-1), ["scrollTo", 0, 0]);

  elements.routeModel.value = "claude-sonnet";
  await elements.routeForm.dispatch("submit");
  assert.ok(elements.routeResult.textContent.includes("primary"));
  assert.ok(elements.routeResult.textContent.includes("fallback"));
  assert.equal(elements.routeSubmit.textContent, "检查路由");
  assert.equal(elements.routeSubmit.disabled, false);

  elements.maskInput.value = "Use secret";
  await elements.maskForm.dispatch("submit");
  assert.equal(elements.maskOutput.textContent, "Use {{BATON_API_KEY_abc_1}}");
  assert.ok(elements.maskStats.textContent.includes("API Key"));
  assert.equal(elements.maskOutput.getAttribute("data-empty"), "false");

  elements.agentProtocol.value = "openai";
  await elements.agentForm.dispatch("submit");
  assert.equal(elements.agentOutput.textContent, "OPENAI_BASE_URL=http://127.0.0.1:8787/v1\nOPENAI_API_KEY=baton-local");
  assert.equal(elements.agentCopy.disabled, false);

  await elements.themeChoices[2].click();
  assert.equal(doc.documentElement.dataset.theme, "dark");
  assert.equal(win.storage.get("baton.theme"), "dark");
  assert.equal(elements.themeText.textContent, "外观：深色");
  assert.equal(elements.themeChoices[2].getAttribute("aria-pressed"), "true");
  await elements.themeToggle.click();
  assert.equal(win.storage.get("baton.theme"), "system");
  assert.equal(elements.themeText.textContent, "外观：跟随系统");
  assert.deepEqual(
    elements.localeLinks.map((link) => link.getAttribute("href")),
    ["/?lang=zh-CN#routing", "/?lang=en#routing"]
  );
});

test("startClient maps API errors and localizes all loading placeholders when state fails", async () => {
  const { doc, elements } = buildDom();
  const win = makeWindow();
  const failingFetch = async (path) => {
    if (path.startsWith("/api/state")) throw new Error("offline");
    if (path === "/api/route-preview") {
      return { ok: false, async json() { return { error: "gateway_not_configured" }; } };
    }
    return { ok: false, async json() { return { error: "invalid_gateway_url" }; } };
  };
  await startClient({ document: doc, window: win, fetchImpl: failingFetch });
  assert.equal(elements.themeText.textContent, "外观：跟随系统");
  for (const node of doc.querySelectorAll("[data-loading]")) {
    assert.equal(node.textContent, "请求失败，请重试。");
  }
  assert.equal(elements.gatewayMasking.textContent, "请求失败，请重试。");
  assert.equal(elements.settingsGateway.textContent, "请求失败，请重试。");
  assert.equal(elements.settingsMasking.textContent, "请求失败，请重试。");

  elements.routeModel.value = "claude-sonnet";
  await elements.routeForm.dispatch("submit");
  assert.equal(elements.routeError.textContent, "尚未配置网关，无法计算路由。");
  elements.routeModel.value = " ";
  await elements.routeForm.dispatch("submit");
  assert.equal(elements.routeError.textContent, "请输入模型名。");

  elements.maskInput.value = " ";
  await elements.maskForm.dispatch("submit");
  assert.equal(elements.maskError.textContent, "请输入要预览脱敏的文本。");

  await elements.agentForm.dispatch("submit");
  assert.equal(elements.agentError.textContent, "网关地址无效。");
});
