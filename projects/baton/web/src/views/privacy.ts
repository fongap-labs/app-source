import { ApiError, fetchConfig, previewMask, saveConfig } from "../api.js";
import { badge, button, card, chip, clear, dl, el, errorText, pageHeader, setButtonLabel, showError } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { ViewContext } from "./context.js";

interface CustomRule {
  kind: string;
  pattern: string;
}

function loadSettings(host: HTMLElement, context: ViewContext): void {
  const { t } = context;
  void fetchConfig()
    .then((configResponse) => {
      clear(host);
      const privacy = (configResponse.config.privacy ?? {}) as Record<string, unknown>;
      const modeSelect = el("select", "input", undefined, { id: "privacy-mode" });
      for (const [value, key] of [
        ["off", "privacy.modeOff"],
        ["standard", "privacy.modeStandard"],
        ["custom", "privacy.modeCustom"],
      ] as const) {
        const option = el("option", undefined, t(key), { value });
        if (privacy.mode === value) option.selected = true;
        modeSelect.append(option);
      }
      const toolCheckbox = el("input", undefined, undefined, { id: "privacy-tool-args", type: "checkbox" });
      if (privacy.mask_tool_arguments !== false) toolCheckbox.checked = true;
      const rules: CustomRule[] = Array.isArray(privacy.custom_rules)
        ? (privacy.custom_rules as CustomRule[]).map((rule) => ({ kind: rule.kind, pattern: rule.pattern }))
        : [];
      const rulesHost = el("div", "stack");
      const renderRules = (): void => {
        clear(rulesHost);
        rules.forEach((rule, index) => {
          const kindInput = el("input", "input", undefined, { value: rule.kind, "aria-label": t("privacy.ruleKind") });
          const patternInput = el("input", "input", undefined, { value: rule.pattern, "aria-label": t("privacy.rulePattern") });
          kindInput.addEventListener("input", () => { rule.kind = kindInput.value; });
          patternInput.addEventListener("input", () => { rule.pattern = patternInput.value; });
          rulesHost.append(
            el("div", "row", [
              kindInput,
              patternInput,
              button(t("privacy.removeRule"), {
                variant: "ghost",
                onClick: () => {
                  rules.splice(index, 1);
                  renderRules();
                },
              }),
            ]),
          );
        });
        rulesHost.append(
          button(t("privacy.addRule"), {
            variant: "default",
            onClick: () => {
              rules.push({ kind: "CUSTOM", pattern: "(?P<secret>\\bSECRET-[A-Z0-9]{8}\\b)" });
              renderRules();
            },
          }),
        );
      };
      renderRules();
      const error = errorText();
      const status = el("div", "banner");
      status.hidden = true;
      const save = button(t("privacy.saveSettings"), {
        variant: "primary",
        onClick: async () => {
          showError(error, "");
          const config = structuredClone(configResponse.config);
          const target = (config.privacy ?? {}) as Record<string, unknown>;
          target.mode = modeSelect.value;
          target.enabled = modeSelect.value !== "off";
          target.mask_tool_arguments = toolCheckbox.checked;
          target.custom_rules = rules.filter((rule) => rule.kind.trim() && rule.pattern.trim());
          config.privacy = target;
          try {
            const result = await saveConfig(config, configResponse.revision);
            configResponse.revision = result.revision;
            status.hidden = false;
            clear(status);
            status.append(badge(result.restartRequired ? t("settings.savedRestart") : t("privacy.settingsSaved"), result.restartRequired ? "warn" : "ok"));
            await context.refresh();
          } catch (failure) {
            const code = failure instanceof ApiError ? failure.code : "requestFailed";
            showError(error, t(errorMessageKey(code)));
          }
        },
      });
      const modeField = el("div", "form-field");
      const modeLabel = el("label", "field-label", t("privacy.modeTitle"));
      modeLabel.htmlFor = "privacy-mode";
      modeField.append(modeLabel, modeSelect);
      const toolField = el("div", "form-field form-checkbox", [
        toolCheckbox,
        el("label", "field-label", t("privacy.maskToolArguments"), { for: "privacy-tool-args" }),
      ]);
      host.append(card(t("privacy.modeTitle"), [
        modeField,
        toolField,
        el("p", "muted small", t("privacy.customRulesTitle")),
        rulesHost,
        el("div", "form-actions", [save]),
        error,
        status,
      ]));
    })
    .catch(() => undefined);
}

