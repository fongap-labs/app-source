import {
  ApiError,
  fetchConfig,
  fetchConfigStatus,
  restartGateway,
  exportConfigUrl,
  restoreConfig,
  saveConfig,
  validateConfig,
} from "../api.js";
import { badge, button, card, clear, dl, el, errorText, pageHeader, showError } from "../dom.js";
import type { Translator } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { ThemeChoice } from "../theme.js";
import type { ConfigResponse, ConfigSaveResult } from "../types.js";
import type { ViewContext } from "./context.js";

const RELEASES_URL = "https://github.com/fongap-labs/app-source/releases";

function readPath(source: Record<string, unknown>, path: string): unknown {
  return path.split(".").reduce<unknown>((current, key) => {
    if (current === null || typeof current !== "object") return undefined;
    return (current as Record<string, unknown>)[key];
  }, source);
}

function writePath(target: Record<string, unknown>, path: string, value: unknown): void {
  const parts = path.split(".");
  let cursor = target;
  for (const key of parts.slice(0, -1)) {
    if (cursor[key] === null || typeof cursor[key] !== "object") cursor[key] = {};
    cursor = cursor[key] as Record<string, unknown>;
  }
  const last = parts[parts.length - 1];
  if (last !== undefined) cursor[last] = value;
}

function numberInput(
  id: string,
  label: string,
  value: unknown,
  min: number,
  max: number,
): HTMLInputElement {
  const field = el("div", "form-field");
  const node = el("label", "field-label", label);
  node.htmlFor = id;
  const input = el("input", "input", undefined, {
    id,
    type: "number",
    min: String(min),
    max: String(max),
    value: String(typeof value === "number" ? value : ""),
  });
  field.append(node, input);
  return input;
}

function textInput(id: string, label: string, value: unknown): HTMLInputElement {
  const field = el("div", "form-field");
  const node = el("label", "field-label", label);
  node.htmlFor = id;
  const input = el("input", "input", undefined, {
    id,
    type: "text",
    value: typeof value === "string" ? value : "",
  });
  field.append(node, input);
  return input;
}

function checkboxInput(id: string, label: string, value: unknown): HTMLInputElement {
  const field = el("div", "form-field form-checkbox");
  const input = el("input", undefined, undefined, { id, type: "checkbox" });
  if (value === true) input.checked = true;
  const node = el("label", "field-label", label);
  node.htmlFor = id;
  field.append(input, node);
  return input;
}

