import { badge, card, chip, el, emptyState, pageHeader } from "../dom.js";
import { formatDuration, formatNumber, formatRate, healthRank, protocolLabel } from "../format.js";
import type { ViewContext } from "./context.js";

export function renderProviders(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  view.append(pageHeader("", t("providers.title"), t("providers.description")));
  if (state.upstreams.length === 0) {
    view.append(card(t("providers.listTitle"), [emptyState(t("providers.empty"))], "table-card"));
    container.append(view);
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
  ]) {
    headRow.append(el("th", undefined, label, { scope: "col" }));
  }
  head.append(headRow);
  const body = el("tbody");
  for (const upstream of state.upstreams) {
    const row = el("tr");
    row.append(el("td", "mono", upstream.id));
    row.append(el("td", undefined, protocolLabel(upstream.protocol)));
    const healthCell = el("td");
    healthCell.append(badge(t(`status.${upstream.health}`), healthRank(upstream.health)));
    if (!upstream.enabled) healthCell.append(el("span", "block muted small", t("status.disabled")));
    if (upstream.cooldown_ms !== null) {
      healthCell.append(el("span", "block muted small", `${t("status.cooling")}: ${formatDuration(upstream.cooldown_ms)}`));
    }
    row.append(healthCell);
    row.append(el("td", "mono", `${upstream.priority} / ${upstream.weight}`));
    const modelsCell = el("td");
    modelsCell.append(el("div", "chips", upstream.models.map((model) => chip(model))));
    row.append(modelsCell);
    row.append(
      el(
        "td",
        "mono",
        upstream.remaining_quota === null ? t("routing.none") : formatNumber(upstream.remaining_quota),
      ),
    );
    const trafficCell = el("td", "mono");
    trafficCell.append(
      el("span", undefined, `${formatNumber(upstream.requests)} / ${formatNumber(upstream.failures)}`),
    );
    const details: string[] = [formatRate(upstream.rate_limit_rps)];
    if (upstream.consecutive_failures > 0) {
      details.push(`${upstream.consecutive_failures} ${t("providers.failures")}`);
    }
    if (details.length > 0) trafficCell.append(el("span", "block muted small", details.join(" · ")));
    row.append(trafficCell);
    row.append(el("td", "mono nowrap", formatDuration(upstream.timeout_ms)));
    body.append(row);
  }
  table.append(head, body);
  wrap.append(table);
  view.append(card(t("providers.listTitle"), [wrap], "table-card"));
  container.append(view);
}
