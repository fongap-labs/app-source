import { ApiError, fetchConfig, fetchProviders, previewRoute, saveConfig } from "../api.js";
import { badge, button, card, chip, clear, dl, el, errorText, pageHeader, setButtonLabel, showError } from "../dom.js";
import { formatDuration, healthRank, protocolLabel } from "../format.js";
import { errorMessageKey } from "../i18n.js";
import type { RouteDecision } from "../types.js";
import type { ViewContext } from "./context.js";

export function renderRouting(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  view.append(pageHeader("", t("routing.title"), t("routing.description")));

  const label = el("label", "field-label", t("routing.modelLabel"));
  label.htmlFor = "route-model";
  const input = el("input", "input", undefined, {
    id: "route-model",
    name: "model",
    type: "text",
    autocomplete: "off",
    required: "",
    placeholder: t("routing.modelPlaceholder"),
    maxlength: "200",
  });
  const error = errorText();
  const submit = button(t("routing.check"), { type: "submit", variant: "primary", icon: "routing" });
  const form = el("form", "form");
  form.append(label, input, el("div", "form-actions", [submit]), error);
  const result = el("div", "result", t("routing.resultEmpty"));
  result.setAttribute("aria-live", "polite");

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    showError(error, "");
    const model = input.value.trim();
    if (!model) {
      showError(error, t("routing.emptyModel"));
      return;
    }
    submit.disabled = true;
    setButtonLabel(submit, t("routing.checking"));
    try {
      const decision = await previewRoute(model);
      renderDecision(result, decision, t);
    } catch (caught) {
      const code = caught instanceof ApiError ? caught.code : "requestFailed";
      showError(error, t(errorMessageKey(code)));
    } finally {
      submit.disabled = false;
      setButtonLabel(submit, t("routing.check"));
    }
  });

  const tryCard = card(t("routing.tryTitle"), [
    el("p", "muted small", t("routing.tryDescription")),
    form,
    result,
  ]);
  const configCard = card(t("routing.configTitle"), dl([
    [t("routing.maxAttempts"), String(state.routing.max_attempts)],
    [t("routing.cooldownMs"), formatDuration(state.routing.cooldown_ms)],
    [t("routing.failureThreshold"), String(state.routing.failure_threshold)],
    [t("routing.defaultTimeout"), formatDuration(state.routing.default_timeout_ms)],
    [t("routing.requireEntitlements"), state.routing.require_entitlements ? t("common.yes") : t("common.no")],
  ]));
  const policyHost = el("div", "section");
  view.append(el("div", "grid wide-left", [tryCard, configCard]), policyHost);
  container.append(view);
  void loadPolicy(policyHost, context);
}