export function renderPrivacy(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  view.append(pageHeader("", t("privacy.title"), t("privacy.description")));

  const statusCard = card(t("privacy.statusTitle"), [
    el("div", "service-line", [
      badge(
        state.privacy.enabled ? t("status.enabled") : t("status.disabledState"),
        state.privacy.enabled ? "ok" : "warn",
      ),
    ]),
    dl([
      [t("privacy.enabled"), state.privacy.enabled ? t("status.enabled") : t("status.disabledState")],
      [t("privacy.rulesVersion"), state.privacy.rulesVersion],
      [t("privacy.rulesCount"), String(state.privacy.rulesCount)],
    ]),
    state.privacy.warning
      ? el("div", "banner warn", [el("strong", undefined, t("privacy.warningTitle")), el("span", undefined, state.privacy.warning)])
      : null,
  ]);

  const label = el("label", "field-label", t("privacy.inputLabel"));
  label.htmlFor = "mask-input";
  const textarea = el("textarea", "input textarea", undefined, {
    id: "mask-input",
    name: "text",
    rows: "6",
    maxlength: String(state.limits.max_mask_preview_chars),
    spellcheck: "false",
    placeholder: t("privacy.placeholder"),
  });
  const error = errorText();
  const submit = button(t("privacy.run"), { type: "submit", variant: "primary", icon: "shield" });
  const form = el("form", "form");
  form.append(label, textarea, el("div", "form-actions", [submit]), error, el("p", "muted small", t("privacy.note")));

  const output = el("pre", "code-block", t("privacy.outputEmpty"), {
    id: "mask-output",
    "data-empty": "true",
    "aria-live": "polite",
  });
  const stats = el("div", "chips");
  stats.append(el("span", "muted small", t("privacy.statsEmpty")));
  const outputCard = card(t("privacy.outputTitle"), [
    output,
    el("h3", undefined, t("privacy.statsTitle")),
    stats,
  ]);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    showError(error, "");
    const text = textarea.value;
    if (!text.trim()) {
      showError(error, t("privacy.errorEmpty"));
      return;
    }
    if (text.length > state.limits.max_mask_preview_chars) {
      showError(error, t("privacy.errorTooLong"));
      return;
    }
    submit.disabled = true;
    setButtonLabel(submit, t("privacy.running"));
    try {
      const result = await previewMask(text);
      output.textContent = result.masked;
      output.dataset.empty = "false";
      stats.replaceChildren();
      const entries = Object.entries(result.stats);
      if (entries.length === 0) {
        stats.append(el("span", "muted small", t("privacy.statsEmpty")));
      } else {
        for (const [kind, count] of entries) {
          stats.append(chip(`${t(`privacy.kind.${kind}`)} × ${count}`));
        }
      }
    } catch (caught) {
      const code = caught instanceof ApiError ? caught.code : "requestFailed";
      if (code === "UNAUTHORIZED") {
        await context.logout();
        return;
      }
      showError(error, t(errorMessageKey(code)));
    } finally {
      submit.disabled = false;
      setButtonLabel(submit, t("privacy.run"));
    }
  });

  view.append(el("div", "grid wide-left", [
    card(t("privacy.tryTitle"), [el("p", "muted small", t("privacy.tryDescription")), form]),
    statusCard,
  ]));
  view.append(outputCard);
  const settingsHost = el("div", "section");
  view.append(settingsHost);
  container.append(view);
  loadSettings(settingsHost, context);
}
