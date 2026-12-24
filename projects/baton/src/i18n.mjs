export const SUPPORTED_LOCALES = Object.freeze(["zh-CN", "en"]);
export const DEFAULT_LOCALE = "zh-CN";

const MESSAGES = Object.freeze({
  "zh-CN": Object.freeze({
    "app.name": "Baton",
    "app.tagline": "智能 AI 权益网关",
    "nav.overview": "概览",
    "nav.label": "功能导航",
    "nav.members": "会员权益",
    "nav.gateway": "API 网关",
    "nav.routing": "智能分流",
    "nav.masking": "会话脱敏",
    "nav.agents": "Agent 接入",
    "nav.settings": "设置",
    "status.active": "生效中",
    "status.blocked": "已阻塞",
    "action.copy": "复制",
    "action.save": "保存",
    "action.cancel": "取消",
    "route.primary": "主路由：{provider}",
    "route.fallback": "回退：{provider}",
    "language.label": "语言",
    "language.zh": "中文",
    "language.en": "English",
    "gateway.label": "网关地址",
    "gateway.loopback": "仅本机回环访问",
  }),
  en: Object.freeze({
    "app.name": "Baton",
    "app.tagline": "Smart AI entitlement gateway",
    "nav.overview": "Overview",
    "nav.label": "Sections",
    "nav.members": "Members",
    "nav.gateway": "API Gateway",
    "nav.routing": "Smart Routing",
    "nav.masking": "Conversation Masking",
    "nav.agents": "Agent Access",
    "nav.settings": "Settings",
    "status.active": "Active",
    "status.blocked": "Blocked",
    "action.copy": "Copy",
    "action.save": "Save",
    "action.cancel": "Cancel",
    "route.primary": "Primary route: {provider}",
    "route.fallback": "Fallback: {provider}",
    "language.label": "Language",
    "language.zh": "中文",
    "language.en": "English",
    "gateway.label": "Gateway endpoint",
    "gateway.loopback": "Loopback only",
  }),
});

export function normalizeLocale(value) {
  if (typeof value !== "string") {
    return null;
  }
  const lowered = value.trim().toLowerCase();
  if (lowered === "zh" || lowered === "zh-cn" || lowered.startsWith("zh-")) {
    return "zh-CN";
  }
  if (lowered === "en" || lowered.startsWith("en-")) {
    return "en";
  }
  return null;
}

export function translationKeys(locale) {
  const resolved = normalizeLocale(locale) ?? DEFAULT_LOCALE;
  return Object.freeze(Object.keys(MESSAGES[resolved]).sort());
}

export function createTranslator(locale) {
  const resolved = normalizeLocale(locale) ?? DEFAULT_LOCALE;
  const messages = MESSAGES[resolved];
  function t(key, params = {}) {
    if (typeof key !== "string" || key.trim() === "") {
      throw new TypeError("Translation key must be a non-empty string.");
    }
    if (!Object.hasOwn(messages, key)) {
      throw new RangeError(`Unknown translation key: ${key}.`);
    }
    if (params === null || typeof params !== "object" || Array.isArray(params)) {
      throw new TypeError("Translation parameters must be an object.");
    }
    return messages[key].replace(/\{([a-zA-Z0-9_]+)\}/g, (_, name) => {
      if (!Object.hasOwn(params, name)) {
        throw new RangeError(`Missing translation parameter: ${name}.`);
      }
      return String(params[name]);
    });
  }
  return Object.freeze({ locale: resolved, t });
}