function loadPolicy(host: HTMLElement, context: ViewContext): void {
  const { t } = context;
  void Promise.all([fetchConfig(), fetchProviders()])
    .then(([configResponse, providers]) => {
      clear(host);
      const routing = (configResponse.config.routing ?? {}) as Record<string, unknown>;
      const modeSelect = el("select", "input", undefined, { id: "routing-mode" });
      for (const [value, key] of [
        ["prefer_membership", "routing.modePreferMembership"],
        ["prefer_api", "routing.modePreferApi"],
        ["manual", "routing.modeManual"],
      ] as const) {
        const option = el("option", undefined, t(key), { value });
        if (routing.mode === value) option.selected = true;
        modeSelect.append(option);
      }
      const manualSelect = el("select", "input", undefined, { id: "routing-manual" });
      manualSelect.append(el("option", undefined, "—", { value: "" }));
      for (const provider of providers) {
        const option = el("option", undefined, provider.displayName || provider.id, { value: provider.id });
        if (routing.manual_upstream_id === provider.id) option.selected = true;
        manualSelect.append(option);
      }
      const numberField = (id: string, label: string, value: unknown, min: number, max: number): HTMLElement => {
        const input = el("input", "input", undefined, {
          id,
          type: "number",
          min: String(min),
          max: String(max),
          value: String(typeof value === "number" ? value : ""),
        });
        const wrap = el("div", "form-field");
        const node = el("label", "field-label", label);
        node.htmlFor = id;
        wrap.append(node, input);
        return wrap;
      };
      const paid = el("input", undefined, undefined, { id: "routing-paid" });
      if (routing.allow_paid_fallback === true) paid.checked = true;
      const affinity = el("input", undefined, undefined, { id: "routing-affinity" });
      if (routing.session_affinity !== false) affinity.checked = true;
      const attempts = numberField("routing-attempts", t("routing.maxAttempts"), routing.max_attempts, 1, 10);
      const cooldown = numberField("routing-cooldown", t("routing.cooldownMs"), routing.cooldown_ms, 1000, 600000);
      const threshold = numberField("routing-threshold", t("routing.failureThreshold"), routing.failure_threshold, 1, 20);
      const ttl = numberField("routing-ttl", t("routing.affinityTtlMs"), routing.session_affinity_ttl_ms, 60000, 86400000);
      const error = errorText();
      const status = el("div", "banner");
      status.hidden = true;
      const save = button(t("routing.savePolicy"), {
        variant: "primary",
        onClick: async () => {
          showError(error, "");
          const config = structuredClone(configResponse.config);
          const target = (config.routing ?? {}) as Record<string, unknown>;
          target.mode = modeSelect.value;
          target.allow_paid_fallback = paid.checked;
          target.session_affinity = affinity.checked;
          target.session_affinity_ttl_ms = Number(ttl.querySelector("input")?.value);
          target.manual_upstream_id = manualSelect.value || null;
          target.max_attempts = Number(attempts.querySelector("input")?.value);
          target.cooldown_ms = Number(cooldown.querySelector("input")?.value);
          target.failure_threshold = Number(threshold.querySelector("input")?.value);
          config.routing = target;
          try {
            const result = await saveConfig(config, configResponse.revision);
            configResponse.revision = result.revision;
            status.hidden = false;
            clear(status);
            status.append(badge(result.restartRequired ? t("settings.savedRestart") : t("routing.policySaved"), result.restartRequired ? "warn" : "ok"));
            await context.refresh();
          } catch (failure) {
            const code = failure instanceof ApiError ? failure.code : "requestFailed";
            showError(error, t(errorMessageKey(code)));
          }
        },
      });
      const modeField = el("div", "form-field");
      const modeLabel = el("label", "field-label", t("routing.mode"));
      modeLabel.htmlFor = "routing-mode";
      modeField.append(modeLabel, modeSelect);
      const manualField = el("div", "form-field");
      const manualLabel = el("label", "field-label", t("routing.manualUpstream"));
      manualLabel.htmlFor = "routing-manual";
      manualField.append(manualLabel, manualSelect);
      host.append(card(t("routing.policyTitle"), [
        el("p", "muted small", t("routing.policyDescription")),
        el("div", "grid two", [modeField, manualField, attempts, cooldown, threshold, ttl]),
        el("div", "form-field form-checkbox", [
          paid,
          el("label", "field-label", t("routing.allowPaidFallback"), { for: "routing-paid" }),
        ]),
        el("div", "form-field form-checkbox", [
          affinity,
          el("label", "field-label", t("routing.sessionAffinity"), { for: "routing-affinity" }),
        ]),
        el("div", "form-actions", [save]),
        error,
        status,
      ]));
    })
    .catch(() => undefined);
}

function renderDecision(container: HTMLElement, decision: RouteDecision, t: ViewContext["t"]): void {
  container.replaceChildren();
  const cardNode = el("div", "result-card");
  if (decision.decision === "route") {
    cardNode.append(
      el("div", "row-head", [
        el("strong", undefined, t("routing.decisionRoute")),
        badge(decision.model, "ok"),
      ]),
      dl([
        [t("routing.model"), decision.model],
        [t("routing.primary"), decision.primary ?? t("routing.none")],
        [t("routing.fallbacks"), decision.fallbacks.length > 0 ? decision.fallbacks.join(" → ") : t("routing.none")],
      ]),
    );
    if (decision.candidates.length > 0) {
      cardNode.append(el("h3", undefined, t("routing.candidates")));
      const list = el("div", "stack");
      decision.candidates.forEach((candidate, index) => {
        const row = el("article", "candidate-row");
        row.append(
          el("div", "row-head", [
            el("span", "candidate-index", `${index + 1}`),
            el("strong", undefined, candidate.id),
            badge(t(`status.${candidate.health}`), healthRank(candidate.health)),
          ]),
          el("div", "chips", [
            chip(protocolLabel(candidate.protocol)),
            chip(`${t("providers.priority")}: ${candidate.priority}`),
            chip(`${t("providers.weight")}: ${candidate.weight}`),
            chip(`${t("providers.quota")}: ${candidate.remaining_quota === null ? t("routing.none") : String(candidate.remaining_quota)}`),
            ...(candidate.cooldown ? [chip(t("status.cooling"))] : []),
            ...(candidate.accounts > 0 ? [chip(`${t("routing.accounts")}: ${candidate.accounts}`)] : []),
          ]),
        );
        list.append(row);
      });
      cardNode.append(list);
    }
  } else {
    const reason = decision.reason ? t(`routing.reason.${decision.reason}`) : decision.error_code ?? t("common.error");
    cardNode.append(
      el("div", "row-head", [
        el("strong", undefined, t("routing.decisionDeny")),
        badge(decision.model, "danger"),
      ]),
      el("p", undefined, reason),
    );
  }
  container.append(cardNode);
}
