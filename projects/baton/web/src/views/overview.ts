import { badge, button, card, chip, dl, el, emptyState, pageHeader } from "../dom.js";
import { formatDuration, formatRate, formatUptime, healthRank, protocolLabel } from "../format.js";
import { createIcon } from "../icons.js";
import type { ViewContext } from "./context.js";

export function renderOverview(container: HTMLElement, context: ViewContext): void {
  const { state, t } = context;
  const view = el("div", "view");
  const manageProviders = button(t("overview.viewProviders"), {
    variant: "default",
    onClick: () => context.navigate("providers"),
  });
  view.append(pageHeader("", t("overview.title"), t("overview.description"), [manageProviders]));

  const configured = state.configured;
  const ring = el("span", `status-core-ring${configured ? "" : " warn"}`, undefined, { "aria-hidden": "true" });
  ring.append(createIcon("power"));
  const serviceCard = card(t("overview.serviceTitle"), [
    el("div", "status-core", [
      ring,
      el("div", "status-core-copy", [
        el("strong", undefined, configured ? t("topbar.serviceReady") : t("topbar.serviceUnconfigured")),
        el("span", "mono", `${state.listen.host}:${state.listen.port}`),
      ]),
    ]),
    el("p", "muted small", t("overview.serviceHint")),
    dl([
      [t("settings.version"), `v${state.version}`],
      [t("settings.uptime"), formatUptime(state.uptime_ms)],
      [t("settings.configured"), configured ? t("settings.configuredYes") : t("settings.configuredNo")],
    ]),
  ]);
  const healthy = state.upstreams.filter((upstream) => upstream.enabled && upstream.health === "healthy").length;
  const unhealthy = state.upstreams.length - healthy;
  const upstreamOverview = card(t("overview.upstreamOverviewTitle"), [
    dl([
      [t("overview.totalUpstreams"), String(state.upstreams.length)],
      [t("overview.healthyUpstreams"), String(healthy)],
      [t("overview.unhealthyUpstreams"), String(unhealthy)],
    ]),
  ]);
  view.append(el("div", "grid two", [serviceCard, upstreamOverview]));

  const tableWrap = el("div", "table-wrap");
  if (state.upstreams.length === 0) {
    tableWrap.append(emptyState(t("overview.upstreamsEmpty")));
  } else {
    const table = el("table", "data-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const label of [
      t("providers.id"),
      t("providers.protocol"),
      t("providers.health"),
      t("providers.models"),
      t("providers.priority"),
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
      if (upstream.cooldown_ms !== null) {
        healthCell.append(
          el("span", "block muted small", `${t("status.cooling")}: ${formatDuration(upstream.cooldown_ms)}`),
        );
      }
      row.append(healthCell);
      const modelsCell = el("td");
      modelsCell.append(el("div", "chips", upstream.models.map((model) => chip(model))));
      row.append(modelsCell);
      const metaCell = el("td", "mono");
      metaCell.append(el("span", undefined, `${upstream.priority} / ${upstream.weight}`));
      const extra: string[] = [];
      if (upstream.rate_limit_rps !== null) extra.push(formatRate(upstream.rate_limit_rps));
      if (!upstream.enabled) extra.push(t("status.disabled"));
      if (extra.length > 0) metaCell.append(el("span", "block muted small", extra.join(" · ")));
      row.append(metaCell);
      body.append(row);
    }
    table.append(head, body);
    tableWrap.append(table);
  }
  view.append(card(t("overview.upstreamsTitle"), [tableWrap], "table-card"));

  if (state.privacy.warning) {
    view.append(el("div", "banner warn", `${t("privacy.warningTitle")}: ${state.privacy.warning}`));
  }
  container.append(view);
}
