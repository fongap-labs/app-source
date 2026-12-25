import { ApiError, fetchLogs } from "../api.js";
import { badge, button, card, chip, el, emptyState, pageHeader, statCard } from "../dom.js";
import {
  formatDuration,
  formatNumber,
  formatPercent,
  formatTimestamp,
  statusRank,
} from "../format.js";
import { errorMessageKey } from "../i18n.js";
import type { RequestLog } from "../types.js";
import type { ViewContext } from "./context.js";

export function renderObservability(container: HTMLElement, context: ViewContext): void {
  const { state, t, locale } = context;
  const view = el("div", "view");
  const refresh = button(t("observability.refresh"), { icon: "refresh" });
  refresh.addEventListener("click", () => {
    refresh.disabled = true;
    void context.refresh().finally(() => {
      if (refresh.isConnected) refresh.disabled = false;
    });
  });
  view.append(pageHeader("", t("observability.title"), t("observability.description"), [refresh]));

  const totals = state.usage.totals;
  const averageDuration = totals.requests > 0 ? totals.duration_ms / totals.requests : 0;
  const stats = el("div", "grid stats-grid");
  stats.append(
    statCard(t("stats.requests"), formatNumber(totals.requests)),
    statCard(
      t("stats.successRate"),
      formatPercent(totals.successes, totals.requests),
      `${formatNumber(totals.errors)} ${t("stats.errors")}`,
    ),
    statCard(
      t("stats.tokens"),
      formatNumber(totals.input_tokens + totals.output_tokens),
      `${t("stats.inputTokens")} ${formatNumber(totals.input_tokens)} · ${t("stats.outputTokens")} ${formatNumber(totals.output_tokens)}`,
    ),
    statCard(t("stats.avgDuration"), formatDuration(averageDuration)),
  );
  view.append(stats);

  const providerEntries = Object.entries(state.usage.providers).sort(([left], [right]) => left.localeCompare(right));
  const providerBody = el("div", "table-wrap");
  if (providerEntries.length === 0) {
    providerBody.append(emptyState(t("observability.providerUsageEmpty")));
  } else {
    const table = el("table", "data-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const label of [t("logs.provider"), t("stats.requests"), t("stats.successRate"), t("stats.inputTokens"), t("stats.outputTokens"), t("stats.avgDuration")]) {
      headRow.append(el("th", undefined, label, { scope: "col" }));
    }
    head.append(headRow);
    const body = el("tbody");
    for (const [provider, usage] of providerEntries) {
      const row = el("tr");
      row.append(el("td", "mono", provider));
      row.append(el("td", "mono", formatNumber(usage.requests)));
      row.append(el("td", "mono", formatPercent(usage.successes, usage.requests)));
      row.append(el("td", "mono", formatNumber(usage.input_tokens)));
      row.append(el("td", "mono", formatNumber(usage.output_tokens)));
      row.append(el("td", "mono", formatDuration(usage.requests > 0 ? usage.duration_ms / usage.requests : 0)));
      body.append(row);
    }
    table.append(head, body);
    providerBody.append(table);
  }
  const providerUsageCard = card(t("observability.providerUsageTitle"), [providerBody], "table-card");
  const sparkContainer = el("div", "spark-container", emptyState(t("observability.latencyEmpty")));
  const sparkCard = card(t("observability.latencyTitle"), [sparkContainer]);
  view.append(el("div", "grid wide-left", [providerUsageCard, sparkCard]));

  const logsBody = el("div", "logs-body", [el("p", "muted", t("common.loading"))]);
  const logsCard = card(
    t("observability.logsTitle"),
    [el("p", "muted small", t("observability.logsDescription")), logsBody],
    "table-card section",
  );
  view.append(logsCard);
  container.append(view);

  const loadLogs = async () => {
    logsBody.replaceChildren(el("p", "muted", t("common.loading")));
    try {
      const result = await fetchLogs(state.limits.max_logs);
      renderLogsTable(logsBody, result.logs, t, locale);
      renderSparkline(sparkContainer, result.logs, t);
    } catch (caught) {
      const code = caught instanceof ApiError ? caught.code : "requestFailed";
      if (caught instanceof ApiError && caught.status === 401) {
        await context.logout();
        return;
      }
      const retry = button(t("common.refresh"), { variant: "default" });
      retry.addEventListener("click", () => void loadLogs());
      logsBody.replaceChildren(el("p", "form-error", t(errorMessageKey(code))), el("div", "form-actions", [retry]));
    }
  };
  void loadLogs();
}