export function renderSettings(container: HTMLElement, context: ViewContext): void {
  const { state, t, theme } = context;
  const view = el("div", "view");
  view.append(pageHeader("", t("settings.title"), t("settings.description")));

  const themeButtons = el("div", "segmented", undefined, { role: "group", "aria-label": t("theme.label") });
  const themeOptions: ThemeChoice[] = ["system", "light", "dark"];
  for (const choice of themeOptions) {
    const buttonNode = el("button", "segment-button", t(`theme.${choice}`), {
      type: "button",
      "aria-pressed": theme === choice ? "true" : "false",
    });
    buttonNode.addEventListener("click", () => context.setTheme(choice));
    themeButtons.append(buttonNode);
  }
  const languageButtons = el("div", "segmented", undefined, { role: "group", "aria-label": t("language.label") });
  for (const [code, key] of [["zh-CN", "language.zh"], ["en-US", "language.en"]] as const) {
    const buttonNode = el("button", "segment-button", t(key), {
      type: "button",
      "aria-pressed": context.locale === code ? "true" : "false",
    });
    buttonNode.addEventListener("click", () => context.setLocale(code));
    languageButtons.append(buttonNode);
  }

  const runtimeCard = card(t("settings.runtimeTitle"), dl([
    [t("settings.proxy"), state.network.proxyConfigured ? t("common.yes") : t("common.no")],
    [t("settings.customCa"), state.network.customCaConfigured ? t("common.yes") : t("common.no")],
    [t("settings.secureCookies"), state.server.secureCookies ? t("common.yes") : t("common.no")],
    [t("settings.persistUsage"), state.storage.persistUsage ? t("common.yes") : t("common.no")],
    [t("settings.configPath"), state.configured ? t("settings.configPathKnown") : t("settings.configPathUnknown")],
  ]));

  const updateLink = el("a", "btn default", [el("span", undefined, t("settings.updateLink"))], {
    href: RELEASES_URL,
    target: "_blank",
    rel: "noopener noreferrer",
  });
  const updateCard = card(t("settings.updateTitle"), [
    el("p", "muted small", t("settings.updateDescription")),
    el("div", "form-actions", [updateLink]),
  ]);

  const appearanceCard = card(t("settings.appearanceTitle"), [
    el("p", "muted small", t("settings.appearanceDescription")),
    themeButtons,
  ]);
  const languageCard = card(t("settings.languageTitle"), [
    el("p", "muted small", t("settings.languageDescription")),
    languageButtons,
  ]);

  const configBody = el("div", "form");
  const configCard = card(t("settings.configTitle"), [
    el("p", "muted small", t("settings.configDescription")),
    configBody,
  ]);

  view.append(el("div", "grid two", [appearanceCard, languageCard]));
  view.append(configCard);
  if (state.privacy.warning) {
    view.append(el("div", "banner warn section", t("settings.warning", { message: state.privacy.warning })));
  }
  view.append(el("div", "grid two section", [runtimeCard, updateCard]));

  const importArea = el("textarea", "input textarea", undefined, {
    id: "config-import",
    rows: "5",
    spellcheck: "false",
    placeholder: "{ ... }",
    "aria-label": t("settings.import"),
  });
  const importError = errorText();
  const importButton = button(t("settings.import"), {
    variant: "default",
    onClick: async () => {
      showError(importError, "");
      try {
        const parsed: unknown = JSON.parse(importArea.value);
        const current = await fetchConfig();
        await saveConfig(parsed, current.revision);
        await context.refresh();
      } catch (failure) {
        const code = failure instanceof ApiError ? failure.code : "invalidJson";
        showError(importError, t(errorMessageKey(code)));
      }
    },
  });
  view.append(
    card(t("settings.dataTitle"), [
      el("p", "muted small", t("settings.importHint")),
      el("div", "form-actions", [
        el("a", "btn default", t("settings.export"), {
          href: exportConfigUrl(),
          download: "baton-config-export.json",
        }),
      ]),
      importArea,
      el("div", "form-actions", [importButton]),
      importError,
    ]),
  );
  view.append(el("p", "muted small section", t("settings.configHint")));
  container.append(view);
  void loadConfigForm(configBody, context, t);
}

