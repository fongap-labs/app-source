import { card, dl, el, pageHeader } from "../dom.js";
import type { ThemeChoice } from "../theme.js";
import type { ViewContext } from "./context.js";

const RELEASES_URL = "https://github.com/fongap-labs/app-source/releases";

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

  view.append(el("div", "grid two", [appearanceCard, languageCard]));
  if (state.privacy.warning) {
    view.append(el("div", "banner warn section", t("settings.warning", { message: state.privacy.warning })));
  }
  view.append(el("div", "grid two section", [runtimeCard, updateCard]));
  view.append(el("p", "muted small section", t("settings.configHint")));
  container.append(view);
}
