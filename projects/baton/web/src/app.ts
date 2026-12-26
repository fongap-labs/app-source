import { ApiError, fetchSessionStatus, fetchState, logout as apiLogout, setClientToken } from "./api.js";
import { clear, el } from "./dom.js";
import type { Translator } from "./dom.js";
import { createTranslator, normalizeLocale, type Locale } from "./i18n.js";
import { createIcon, type IconName } from "./icons.js";
import { LOCALE_KEY } from "./theme.js";
import { applyTheme, nextThemeChoice, readTheme, watchSystemTheme, writeTheme, type ThemeChoice } from "./theme.js";
import type { AppState } from "./types.js";
import type { ViewContext, ViewId } from "./views/context.js";
import { renderAccess } from "./views/access.js";
import { renderAccounts } from "./views/accounts.js";
import { renderLogin } from "./views/login.js";
import { renderModels } from "./views/models.js";
import { renderObservability } from "./views/observability.js";
import { renderOverview } from "./views/overview.js";
import { renderPrivacy } from "./views/privacy.js";
import { renderProviders } from "./views/providers.js";
import { renderRouting } from "./views/routing.js";
import { renderSettings } from "./views/settings.js";

const clientToken = new URL(import.meta.url).searchParams.get("client_token") || null;
setClientToken(clientToken);

const VIEWS: readonly ViewId[] = [
  "overview",
  "accounts",
  "providers",
  "models",
  "routing",
  "access",
  "privacy",
  "observability",
  "settings",
];

const VIEW_ICONS: Record<ViewId, IconName> = {
  overview: "overview",
  accounts: "login",
  providers: "providers",
  models: "models",
  routing: "routing",
  access: "access",
  privacy: "privacy",
  observability: "observability",
  settings: "settings",
};

class ConsoleApp {
  private readonly root: HTMLElement;
  private state: AppState | null = null;
  private locale: Locale;
  private theme: ThemeChoice;
  private currentView: ViewId;
  private shell: HTMLElement | null = null;
  private content: HTMLElement | null = null;
  private refreshing = false;

  constructor(root: HTMLElement) {
    this.root = root;
    this.theme = readTheme(window.localStorage);
    this.locale = this.resolveInitialLocale();
    this.currentView = parseView(window.location.hash.slice(1)) ?? "overview";
  }

  private resolveInitialLocale(): Locale {
    const params = new URLSearchParams(window.location.search);
    const fromUrl = normalizeLocale(params.get("lang"));
    if (fromUrl) return fromUrl;
    try {
      const stored = normalizeLocale(window.localStorage.getItem(LOCALE_KEY));
      if (stored) return stored;
    } catch {}
    const fromNavigator = normalizeLocale(navigator.language);
    if (fromNavigator) return fromNavigator;
    return "zh-CN";
  }

  private translate(): Translator {
    return createTranslator(this.locale);
  }

  private applyTheme(next?: ThemeChoice): void {
    if (next) {
      this.theme = next;
      writeTheme(window.localStorage, next);
    }
    applyTheme(document, window, this.theme);
    const t = this.translate();
    const themeButton = document.getElementById("themeToggle");
    if (themeButton) {
      const label = t("theme.toggleLabel", { theme: t(`theme.${this.theme}`) });
      themeButton.setAttribute("aria-label", label);
      themeButton.title = label;
    }
    if (this.currentView === "settings" && this.state) this.renderActiveView(false);
  }

  async start(): Promise<void> {
    document.documentElement.lang = this.locale;
    this.applyTheme();
    watchSystemTheme(window, () => {
      if (this.theme === "system") this.applyTheme();
    });
    window.addEventListener("hashchange", () => {
      const view = parseView(window.location.hash.slice(1));
      if (view && this.state && view !== this.currentView) {
        this.currentView = view;
        this.updateNavigation();
        this.renderActiveView(true);
      }
    });
    if (clientToken) {
      await this.loadClientState();
      return;
    }
    try {
      const session = await fetchSessionStatus();
      if (!session.authenticated) {
        this.renderLoginScreen();
        return;
      }
      this.state = await fetchState();
      this.renderShell();
    } catch {
      this.renderLoginScreen();
    }
  }

