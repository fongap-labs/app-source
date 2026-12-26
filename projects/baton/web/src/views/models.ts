import {
  ApiError,
  createModel,
  deleteModel,
  discoverModels,
  fetchModels,
  fetchProviders,
  testModel,
  updateModel,
} from "../api.js";
import {
  badge,
  button,
  card,
  chip,
  clear,
  el,
  emptyState,
  errorText,
  pageHeader,
  showError,
} from "../dom.js";
import type { Translator } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { ModelInfo, ModelsResponse, ProviderInfo } from "../types.js";
import type { ViewContext } from "./context.js";

function errorOf(t: Translator, failure: unknown): string {
  const code = failure instanceof ApiError ? failure.code : "requestFailed";
  return t(errorMessageKey(code));
}

export function renderModels(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  const addButton = button(t("models.add"), { variant: "primary" });
  const discoverButton = button(t("models.discover"), { variant: "default" });
  view.append(pageHeader("", t("models.title"), t("models.description"), [addButton, discoverButton]));
  const formHost = el("div", "section");
  const listHost = el("div", "section");
  const resultHost = el("div", "section");
  view.append(formHost, listHost, resultHost);
  container.append(view);

  let providers: ProviderInfo[] = [];
  let search = "";
  const searchInput = el("input", "input", undefined, {
    id: "model-search",
    type: "search",
    placeholder: t("models.search"),
    "aria-label": t("models.search"),
  });

  const load = async (): Promise<void> => {
    try {
      providers = await fetchProviders();
    } catch {}
    await renderList();
  };

  const renderList = async (): Promise<void> => {
    clear(listHost);
    let data: ModelsResponse;
    try {
      data = await fetchModels();
    } catch (failure) {
      listHost.append(el("div", "banner danger", errorOf(t, failure)));
      return;
    }
    const models = data.models.filter((model) =>
      `${model.id} ${model.displayName} ${model.aliases.join(" ")}`
        .toLowerCase()
        .includes(search.toLowerCase()),
    );
    const tableWrap = el("div", "table-wrap");
    if (models.length === 0) {
      tableWrap.append(emptyState(t("models.empty")));
    } else {
      const table = el("table", "data-table");
      const head = el("thead");
      const headRow = el("tr");
      for (const label of [
        t("models.id"),
        t("models.displayName"),
        t("models.aliases"),
        t("models.capabilities"),
        t("models.upstreams"),
        t("models.status"),
        "",
      ]) {
        headRow.append(el("th", undefined, label, { scope: "col" }));
      }
      head.append(headRow);
      const body = el("tbody");
      for (const model of models) {
        body.append(renderModelRow(model, data.defaultModel));
      }
      table.append(head, body);
      tableWrap.append(table);
    }
    listHost.append(
      card(t("models.title"), [el("div", "form-actions", [searchInput]), tableWrap], "table-card"),
      card(t("models.aliasMapTitle"), [
        el("div", "chips", Object.entries(data.aliases).map(([alias, target]) => chip(`${alias} → ${target}`))),
      ]),
    );
  };

  const renderModelRow = (model: ModelInfo, defaultModel: string | null): HTMLElement => {
    const row = el("tr");
    row.append(el("td", "mono", model.id));
    row.append(el("td", undefined, model.displayName));
    row.append(
      el("td", undefined, model.aliases.length === 0 ? el("span", "muted", "—") : el("div", "chips", model.aliases.map((alias) => chip(alias)))),
    );
    row.append(
      el("td", undefined, model.capabilities.length === 0 ? el("span", "muted", "—") : el("div", "chips", model.capabilities.map((cap) => chip(cap)))),
    );
    const upstreams = model.sourceUpstreams ?? model.upstreams;
    row.append(
      el("td", undefined, upstreams.length === 0 ? el("span", "muted", "—") : el("div", "chips", upstreams.map((id) => chip(id)))),
    );
    const statusCell = el("td");
    statusCell.append(badge(model.enabled === false ? t("status.disabled") : t("status.enabled"), model.enabled === false ? "neutral" : "ok"));
    if (defaultModel === model.id || model.isDefault) {
      statusCell.append(el("span", "block muted small", t("models.default")));
    }
    row.append(statusCell);
    const actions = el("td", "nowrap");
    const actionRow = el("div", "form-actions", [
      button(model.enabled === false ? t("models.enable") : t("models.disable"), {
        variant: "ghost",
        onClick: () =>
          void updateModel(model.id, { id: model.id, enabled: model.enabled === false })
            .then(() => renderList())
            .then(() => context.refresh()),
      }),
      button(t("models.setDefault"), {
        variant: "ghost",
        onClick: () =>
          void updateModel(model.id, { id: model.id, default: true })
            .then(() => renderList())
            .then(() => context.refresh()),
      }),
      button(t("models.test"), {
        variant: "ghost",
        onClick: () => void runTest(model.id),
      }),
    ]);
    if (state.models.some((entry) => entry.id === model.id)) {
      actionRow.append(
        button(t("providers.delete"), {
          variant: "danger",
          onClick: () =>
            void deleteModel(model.id)
              .then(() => renderList())
              .then(() => context.refresh()),
        }),
      );
    }
    actions.append(actionRow);
    row.append(actions);
    return row;
  };

  const runTest = async (id: string): Promise<void> => {
    clear(resultHost);
    try {
      const result = await testModel(id, { probe: false });
      resultHost.append(
        card(t("models.test"), [
          badge(result.status === "ok" ? t("providers.testOk", { count: result.models.length }) : t("providers.testError", { code: result.code }), result.status === "ok" ? "ok" : "warn"),
          el("p", "muted small", result.message),
        ]),
      );
    } catch (failure) {
      resultHost.append(el("div", "banner danger", errorOf(t, failure)));
    }
  };

  const renderAddForm = (): void => {
    clear(formHost);
    const idInput = el("input", "input", undefined, { id: "model-id", type: "text" });
    const displayInput = el("input", "input", undefined, { id: "model-display", type: "text" });
    const aliasesInput = el("input", "input", undefined, { id: "model-aliases", type: "text" });
    const error = errorText();
    const save = button(t("models.save"), {
      variant: "primary",
      onClick: async () => {
        showError(error, "");
        try {
          await createModel({
            id: idInput.value.trim(),
            displayName: displayInput.value.trim(),
            aliases: aliasesInput.value
              .split(",")
              .map((entry) => entry.trim())
              .filter(Boolean),
          });
          clear(formHost);
          await load();
          await context.refresh();
        } catch (failure) {
          showError(error, errorOf(t, failure));
        }
      },
    });
    formHost.append(
      card(t("models.formTitle"), [
        el("div", "grid three", [
          el("div", "form-field", [el("label", "field-label", t("models.fieldModelId")), idInput]),
          el("div", "form-field", [el("label", "field-label", t("models.fieldDisplayName")), displayInput]),
          el("div", "form-field", [el("label", "field-label", t("models.fieldAliases")), aliasesInput]),
        ]),
        el("div", "form-actions", [save, button(t("providers.cancel"), { variant: "ghost", onClick: () => clear(formHost) })]),
        error,
      ]),
    );
  };

  const renderDiscoverForm = (): void => {
    clear(formHost);
    const select = el("select", "input", undefined, { id: "discover-upstream" });
    for (const provider of providers) {
      select.append(el("option", undefined, provider.displayName || provider.id, { value: provider.id }));
    }
    const error = errorText();
    const apply = button(t("models.applyDiscovered"), {
      variant: "primary",
      onClick: async () => {
        showError(error, "");
        try {
          const result = await discoverModels(select.value, true);
          const count = Array.isArray(result.discovered) ? result.discovered.length : 0;
          clear(formHost);
          resultHost.append(el("div", "banner", badge(t("models.discoveredCount", { count }), "ok")));
          await load();
          await context.refresh();
        } catch (failure) {
          showError(error, errorOf(t, failure));
        }
      },
    });
    formHost.append(
      card(t("models.discover"), [
        el("div", "form-field", [el("label", "field-label", t("models.upstreamSelect")), select]),
        el("div", "form-actions", [apply, button(t("providers.cancel"), { variant: "ghost", onClick: () => clear(formHost) })]),
        error,
      ]),
    );
  };

  searchInput.addEventListener("input", () => {
    search = searchInput.value;
    void renderList();
  });
  addButton.addEventListener("click", renderAddForm);
  discoverButton.addEventListener("click", renderDiscoverForm);
  void load();
}
