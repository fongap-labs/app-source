import {
  ApiError,
  cancelSubscriptionLogin,
  fetchSubscriptionLoginStatus,
  fetchSubscriptionProviders,
  fetchSubscriptions,
  startSubscriptionLogin,
  subscriptionAction,
} from "../api.js";
import {
  badge,
  button,
  card,
  chip,
  clear,
  copyText,
  el,
  emptyState,
  errorText,
  pageHeader,
  showError,
} from "../dom.js";
import type { Translator } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { SubscriptionInfo, SubscriptionLoginStart, SubscriptionProviderInfo } from "../types.js";
import type { ViewContext } from "./context.js";

function errorOf(t: Translator, failure: unknown): string {
  const code = failure instanceof ApiError ? failure.code : "requestFailed";
  return t(errorMessageKey(code));
}

export function renderAccounts(container: HTMLElement, context: ViewContext): void {
  const { t } = context;
  const view = el("div", "view");
  const addMember = button(t("accounts.addMember"), { variant: "primary" });
  const addApi = button(t("accounts.addCustomApi"), { variant: "default" });
  view.append(pageHeader("", t("accounts.title"), t("accounts.description")));

  const quickstart = card(t("accounts.quickstart"), [
    el("div", "grid two", [
      el("div", "card", [
        el("h3", "card-title", t("accounts.addMember")),
        el("p", "muted small", t("accounts.memberIntro")),
        el("div", "form-actions", [addMember]),
      ]),
      el("div", "card", [
        el("h3", "card-title", t("accounts.addCustomApi")),
        el("p", "muted small", t("accounts.customIntro")),
        el("div", "form-actions", [addApi]),
      ]),
    ]),
  ]);
  const loginHost = el("div", "section");
  const accountsHost = el("div", "section");
  const providersHost = el("div", "section");
  view.append(quickstart, loginHost, accountsHost, providersHost);
  container.append(view);

  addApi.addEventListener("click", () => context.navigate("providers"));
  addMember.addEventListener("click", () => void beginLogin());

  let pollTimer: number | undefined;
  let pending: SubscriptionLoginStart | null = null;

  const stopPolling = (): void => {
    if (pollTimer !== undefined) window.clearInterval(pollTimer);
    pollTimer = undefined;
    pending = null;
  };

  const renderAccounts = async (): Promise<void> => {
    clear(accountsHost);
    try {
      const items = await fetchSubscriptions();
      if (items.length === 0) {
        accountsHost.append(card(t("accounts.connected"), [emptyState(t("accounts.empty"))]));
        return;
      }
      for (const item of items) {
        accountsHost.append(renderAccountCard(item));
      }
    } catch (failure) {
      accountsHost.append(el("div", "banner danger", errorOf(t, failure)));
    }
  };

  const renderAccountCard = (item: SubscriptionInfo): HTMLElement => {
    const resultHost = el("div", "banner");
    resultHost.hidden = true;
    const runAction = async (
      action: "validate" | "refresh" | "models" | "quota" | "send-request" | "logout",
      body: Record<string, unknown> = {},
    ): Promise<void> => {
      showError(resultHost, "");
      try {
        const result = await subscriptionAction(item.account_id, action, body);
        resultHost.hidden = false;
        clear(resultHost);
        resultHost.append(el("span", undefined, JSON.stringify(result)));
        if (action === "logout") {
          await renderAccounts();
          await context.refresh();
        }
      } catch (failure) {
        showError(resultHost, errorOf(t, failure));
      }
    };
    const promptInput = el("input", "input", undefined, {
      id: `prompt-${item.account_id}`,
      type: "text",
      value: "Say hello",
      "aria-label": t("accounts.testPrompt"),
    });
    const actions = el("div", "form-actions", [
      button(t("accounts.validate"), { variant: "default", onClick: () => void runAction("validate") }),
      button(t("accounts.refresh"), { variant: "default", onClick: () => void runAction("refresh") }),
      button(t("accounts.models"), { variant: "default", onClick: () => void runAction("models") }),
      button(t("accounts.testInference"), {
        variant: "primary",
        onClick: () => void runAction("send-request", { model: item.models[0] ?? "", prompt: promptInput.value }),
      }),
      button(t("accounts.logout"), { variant: "danger", onClick: () => void runAction("logout") }),
    ]);
    return card(item.email ?? item.account_id, [
      el("div", "chips", [
        badge(t("accounts.statusPass"), "ok"),
        chip(`${t("accounts.quotaUnavailable")}`),
        ...item.models.slice(0, 8).map((model) => chip(model)),
      ]),
      promptInput,
      actions,
      resultHost,
    ]);
  };

  const beginLogin = async (): Promise<void> => {
    clear(loginHost);
    const error = errorText();
    try {
      pending = await startSubscriptionLogin("chatgpt-siwc");
    } catch (failure) {
      showError(error, errorOf(t, failure));
      loginHost.append(card(t("accounts.loginWithChatgpt"), [error]));
      return;
    }
    const current = pending;
    const link = el("a", "btn primary", t("accounts.openBrowser"), {
      href: current.authorizeUrl,
      target: "_blank",
      rel: "noopener noreferrer",
    });
    const copy = button(t("accounts.copyAuthUrl"), {
      variant: "default",
      onClick: () => void copyText(current.authorizeUrl),
    });
    const cancel = button(t("accounts.cancelLogin"), {
      variant: "ghost",
      onClick: () => {
        stopPolling();
        void cancelSubscriptionLogin(current.loginId).catch(() => undefined);
        clear(loginHost);
      },
    });
    loginHost.append(
      card(t("accounts.loginWithChatgpt"), [
        el("p", "muted small", t("accounts.loginWaiting")),
        el("div", "form-actions", [link, copy, cancel]),
        error,
      ]),
    );
    pollTimer = window.setInterval(() => {
      void fetchSubscriptionLoginStatus(current.loginId)
        .then(async (status) => {
          if (status.state === "pending") return;
          stopPolling();
          clear(loginHost);
          if (status.state === "success") {
            loginHost.append(el("div", "banner", badge(t("accounts.loginSuccess"), "ok")));
            await renderAccounts();
            await context.refresh();
          } else if (status.state === "failed") {
            loginHost.append(
              el("div", "banner danger", t("accounts.loginFailed", { message: status.message })),
            );
          }
        })
        .catch(() => undefined);
    }, 1500);
  };

  void fetchSubscriptionProviders()
    .then((items: SubscriptionProviderInfo[]) => {
      clear(providersHost);
      providersHost.append(
        card(t("accounts.supported"), [
          el(
            "div",
            "table-wrap",
            el("table", "data-table", [
              el("thead", undefined, el("tr", undefined, [
                el("th", undefined, t("providers.id"), { scope: "col" }),
                el("th", undefined, t("providers.protocol"), { scope: "col" }),
                el("th", undefined, t("accounts.supported"), { scope: "col" }),
              ])),
              el(
                "tbody",
                undefined,
                items.map((item) =>
                  el("tr", undefined, [
                    el("td", "mono", item.name),
                    el("td", undefined, item.auth ?? item.reason ?? ""),
                    el("td", undefined, badge(
                      item.status === "PASS" ? t("accounts.statusPass") : t("accounts.statusBlocked"),
                      item.status === "PASS" ? "ok" : "neutral",
                    )),
                  ]),
                ),
              ),
            ]),
          ),
        ]),
      );
    })
    .catch(() => undefined);
  void renderAccounts();
}