  private async loadClientState(): Promise<void> {
    try {
      this.state = await fetchState();
      this.renderShell();
    } catch {
      this.renderClientError();
    }
  }

  private renderClientError(): void {
    const t = this.translate();
    clear(this.root);
    const retry = el("button", "btn primary", t("topbar.refresh"), { type: "button" });
    retry.addEventListener("click", () => void this.loadClientState());
    this.root.append(
      el("main", "login-shell", [
        el("section", "login-panel", [
          el("h1", "login-title", t("app.name")),
          el("p", "login-description", t("common.requestFailed")),
          retry,
        ]),
      ]),
    );
  }

  private renderLoginScreen(): void {
    this.shell = null;
    this.state = null;
    document.title = `${this.translate()("app.name")} · ${this.translate()("login.submit")}`;
    clear(this.root);
    renderLogin(
      this.root,
      this.translate(),
      this.locale,
      (locale) => {
        this.setLocale(locale, true);
      },
      async () => {
        try {
          this.state = await fetchState();
          this.renderShell();
        } catch {
          this.renderLoginScreen();
        }
      },
    );
  }

  private setLocale(locale: Locale, rerender: boolean): void {
    if (locale === this.locale && !rerender) return;
    this.locale = locale;
    try {
      window.localStorage.setItem(LOCALE_KEY, locale);
    } catch {}
    document.documentElement.lang = locale;
    const url = new URL(window.location.href);
    url.searchParams.set("lang", locale);
    window.history.replaceState(null, "", url.pathname + url.search + window.location.hash);
    if (!this.state) {
      this.renderLoginScreen();
      return;
    }
    if (rerender) this.renderShell();
  }

  private setView(view: ViewId, focusHeading: boolean, updateHash: boolean): void {
    this.currentView = view;
    if (updateHash) {
      const hash = view === "overview" ? "" : `#${view}`;
      if (window.location.hash !== hash) {
        window.history.replaceState(null, "", window.location.pathname + window.location.search + hash);
      }
    }
    this.updateNavigation();
    this.renderActiveView(focusHeading);
  }

  private updateNavigation(): void {
    if (!this.shell) return;
    for (const button of Array.from(this.shell.querySelectorAll<HTMLButtonElement>(".nav-button"))) {
      if (button.dataset.view === this.currentView) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
    }
    const t = this.translate();
    document.title = `${t("app.name")} · ${t(`nav.${this.currentView}`)}`;
  }

