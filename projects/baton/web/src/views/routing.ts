import { ApiError, previewRoute } from "../api.js";
import { badge, button, card, chip, dl, el, errorText, pageHeader, setButtonLabel, showError } from "../dom.js";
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
  view.append(el("div", "grid wide-left", [tryCard, configCard]));
  container.append(view);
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
