import { ApiError, previewMask } from "../api.js";
import { badge, button, card, chip, dl, el, errorText, pageHeader, setButtonLabel, showError } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { ViewContext } from "./context.js";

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
  container.append(view);
}
