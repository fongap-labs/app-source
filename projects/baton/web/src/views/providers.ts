import {
  ApiError,
  createProvider,
  deleteProvider,
  deleteProviderKey,
  duplicateProvider,
  fetchPresets,
  fetchProviders,
  testProvider,
  testProviderDraft,
  updateProvider,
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
import { formatDuration, formatNumber, formatRate, healthRank, protocolLabel } from "../format.js";
import { errorMessageKey } from "../i18n.js";
import type { ConnectionTestResult, PresetProvider, ProviderInfo } from "../types.js";
import type { ViewContext } from "./context.js";

function field(id: string, label: string, input: HTMLElement): HTMLElement {
  const wrap = el("div", "form-field");
  const node = el("label", "field-label", label);
  node.htmlFor = id;
  wrap.append(node, input);
  return wrap;
}

function textInput(id: string, value = "", type = "text"): HTMLInputElement {
  return el("input", "input", undefined, { id, type, value });
}

function numberInput(id: string, value: number, min: number, max: number): HTMLInputElement {
  return el("input", "input", undefined, {
    id,
    type: "number",
    min: String(min),
    max: String(max),
    value: String(value),
  });
}

function checkbox(id: string, checked: boolean): HTMLInputElement {
  const node = el("input", undefined, undefined, { id, type: "checkbox" });
  if (checked) node.checked = true;
  return node;
}

function selectInput(id: string, options: Array<[string, string]>, selected: string): HTMLSelectElement {
  const node = el("select", "input", undefined, { id });
  for (const [value, label] of options) {
    const option = el("option", undefined, label, { value });
    if (value === selected) option.selected = true;
    node.append(option);
  }
  return node;
}

function errorOf(t: Translator, failure: unknown): string {
  const code = failure instanceof ApiError ? failure.code : "requestFailed";
  return t(errorMessageKey(code));
}

export function renderProviders(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  const addButton = button(t("providers.add"), { variant: "primary" });
  view.append(pageHeader("", t("providers.title"), t("providers.description"), [addButton]));
  if (!state.configured) {
    view.append(el("div", "banner info section", t("providers.promptQuickstart")));
  }
  const formHost = el("div", "section");
  const listHost = el("div", "section");
  const testResultHost = el("div", "section");
  view.append(formHost, listHost, testResultHost);
  container.append(view);

  let presets: PresetProvider[] = [];
  let editing: string | null = null;
  let discoveredModels: string[] = [];

  const openForm = (provider?: ProviderInfo): void => {
    editing = provider?.id ?? null;
    discoveredModels = provider?.models.filter((model) => model !== "*") ?? [];
    renderForm(provider);
    formHost.scrollIntoView({ behavior: "smooth", block: "nearest" });
  };

  const renderForm = (provider?: ProviderInfo): void => {
    clear(formHost);
    const presetSelect = selectInput(
      "preset-select",
      [["", "—"]],
      "",
    );
    const nameField = textInput("prov-name", provider?.id ?? "");
    const displayField = textInput("prov-display", provider?.displayName ?? "");
    const protocolField = selectInput(
      "prov-protocol",
      [["openai", "OpenAI"], ["anthropic", "Anthropic"], ["gemini", "Gemini"]],
      provider?.protocol ?? "openai",
    );
    const baseUrlField = textInput("prov-base", provider ? "" : "");
    const apiKeyField = textInput("prov-key", "", "password");
    const keyEnvField = textInput("prov-key-env", "");
    const keyFileField = textInput("prov-key-file", "");
    const defaultModelField = textInput("prov-default-model", provider?.defaultModel ?? "");
    const priorityField = numberInput("prov-priority", provider?.priority ?? 100, 0, 10000);
    const weightField = numberInput("prov-weight", provider?.weight ?? 1, 1, 1000);
    const enabledField = checkbox("prov-enabled", provider?.enabled ?? true);
    const error = errorText();
    const resultHost = el("div", "section");
    const actions = el("div", "form-actions");

    const draft = (): Record<string, unknown> => ({
      id: nameField.value.trim(),
      displayName: displayField.value.trim() || undefined,
      protocol: protocolField.value,
      baseUrl: baseUrlField.value.trim(),
      apiKey: apiKeyField.value.trim(),
      keyEnv: keyEnvField.value.trim(),
      keyFile: keyFileField.value.trim(),
      defaultModel: defaultModelField.value.trim(),
      models: discoveredModels.length > 0 ? discoveredModels : [],
      priority: Number(priorityField.value),
      weight: Number(weightField.value),
      enabled: enabledField.checked,
    });

    const applyPreset = (preset: PresetProvider): void => {
      baseUrlField.value = preset.baseUrl;
      protocolField.value = preset.protocol;
      defaultModelField.value = preset.defaultModel ?? "";
      discoveredModels = [...preset.models];
      if (!nameField.value.trim()) nameField.value = preset.id;
      if (!displayField.value.trim()) displayField.value = preset.name;
    };

    const renderTestResult = (result: ConnectionTestResult): void => {
      clear(resultHost);
      const ok = result.status === "ok";
      const banner = el("div", `banner ${ok ? "" : "warn"}`, [
        badge(
          ok
            ? t("providers.testOk", { count: result.models.length })
            : t("providers.testError", { code: result.code }),
          ok ? "ok" : "warn",
        ),
        el("p", "muted small", result.message),
      ]);
      resultHost.append(banner);
      if (result.models.length > 0) {
        resultHost.append(
          el("div", "chips section", result.models.slice(0, 24).map((model) => chip(model))),
        );
        const applyModels = button(t("providers.applyDiscovered"), { variant: "default" });
        applyModels.addEventListener("click", () => {
          discoveredModels = result.models;
          if (!defaultModelField.value.trim() && result.models.length > 0) {
            defaultModelField.value = result.models[0] ?? "";
          }
        });
        resultHost.append(el("div", "form-actions", [applyModels]));
      }
      if (result.code === "COST_CONFIRMATION_REQUIRED") {
        resultHost.append(el("p", "muted small", t("providers.costWarning")));
        const confirm = button(t("providers.confirmProbe"), { variant: "danger" });
        confirm.addEventListener("click", () => void runTest(true));
        resultHost.append(el("div", "form-actions", [confirm]));
      }
    };

    const runTest = async (confirmCost = false): Promise<void> => {
      showError(error, "");
      try {
        const payload = draft();
        const result = editing
          ? await testProvider(editing, { probe: confirmCost, confirmCost })
          : await testProviderDraft({ ...payload, probe: confirmCost, confirmCost });
        renderTestResult(result);
      } catch (failure) {
        showError(error, errorOf(t, failure));
      }
    };

    const save = async (): Promise<void> => {
      showError(error, "");
      const payload = draft();
      try {
        const result = editing
          ? await updateProvider(editing, payload)
          : await createProvider(payload);
        if (result.restartRequired) {
          showError(error, t("settings.savedRestart"));
        }
        editing = null;
        clear(formHost);
        await loadList();
        await context.refresh();
      } catch (failure) {
        showError(error, errorOf(t, failure));
      }
    };

    const testButton = button(t("providers.test"), { variant: "default", onClick: () => void runTest(false) });
    const probeButton = button(t("providers.testProbe"), { variant: "ghost", onClick: () => void runTest(true) });
    const saveButton = button(t("providers.save"), { variant: "primary", onClick: () => void save() });
    const cancelButton = button(t("providers.cancel"), { variant: "ghost", onClick: () => clear(formHost) });
    actions.append(testButton, probeButton, saveButton, cancelButton);

    const grid = el("div", "grid two", [
      field("preset-select", t("providers.fieldPreset"), presetSelect),
      field("prov-name", t("providers.fieldName"), nameField),
      field("prov-display", t("providers.fieldDisplayName"), displayField),
      field("prov-protocol", t("providers.fieldProtocol"), protocolField),
      field("prov-base", t("providers.fieldBaseUrl"), baseUrlField),
      field("prov-key", t("providers.fieldApiKey"), apiKeyField),
      field("prov-key-env", t("providers.fieldKeyEnv"), keyEnvField),
      field("prov-key-file", t("providers.fieldKeyFile"), keyFileField),
      field("prov-default-model", t("providers.fieldDefaultModel"), defaultModelField),
      field("prov-priority", t("providers.fieldPriority"), priorityField),
      field("prov-weight", t("providers.fieldWeight"), weightField),
    ]);
    formHost.append(card(t("providers.formTitle"), [
      grid,
      el("div", "form-checks", [
        el("div", "form-field form-checkbox", [enabledField, el("label", "field-label", t("providers.fieldEnabled"))]),
      ]),
      actions,
      error,
      resultHost,
    ]));

    for (const preset of presets) {
      const option = el("option", undefined, preset.name, { value: preset.id });
      presetSelect.append(option);
    }
    presetSelect.addEventListener("change", () => {
      const preset = presets.find((item) => item.id === presetSelect.value);
      if (preset) applyPreset(preset);
    });
  };

  const loadList = async (): Promise<void> => {
    clear(listHost);
    try {
      const items = await fetchProviders();
      renderList(items);
    } catch (failure) {
      listHost.append(el("div", "banner danger", errorOf(t, failure)));
    }
  };

  const renderList = (items: ProviderInfo[]): void => {
    if (items.length === 0) {
      listHost.append(card(t("providers.listTitle"), [emptyState(t("providers.empty"))], "table-card"));
      return;
    }
    const wrap = el("div", "table-wrap");
    const table = el("table", "data-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const label of [
      t("providers.id"),
      t("providers.protocol"),
      t("providers.health"),
      `${t("providers.priority")} / ${t("providers.weight")}`,
      t("providers.models"),
      t("providers.quota"),
      t("providers.requests"),
      t("providers.timeout"),
      "",
    ]) {
      headRow.append(el("th", undefined, label, { scope: "col" }));
    }
    head.append(headRow);
    const body = el("tbody");
    for (const provider of items) {
      const row = el("tr");
      row.append(el("td", "mono", provider.displayName || provider.id));
      row.append(el("td", undefined, protocolLabel(provider.protocol)));
      const healthCell = el("td");
      healthCell.append(badge(t(`status.${provider.health}`), healthRank(provider.health)));
      if (!provider.enabled) healthCell.append(el("span", "block muted small", t("status.disabled")));
      if (provider.cooldown_ms !== null) {
        healthCell.append(el("span", "block muted small", `${t("status.cooling")}: ${formatDuration(provider.cooldown_ms)}`));
      }
      row.append(healthCell);
      row.append(el("td", "mono", `${provider.priority} / ${provider.weight}`));
      const modelsCell = el("td");
      modelsCell.append(el("div", "chips", provider.models.slice(0, 6).map((model) => chip(model))));
      row.append(modelsCell);
      row.append(
        el("td", "mono", provider.remaining_quota === null ? t("routing.none") : formatNumber(provider.remaining_quota)),
      );
      const trafficCell = el("td", "mono");
      trafficCell.append(el("span", undefined, `${formatNumber(provider.requests)} / ${formatNumber(provider.failures)}`));
      const details: string[] = [formatRate(provider.rate_limit_rps)];
      if (provider.consecutive_failures > 0) details.push(`${provider.consecutive_failures} ${t("providers.failures")}`);
      trafficCell.append(el("span", "block muted small", details.join(" · ")));
      row.append(trafficCell);
      row.append(el("td", "mono nowrap", formatDuration(provider.timeout_ms)));
      const actionsCell = el("td", "nowrap");
      const actionsRow = el("div", "form-actions");
      const keyLabel = provider.keyRef
        ? t(`providers.keyRef${provider.keyRef.charAt(0).toUpperCase()}${provider.keyRef.slice(1)}`)
        : t("providers.keyNone");
      actionsRow.append(el("span", "muted small", keyLabel));
      actionsRow.append(button(t("providers.edit"), { variant: "default", onClick: () => openForm(provider) }));
      actionsRow.append(
        button(provider.enabled ? t("providers.disable") : t("providers.enable"), {
          variant: "ghost",
          onClick: () =>
            void updateProvider(provider.id, { enabled: !provider.enabled })
              .then(() => loadList())
              .then(() => context.refresh()),
        }),
      );
      actionsRow.append(button(t("providers.test"), { variant: "ghost", onClick: () => void testSaved(provider.id) }));
      actionsRow.append(
        button(t("providers.copy"), {
          variant: "ghost",
          onClick: () =>
            void duplicateProvider(provider.id, `${provider.id}-copy`)
              .then(() => loadList())
              .then(() => context.refresh())
              .catch(() => undefined),
        }),
      );
      if (provider.hasKey) {
        actionsRow.append(
          button(t("providers.deleteKey"), {
            variant: "ghost",
            onClick: () =>
              void deleteProviderKey(provider.id)
                .then(() => loadList())
                .then(() => context.refresh()),
          }),
        );
      }
      actionsRow.append(
        button(t("providers.delete"), {
          variant: "danger",
          onClick: () =>
            void deleteProvider(provider.id)
              .then(() => loadList())
              .then(() => context.refresh()),
        }),
      );
      actionsCell.append(actionsRow);
      row.append(actionsCell);
      body.append(row);
    }
    table.append(head, body);
    wrap.append(table);
    listHost.append(card(t("providers.listTitle"), [wrap], "table-card"));
  };

  const testSaved = async (id: string): Promise<void> => {
    clear(testResultHost);
    try {
      const result = await testProvider(id);
      testResultHost.append(card(t("providers.test"), [
        badge(result.status === "ok" ? t("providers.testOk", { count: result.models.length }) : t("providers.testError", { code: result.code }), result.status === "ok" ? "ok" : "warn"),
        el("p", "muted small", result.message),
        el("div", "chips", result.models.slice(0, 20).map((model) => chip(model))),
      ]));
    } catch (failure) {
      testResultHost.append(el("div", "banner danger", errorOf(t, failure)));
    }
  };

  addButton.addEventListener("click", () => openForm());
  void fetchPresets()
    .then((items) => {
      presets = items;
    })
    .catch(() => undefined);
  void loadList();
}