async function loadConfigForm(
  container: HTMLElement,
  context: ViewContext,
  t: Translator,
): Promise<void> {
  container.append(el("p", "muted small", t("settings.loadingConfig")));
  let response: ConfigResponse;
  try {
    response = await fetchConfig();
  } catch (error) {
    clear(container);
    showError(errorText(), t("common.requestFailed"));
    return;
  }
  clear(container);
  const base = response.config;
  const hostField = textInput("cfg-host", t("settings.fieldHost"), readPath(base, "server.host"));
  const portField = numberInput("cfg-port", t("settings.fieldPort"), readPath(base, "server.port"), 1, 65535);
  const attemptsField = numberInput(
    "cfg-attempts",
    t("settings.fieldMaxAttempts"),
    readPath(base, "routing.max_attempts"),
    1,
    20,
  );
  const cooldownField = numberInput(
    "cfg-cooldown",
    t("settings.fieldCooldownMs"),
    readPath(base, "routing.cooldown_ms"),
    0,
    3_600_000,
  );
  const timeoutField = numberInput(
    "cfg-timeout",
    t("settings.fieldTimeoutMs"),
    readPath(base, "routing.default_timeout_ms"),
    100,
    600_000,
  );
  const entitlementsField = checkboxInput(
    "cfg-entitlements",
    t("settings.fieldRequireEntitlements"),
    readPath(base, "routing.require_entitlements"),
  );
  const privacyField = checkboxInput(
    "cfg-privacy",
    t("settings.fieldPrivacyEnabled"),
    readPath(base, "privacy.enabled"),
  );
  const persistField = checkboxInput(
    "cfg-persist",
    t("settings.fieldPersistUsage"),
    readPath(base, "storage.persist_usage"),
  );
  const status = el("div", "banner");
  status.hidden = true;
  const error = errorText();
  const validateButton = button(t("settings.validate"), { variant: "default" });
  const saveButton = button(t("settings.saveApply"), { variant: "primary" });
  const restoreButton = button(t("settings.restore"), { variant: "default" });
  const restartButton = button(t("settings.restart"), { variant: "danger" });
  restartButton.hidden = true;
  const actions = el("div", "form-actions", [validateButton, saveButton, restoreButton, restartButton]);

  container.append(
    el("div", "grid two", [
      hostField.parentElement ?? hostField,
      portField.parentElement ?? portField,
      attemptsField.parentElement ?? attemptsField,
      cooldownField.parentElement ?? cooldownField,
      timeoutField.parentElement ?? timeoutField,
    ]),
    el("div", "form-checks", [
      entitlementsField.parentElement ?? entitlementsField,
      privacyField.parentElement ?? privacyField,
      persistField.parentElement ?? persistField,
    ]),
    actions,
    status,
    error,
  );

  let revision = response.revision;
  const draft = (): Record<string, unknown> => {
    const copy = structuredClone(base) as Record<string, unknown>;
    writePath(copy, "server.host", hostField.value.trim());
    writePath(copy, "server.port", Number(portField.value));
    writePath(copy, "routing.max_attempts", Number(attemptsField.value));
    writePath(copy, "routing.cooldown_ms", Number(cooldownField.value));
    writePath(copy, "routing.default_timeout_ms", Number(timeoutField.value));
    writePath(copy, "routing.require_entitlements", entitlementsField.checked);
    writePath(copy, "privacy.enabled", privacyField.checked);
    writePath(copy, "storage.persist_usage", persistField.checked);
    return copy;
  };
  const showStatus = (result: ConfigSaveResult): void => {
    status.hidden = false;
    clear(status);
    status.append(badge(result.restartRequired ? t("settings.savedRestart") : t("settings.savedApplied"), result.restartRequired ? "warn" : "ok"));
    restartButton.hidden = !result.restartRequired;
    if (result.restartRequired) {
      status.append(el("span", "block muted small", t("settings.restartHint")));
    }
  };
  const reportError = (failure: unknown): void => {
    const code = failure instanceof ApiError ? failure.code : "requestFailed";
    showError(error, t(errorMessageKey(code)));
  };

  validateButton.addEventListener("click", async () => {
    showError(error, "");
    try {
      const result = await validateConfig(draft());
      status.hidden = false;
      clear(status);
      status.append(badge(result.valid ? t("settings.valid") : t("common.requestFailed"), result.valid ? "ok" : "danger"));
      if (!result.valid && result.error) {
        showError(error, `${result.error.code} (${result.error.path}): ${result.error.message}`);
      }
    } catch (failure) {
      reportError(failure);
    }
  });
  saveButton.addEventListener("click", async () => {
    showError(error, "");
    saveButton.disabled = true;
    try {
      const result = await saveConfig(draft(), revision);
      revision = result.revision;
      showStatus(result);
      await context.refresh();
    } catch (failure) {
      reportError(failure);
    } finally {
      saveButton.disabled = false;
    }
  });
  restoreButton.addEventListener("click", async () => {
    showError(error, "");
    restoreButton.disabled = true;
    try {
      const result = await restoreConfig();
      revision = result.revision;
      showStatus(result);
      await context.refresh();
    } catch (failure) {
      reportError(failure);
    } finally {
      restoreButton.disabled = false;
    }
  });
  restartButton.addEventListener("click", async () => {
    showError(error, "");
    try {
      await restartGateway();
    } catch (failure) {
      reportError(failure);
    }
  });
  try {
    const statusPayload = await fetchConfigStatus();
    if (statusPayload.restartRequired) {
      status.hidden = false;
      clear(status);
      status.append(badge(t("settings.savedRestart"), "warn"));
      status.append(el("span", "block muted small", t("settings.restartFields", { fields: statusPayload.restartFields.join(", ") })));
      restartButton.hidden = false;
    }
  } catch {}
}