function renderSparkline(container: HTMLElement, logs: RequestLog[], t: ViewContext["t"]): void {
  const series = logs.slice(-30).map((log) => log.duration_ms);
  if (series.length < 2) {
    container.replaceChildren(emptyState(t("observability.latencyEmpty")));
    return;
  }
  const width = 300;
  const height = 56;
  const pad = 4;
  const max = Math.max(1, ...series);
  const points = series
    .map((value, index) => {
      const x = (index / (series.length - 1)) * width;
      const y = height - pad - (value / max) * (height - pad * 2);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  const namespace = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(namespace, "svg");
  svg.setAttribute("class", "spark");
  svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
  svg.setAttribute("preserveAspectRatio", "none");
  svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", t("observability.latencyHint", { count: series.length }));
  const area = document.createElementNS(namespace, "polygon");
  area.setAttribute("class", "spark-area");
  area.setAttribute("points", `0,${height} ${points} ${width},${height}`);
  const line = document.createElementNS(namespace, "polyline");
  line.setAttribute("class", "spark-line");
  line.setAttribute("points", points);
  svg.append(area, line);
  const last = series[series.length - 1] ?? 0;
  const legend = el("div", "spark-legend", [
    el("span", undefined, t("observability.latencyHint", { count: series.length })),
    el("span", "mono", t("observability.latencyInfo", { last: formatDuration(last), max: formatDuration(max) })),
  ]);
  container.replaceChildren(svg, legend);
}

function renderLogsTable(
  container: HTMLElement,
  logs: RequestLog[],
  t: ViewContext["t"],
  locale: ViewContext["locale"],
): void {
  container.replaceChildren();
  if (logs.length === 0) {
    container.append(emptyState(t("logs.empty")));
    return;
  }
  const wrap = el("div", "table-wrap");
  const table = el("table", "data-table logs-table");
  const head = el("thead");
  const headRow = el("tr");
  for (const label of [
    t("logs.time"),
    t("logs.request"),
    t("logs.provider"),
    t("logs.status"),
    t("logs.duration"),
    t("logs.tokens"),
    t("logs.stream"),
    t("logs.error"),
  ]) {
    headRow.append(el("th", undefined, label, { scope: "col" }));
  }
  head.append(headRow);
  const body = el("tbody");
  for (const log of [...logs].reverse()) {
    const row = el("tr");
    row.append(el("td", "mono nowrap", formatTimestamp(log.timestamp_ms, locale)));
    const requestCell = el("td");
    requestCell.append(el("span", "mono", log.path));
    if (log.model) requestCell.append(el("span", "muted small block", log.model));
    row.append(requestCell);
    row.append(el("td", log.provider ? "mono" : "muted", log.provider ?? "—"));
    const statusCell = el("td");
    statusCell.append(badge(String(log.status), statusRank(log.status)));
    row.append(statusCell);
    const durationCell = el("td", "mono nowrap");
    durationCell.append(formatDuration(log.duration_ms));
    if (log.ttft_ms !== null) {
      durationCell.append(el("span", "muted small block", `TTFT ${formatDuration(log.ttft_ms)}`));
    }
    row.append(durationCell);
    row.append(
      el("td", "mono nowrap", `${formatNumber(log.input_tokens)} / ${formatNumber(log.output_tokens)}`),
    );
    row.append(
      el(
        "td",
        undefined,
        log.stream ? chip(t("logs.streamed")) : el("span", "muted", t("logs.nonStream")),
      ),
    );
    row.append(
      el(
        "td",
        undefined,
        log.error_code ? el("code", "inline-code", log.error_code) : el("span", "muted", "—"),
      ),
    );
    body.append(row);
  }
  table.append(head, body);
  wrap.append(table);
  container.append(wrap);
}
