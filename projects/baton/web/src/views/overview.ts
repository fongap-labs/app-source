import { fetchUsage } from "../api.js";
import { badge, button, card, chip, clear, dl, el, emptyState, pageHeader, statCard } from "../dom.js";
import { formatDuration, formatNumber, formatPercent, formatRate, formatUptime, healthRank, protocolLabel } from "../format.js";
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

  const availableModels = state.models.filter((model) => model.enabled !== false && !model.target).length;
  const availableAccounts = state.upstreams.filter((upstream) => upstream.enabled && upstream.health === "healthy").length;
  const totals = state.usage.totals;
  const avgDuration = totals.requests > 0 ? totals.duration_ms / totals.requests : 0;
  const stats = el("div", "grid stats-grid section", [
    statCard(t("overview.availableAccounts"), String(availableAccounts)),
    statCard(t("overview.availableModels"), String(availableModels)),
    statCard(t("stats.requests"), formatNumber(totals.requests)),
    statCard(t("stats.tokens"), formatNumber(totals.input_tokens + totals.output_tokens)),
    statCard(t("stats.successRate"), formatPercent(totals.successes, totals.requests)),
    statCard(t("stats.avgDuration"), formatDuration(avgDuration)),
    statCard(t("overview.quota"), t("accounts.quotaUnavailable")),
  ]);
  view.append(stats);

  if (!configured) {
    view.append(
      el("div", "form-actions section", [
        button(t("overview.addMember"), { variant: "primary", onClick: () => context.navigate("accounts") }),
        button(t("overview.addCustomApi"), { variant: "default", onClick: () => context.navigate("providers") }),
      ]),
    );
  }

  const trendHost = el("div", "section");
  view.append(trendHost);
  void fetchUsage("today", "provider")
    .then((usage) => {
      clear(trendHost);
      const buckets = usage.series;
      const max = Math.max(1, ...buckets.map((entry) => entry.requests));
      const bars = el("div", "trend-bars", undefined, { "aria-label": t("overview.todayTrend") });
      for (const bucket of buckets) {
        const height = Math.max(4, Math.round((bucket.requests / max) * 100));
        const bar = el("div", "trend-bar", undefined, {
          title: `${bucket.bucket}: ${bucket.requests} requests`,
          style: `height: ${height}%; background: var(--baton-brand-primary);`,
        });
        bars.append(bar);
      }
      trendHost.append(card(t("overview.todayTrend"), [
        usage.series.length > 0 ? bars : emptyState(t("common.empty")),
        el("p", "muted small", `${t("observability.realData")} · ${t("stats.requests")}: ${formatNumber(usage.totals.requests)}`),
      ]));
    })
    .catch(() => undefined);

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
