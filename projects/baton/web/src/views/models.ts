import { card, chip, el, emptyState, pageHeader } from "../dom.js";
import type { ViewContext } from "./context.js";

export function renderModels(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  view.append(pageHeader("", t("models.title"), t("models.description")));
  const tableWrap = el("div", "table-wrap");
  if (state.models.length === 0) {
    tableWrap.append(emptyState(t("models.empty")));
  } else {
    const table = el("table", "data-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const label of [t("models.id"), t("models.displayName"), t("models.aliases"), t("models.capabilities"), t("models.upstreams")]) {
      headRow.append(el("th", undefined, label, { scope: "col" }));
    }
    head.append(headRow);
    const body = el("tbody");
    for (const model of state.models) {
      const row = el("tr");
      row.append(el("td", "mono", model.id));
      row.append(el("td", undefined, model.displayName));
      const aliases = el("td");
      if (model.aliases.length === 0) aliases.append(el("span", "muted", "—"));
      else aliases.append(el("div", "chips", model.aliases.map((alias) => chip(alias))));
      row.append(aliases);
      const capabilities = el("td");
      if (model.capabilities.length === 0) capabilities.append(el("span", "muted", "—"));
      else capabilities.append(el("div", "chips", model.capabilities.map((cap) => chip(cap))));
      row.append(capabilities);
      const upstreams = el("td");
      if (model.upstreams.length === 0) upstreams.append(el("span", "muted", "—"));
      else upstreams.append(el("div", "chips", model.upstreams.map((id) => chip(id))));
      row.append(upstreams);
      body.append(row);
    }
    table.append(head, body);
    tableWrap.append(table);
  }
  view.append(card(t("models.title"), [tableWrap], "table-card"));

  const aliasEntries = Object.entries(state.aliases);
  const aliasBody = el("div", "chips");
  if (aliasEntries.length === 0) aliasBody.append(el("span", "muted", t("models.aliasMapEmpty")));
  else {
    for (const [alias, target] of aliasEntries) {
      aliasBody.append(chip(`${alias} → ${target}`));
    }
  }
  view.append(card(t("models.aliasMapTitle"), [aliasBody]));
  container.append(view);
}
