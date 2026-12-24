import { ApiError, generateAgentConfig } from "../api.js";
import { button, card, chip, copyButton, dl, el, errorText, pageHeader, setButtonLabel, showError, type Child } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { AgentConfigResult } from "../types.js";
import type { ViewContext } from "./context.js";

const ENDPOINTS = [
  "POST /v1/chat/completions",
  "POST /v1/messages",
  "POST /v1beta/models/{model}:generateContent",
  "POST /v1beta/models/{model}:streamGenerateContent?alt=sse",
  "GET /v1/models",
  "GET /v1beta/models",
];

export function renderAccess(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  view.append(pageHeader("", t("access.title"), t("access.description")));

  const gatewayCard = card(t("access.gatewayTitle"), [
    el("div", "endpoint-row", [
      el("code", "endpoint", state.gatewayUrl),
      copyButton(t("common.copy"), () => state.gatewayUrl, {
        copied: t("common.copied"),
        failed: t("common.copyFailed"),
      }),
    ]),
    el("p", "muted small", t("access.gatewayHint")),
  ]);
  const endpointList = el("ul", "endpoint-list");
  for (const endpoint of ENDPOINTS) {
    const [method = "", path = ""] = endpoint.split(" ");
    const row = el("li");
    row.append(el("span", "method-tag", method), el("code", "mono", path));
    endpointList.append(row);
  }
  const endpointsCard = card(t("access.endpointsTitle"), [
    el("p", "muted small", t("access.endpointsDescription")),
    endpointList,
  ]);
  view.append(gatewayCard);

  const entitlements = state.entitlements;
  const entitlementBody: Child[] = entitlements.configured
    ? [
        dl([
          [t("access.member"), `${entitlements.member?.status ?? t("common.unknown")} · ${entitlements.member?.planId ?? "—"}`],
          [t("access.plan"), entitlements.member?.planId ?? "—"],
          [
            t("access.capabilities"),
            entitlements.capabilities.length > 0
              ? el("div", "chips", entitlements.capabilities.map((capability) => chip(capability)))
              : t("routing.none"),
          ],
        ]),
      ]
    : [el("p", "muted", t("access.entitlementsNone"))];
  const entitlementsCard = card(t("access.entitlementsTitle"), [
    el("p", "muted small", t("access.entitlementsDescription")),
    ...entitlementBody,
  ]);
  view.append(el("div", "grid two", [endpointsCard, entitlementsCard]));
  view.append(el("section", "section", [renderAgentCard(t)]));
  container.append(view);
}

function renderAgentCard(t: ViewContext["t"]): HTMLElement {
  const select = el("select", "input", undefined, { id: "agent-protocol" });
  select.append(
    el("option", undefined, t("providers.protocolOpenai"), { value: "openai" }),
    el("option", undefined, t("providers.protocolAnthropic"), { value: "anthropic" }),
    el("option", undefined, t("providers.protocolGemini"), { value: "gemini" }),
  );
  const label = el("label", "field-label", t("providers.protocolLabel"));
  label.htmlFor = "agent-protocol";
  const submit = button(t("providers.generate"), { type: "submit", variant: "primary" });
  const error = errorText();
  const output = el("pre", "code-block", t("providers.envEmpty"), {
    id: "agent-output",
    "data-empty": "true",
    "aria-live": "polite",
  });
  let current: AgentConfigResult | null = null;
  const copy = copyButton(
    t("common.copy"),
    () => (current ? Object.entries(current.env).map(([key, value]) => `${key}=${value}`).join("\n") : ""),
    { copied: t("common.copied"), failed: t("common.copyFailed") },
  );
  copy.disabled = true;
  const form = el("form", "form");
  form.append(label, select, el("div", "form-actions", [submit]), error);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    showError(error, "");
    submit.disabled = true;
    const original = t("providers.generate");
    setButtonLabel(submit, t("providers.generating"));
    try {
      const result = await generateAgentConfig(select.value);
      current = result;
      output.textContent = Object.entries(result.env)
        .map(([key, value]) => `${key}=${value}`)
        .join("\n");
      output.dataset.empty = "false";
      copy.disabled = false;
    } catch (caught) {
      const code = caught instanceof ApiError ? caught.code : "requestFailed";
      showError(error, t(errorMessageKey(code)));
    } finally {
      submit.disabled = false;
      setButtonLabel(submit, original);
    }
  });
  return card(t("access.agentTitle"), [
    el("p", "muted small", t("access.agentDescription")),
    el("div", "split", [
      form,
      el("div", "agent-result", [
        el("div", "row-head", [el("h3", undefined, t("providers.envTitle")), copy]),
        output,
      ]),
    ]),
    el("p", "muted small", t("providers.agentNote")),
  ]);
}
