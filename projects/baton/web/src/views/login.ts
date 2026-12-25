import { ApiError, login } from "../api.js";
import { button, clear, el, errorText, setButtonLabel, showError } from "../dom.js";
import type { Translator } from "../dom.js";
import { createIcon } from "../icons.js";
import type { Locale } from "../i18n.js";

export function renderLogin(
  container: HTMLElement,
  t: Translator,
  locale: Locale,
  onLocale: (locale: Locale) => void,
  onSuccess: () => Promise<void>,
): void {
  clear(container);
  const shell = el("main", "login-shell");
  const panel = el("section", "login-panel");
  const brand = el("div", "login-brand");
  const mark = el("span", "brand-mark");
  mark.append(createIcon("shield"));
  brand.append(mark, el("div", "brand-copy", [el("strong", "brand-name", t("app.name")), el("span", "brand-tagline", t("app.tagline"))]));
  panel.append(brand);
  panel.append(el("h1", "login-title", t("login.title")));
  panel.append(el("p", "login-description", t("login.description")));
  const form = el("form", "form");
  const label = el("label", "field-label", t("login.tokenLabel"));
  label.htmlFor = "admin-token";
  const input = el("input", "input", undefined, {
    id: "admin-token",
    name: "token",
    type: "password",
    autocomplete: "current-password",
    required: "",
    placeholder: t("login.tokenPlaceholder"),
    maxlength: "512",
  });
  input.setAttribute("spellcheck", "false");
  const error = errorText();
  const submit = button(t("login.submit"), { type: "submit", variant: "primary", icon: "lock" });
  const actions = el("div", "form-actions");
  actions.append(submit);
  form.append(label, input, actions, error);
  panel.append(form);
  panel.append(el("p", "login-note", t("login.securityNote")));
  const locales = el("div", "login-locales", undefined, {
    role: "group",
    "aria-label": t("language.label"),
  });
  for (const code of ["zh-CN", "en-US"] as Locale[]) {
    const link = el("button", "link-button", code === "zh-CN" ? t("language.zh") : t("language.en"), {
      type: "button",
      "aria-pressed": code === locale ? "true" : "false",
    });
    link.addEventListener("click", () => onLocale(code));
    locales.append(link);
  }
  panel.append(locales);
  shell.append(panel);
  container.append(shell);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const token = input.value.trim();
    showError(error, "");
    if (!token) {
      showError(error, t("login.noToken"));
      return;
    }
    submit.disabled = true;
    setButtonLabel(submit, t("login.submitting"));
    try {
      await login(token);
      input.value = "";
      await onSuccess();
    } catch (caught) {
      if (caught instanceof ApiError) {
        if (caught.code === "RATE_LIMITED") showError(error, t("login.rateLimited"));
        else if (caught.code === "UNAUTHORIZED") showError(error, t("login.invalid"));
        else showError(error, t("common.requestFailed"));
      } else {
        showError(error, t("common.requestFailed"));
      }
    } finally {
      submit.disabled = false;
      setButtonLabel(submit, t("login.submit"));
    }
  });
  input.focus();
}
