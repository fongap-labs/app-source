import {
  ApiError,
  applyWiring,
  fetchWiringConfig,
  fetchWiringDetection,
  restoreWiring,
  verifyWiring,
} from "../api.js";
import {
  badge,
  button,
  card,
  clear,
  copyButton,
  el,
  errorText,
  pageHeader,
  showError,
} from "../dom.js";
import type { Translator } from "../dom.js";
import { errorMessageKey } from "../i18n.js";
import type { WiringConfig, WiringDetection } from "../types.js";
import type { ViewContext } from "./context.js";

const ENDPOINTS = [
  "POST /v1/chat/completions",
  "POST /v1/responses",
  "POST /v1/messages",
  "POST /v1beta/models/{model}:generateContent",
  "GET /v1/models",
  "GET /v1beta/models",
];

const CLIENTS = ["delta", "dsh", "opencode", "codex", "claude-code", "gemini-cli"];

function errorOf(t: Translator, failure: unknown): string {
  const code = failure instanceof ApiError ? failure.code : "requestFailed";
  return t(errorMessageKey(code));
}

function downloadSnippet(config: WiringConfig): void {
  const file = config.configFiles[0];
  if (!file) return;
  const content = typeof file.content === "string" ? file.content : JSON.stringify(file.content, null, 2);
  const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const link = el("a", undefined, undefined, { href: url, download: `${config.client}.baton.conf` });
  link.click();
  URL.revokeObjectURL(url);
}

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
    endpointList.append(el("li", undefined, [el("span", "method-tag", method), el("code", "mono", path)]));
  }
  view.append(gatewayCard, card(t("access.endpointsTitle"), [
    el("p", "muted small", t("access.endpointsDescription")),
    endpointList,
  ]));

  const centerHost = el("div", "section");
  view.append(centerHost);
  container.append(view);

  let detection: WiringDetection | null = null;
  let current: WiringConfig | null = null;

  const renderCenter = (): void => {
    clear(centerHost);
    const select = el("select", "input", undefined, { id: "wiring-client" });
    for (const id of CLIENTS) {
      select.append(el("option", undefined, id, { value: id }));
    }
    const detectedLabel = el("span", "muted small");
    const statusHost = el("div", "banner");
    statusHost.hidden = true;
    const output = el("pre", "code-block", "", { "aria-live": "polite" });
    const error = errorText();
    const generateButton = button(t("wiring.generate"), { variant: "primary" });
    const verifyButton = button(t("wiring.verify"), { variant: "default" });
    const applyButton = button(t("wiring.apply"), { variant: "default" });
    const restoreButton = button(t("wiring.restore"), { variant: "ghost" });
    const downloadButton = button(t("wiring.download"), { variant: "ghost" });
    const actions = el("div", "form-actions", [
      generateButton,
      verifyButton,
      applyButton,
      restoreButton,
      downloadButton,
    ]);
    const updateDetection = (): void => {
      const id = select.value;
      const entry = detection?.clients.find((item) => item.id === id);
      clear(detectedLabel);
      detectedLabel.append(badge(
        entry?.detected ? t("wiring.detected") : t("wiring.notDetected"),
        entry?.detected ? "ok" : "neutral",
      ));
      if (entry?.configPath) detectedLabel.append(el("span", "block muted small", entry.configPath));
    };
    const showStatus = (message: string, ok: boolean): void => {
      statusHost.hidden = false;
      clear(statusHost);
      statusHost.append(badge(message, ok ? "ok" : "warn"));
    };
    const generate = async (): Promise<void> => {
      showError(error, "");
      try {
        current = await fetchWiringConfig(select.value);
        const envText = Object.entries(current.env)
          .map(([key, value]) => `${key}=${value}`)
          .join("\n");
        output.textContent = envText;
      } catch (failure) {
        showError(error, errorOf(t, failure));
      }
    };
    select.addEventListener("change", updateDetection);
    generateButton.addEventListener("click", () => void generate());
    verifyButton.addEventListener("click", async () => {
      showError(error, "");
      try {
        const result = await verifyWiring(select.value);
        showStatus(
          result.verified ? t("wiring.verified") : `${t("wiring.verifyFailed")}: ${result.code ?? ""}`,
          result.verified,
        );
      } catch (failure) {
        showError(error, errorOf(t, failure));
      }
    });
    applyButton.addEventListener("click", async () => {
      showError(error, "");
      try {
        const result = await applyWiring(select.value);
        showStatus(t("wiring.applied"), true);
        output.textContent = result.preview;
        await context.refresh();
      } catch (failure) {
        showError(error, errorOf(t, failure));
      }
    });
    restoreButton.addEventListener("click", async () => {
      showError(error, "");
      try {
        await restoreWiring(select.value);
        showStatus(t("wiring.restored"), true);
      } catch (failure) {
        showError(error, errorOf(t, failure));
      }
    });
    downloadButton.addEventListener("click", () => {
      if (current) downloadSnippet(current);
    });

    centerHost.append(
      card(t("wiring.center"), [
        el("p", "muted small", t("wiring.centerDescription")),
        el("div", "form-field", [el("label", "field-label", t("wiring.client")), select]),
        detectedLabel,
        actions,
        error,
        statusHost,
        output,
      ]),
    );
    if (detection?.delivery === "docker") {
      centerHost.append(el("div", "banner info section", t("wiring.dockerHint")));
    }
    updateDetection();
    void generate();
  };

  void fetchWiringDetection()
    .then((result) => {
      detection = result;
      renderCenter();
    })
    .catch(() => renderCenter());
}