  private renderShell(): void {
    if (!this.state) return;
    const t = this.translate();
    const root = el("div", "app-shell");
    const sidebar = el("aside", "sidebar");
    const brand = el("button", "brand-button", undefined, { type: "button", "aria-label": t("app.name") });
    brand.append(
      el("img", "brand-logo", undefined, { src: "/icon.svg", alt: "", width: "32", height: "32" }),
      el("span", "brand-copy", [
        el("strong", "brand-name", t("app.name")),
        el("span", "brand-tagline", t("app.tagline")),
      ]),
    );
    brand.addEventListener("click", () => this.setView("overview", true, true));
    sidebar.append(brand);
    const nav = el("nav", "sidebar-nav", undefined, { "aria-label": t("nav.label") });
    for (const view of VIEWS) {
      const buttonNode = el("button", "nav-button", undefined, { type: "button", "data-view": view });
      buttonNode.append(createIcon(VIEW_ICONS[view]), el("span", undefined, t(`nav.${view}`)));
      if (view === this.currentView) buttonNode.setAttribute("aria-current", "page");
      buttonNode.addEventListener("click", () => this.setView(view, true, true));
      nav.append(buttonNode);
    }
    sidebar.append(nav);

    const main = el("div", "main-column");
    const topbar = el("header", "topbar");
    const actions = el("div", "topbar-actions");
    const refreshButton = el("button", "icon-button", undefined, {
      type: "button",
      "aria-label": t("topbar.refresh"),
      title: t("topbar.refresh"),
    });
    refreshButton.append(createIcon("refresh"));
    refreshButton.addEventListener("click", () => void this.refreshState(refreshButton));
    const themeLabel = t("theme.toggleLabel", { theme: t(`theme.${this.theme}`) });
    const themeButton = el("button", "icon-button", undefined, {
      type: "button",
      id: "themeToggle",
      "aria-label": themeLabel,
      title: themeLabel,
    });
    themeButton.append(createIcon("theme"));
    themeButton.addEventListener("click", () => this.applyTheme(nextThemeChoice(this.theme)));
    const localeGroup = el("div", "locale-switch", undefined, { role: "group", "aria-label": t("language.label") });
    for (const [code, key] of [["zh-CN", "language.zh"], ["en-US", "language.en"]] as const) {
      const localeButton = el("button", "locale-button", t(key), {
        type: "button",
        "aria-pressed": this.locale === code ? "true" : "false",
      });
      localeButton.addEventListener("click", () => this.setLocale(code, true));
      localeGroup.append(localeButton);
    }
    actions.append(refreshButton, themeButton, localeGroup);
    if (!clientToken) {
      const logoutButton = el("button", "icon-button", undefined, {
        type: "button",
        "aria-label": t("topbar.logout"),
        title: t("topbar.logout"),
      });
      logoutButton.append(createIcon("logout"));
      logoutButton.addEventListener("click", () => void this.logout());
      actions.append(logoutButton);
    }
    topbar.append(actions);
    const content = el("main", "content");
    this.content = content;
    main.append(topbar, content);
    root.append(sidebar, main);
    clear(this.root);
    this.root.append(root);
    this.shell = root;
    this.updateNavigation();
    this.renderActiveView(false);
  }

  private async refreshState(button?: HTMLButtonElement): Promise<void> {
    if (this.refreshing) return;
    this.refreshing = true;
    if (button) button.disabled = true;
    try {
      this.state = await fetchState();
      this.renderShell();
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) {
        await this.logout();
      }
    } finally {
      this.refreshing = false;
      if (button) button.disabled = false;
    }
  }

  private context(): ViewContext {
    if (!this.state) throw new Error("state_missing");
    return {
      state: this.state,
      t: this.translate(),
      locale: this.locale,
      theme: this.theme,
      navigate: (view) => this.setView(view, true, true),
      setTheme: (choice) => this.applyTheme(choice),
      setLocale: (locale) => this.setLocale(locale, true),
      logout: () => this.logout(),
      refresh: () => this.refreshState(),
    };
  }

  private renderActiveView(focusHeading: boolean): void {
    if (!this.content || !this.state) return;
    clear(this.content);
    const context = this.context();
    try {
      switch (this.currentView) {
        case "overview":
          renderOverview(this.content, context);
          break;
        case "accounts":
          renderAccounts(this.content, context);
          break;
        case "providers":
          renderProviders(this.content, context);
          break;
        case "models":
          renderModels(this.content, context);
          break;
        case "routing":
          renderRouting(this.content, context);
          break;
        case "access":
          renderAccess(this.content, context);
          break;
        case "privacy":
          renderPrivacy(this.content, context);
          break;
        case "observability":
          renderObservability(this.content, context);
          break;
        case "settings":
          renderSettings(this.content, context);
          break;
      }
    } catch {
      this.content.replaceChildren(el("div", "banner danger", context.t("common.requestFailed")));
    }
    if (focusHeading) {
      window.scrollTo(0, 0);
      const heading = this.content.querySelector<HTMLElement>("h1");
      heading?.focus();
    }
  }

  private async logout(): Promise<void> {
    try {
      await apiLogout();
    } catch {}
    this.renderLoginScreen();
  }
}

function parseView(value: string): ViewId | null {
  return (VIEWS as readonly string[]).includes(value) ? (value as ViewId) : null;
}

function boot(): void {
  const root = document.getElementById("app");
  if (!root) return;
  const app = new ConsoleApp(root);
  void app.start();
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", boot);
} else {
  boot();
}
