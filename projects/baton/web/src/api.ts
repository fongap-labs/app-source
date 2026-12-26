import type {
  AgentConfigResult,
  AppState,
  WiringApplyResult,
  WiringConfig,
  WiringDetection,
  ConfigResponse,
  ConfigSaveResult,
  ConfigStatus,
  ConfigValidationResult,
  ConnectionTestResult,
  DiagnosticsResponse,
  UsageResponse,
  LogsResponse,
  MaskPreviewResult,
  ModelsResponse,
  PresetProvider,
  ProviderInfo,
  RouteDecision,
  SubscriptionInfo,
  SubscriptionLoginStart,
  SubscriptionLoginStatus,
  SubscriptionProviderInfo,
} from "./types.js";

export class ApiError extends Error {
  readonly code: string;
  readonly status: number;

  constructor(code: string, status: number) {
    super(code);
    this.name = "ApiError";
    this.code = code;
    this.status = status;
  }
}

let clientToken: string | null = null;

export function setClientToken(token: string | null): void {
  clientToken = token;
}

interface ApiOptions {
  method?: string;
  body?: unknown;
}

export async function apiRequest<T>(path: string, options: ApiOptions = {}): Promise<T> {
  const method = options.method ?? "GET";
  const headers: Record<string, string> = { Accept: "application/json" };
  if (clientToken) headers["X-Baton-Client"] = clientToken;
  if (options.body !== undefined) headers["Content-Type"] = "application/json";
  if (method !== "GET" && method !== "HEAD") headers["X-Baton-CSRF"] = "1";
  const response = await fetch(path, {
    method,
    headers,
    credentials: "same-origin",
    ...(options.body === undefined ? {} : { body: JSON.stringify(options.body) }),
  });
  let payload: unknown = null;
  try {
    payload = await response.json();
  } catch {}
  if (!response.ok) {
    const code = extractCode(payload) ?? `HTTP_${response.status}`;
    throw new ApiError(code, response.status);
  }
  return payload as T;
}

function extractCode(payload: unknown): string | null {
  if (payload === null || typeof payload !== "object") return null;
  const record = payload as Record<string, unknown>;
  if (typeof record.code === "string") return record.code;
  const error = record.error;
  if (error !== null && typeof error === "object") {
    const nested = error as Record<string, unknown>;
    if (typeof nested.code === "string") return nested.code;
  }
  return null;
}

export async function fetchSessionStatus(): Promise<{ authenticated: boolean }> {
  return apiRequest<{ authenticated: boolean }>("/api/session");
}

export async function login(token: string): Promise<void> {
  await apiRequest<{ authenticated: boolean }>("/api/session", { method: "POST", body: { token } });
}

export async function logout(): Promise<void> {
  await apiRequest<void>("/api/session", { method: "DELETE" });
}

export async function fetchState(): Promise<AppState> {
  return apiRequest<AppState>("/api/state");
}

export async function fetchLogs(limit = 100): Promise<LogsResponse> {
  return apiRequest<LogsResponse>(`/api/logs?limit=${encodeURIComponent(String(limit))}`);
}

export async function previewRoute(model: string): Promise<RouteDecision> {
  return apiRequest<RouteDecision>("/api/route-preview", { method: "POST", body: { model } });
}

export async function previewMask(text: string): Promise<MaskPreviewResult> {
  return apiRequest<MaskPreviewResult>("/api/mask-preview", { method: "POST", body: { text } });
}

export async function generateAgentConfig(protocol: string): Promise<AgentConfigResult> {
  return apiRequest<AgentConfigResult>("/api/agent-config", { method: "POST", body: { protocol } });
}

export async function fetchConfig(): Promise<ConfigResponse> {
  return apiRequest<ConfigResponse>("/api/config");
}

export async function fetchConfigStatus(): Promise<ConfigStatus> {
  return apiRequest<ConfigStatus>("/api/config/status");
}

export async function validateConfig(config: unknown): Promise<ConfigValidationResult> {
  return apiRequest<ConfigValidationResult>("/api/config/validate", {
    method: "POST",
    body: config,
  });
}

export async function saveConfig(
  config: unknown,
  baseRevision?: number,
): Promise<ConfigSaveResult> {
  const body = baseRevision === undefined ? config : { ...(config as object), baseRevision };
  return apiRequest<ConfigSaveResult>("/api/config", { method: "PUT", body });
}

export async function restoreConfig(): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>("/api/config/restore", { method: "POST" });
}

export async function restartGateway(): Promise<void> {
  await apiRequest<Record<string, never>>("/api/restart", { method: "POST" });
}

export async function fetchPresets(): Promise<PresetProvider[]> {
  return (await apiRequest<{ presets: PresetProvider[] }>("/api/presets")).presets;
}

export async function fetchProviders(): Promise<ProviderInfo[]> {
  return (await apiRequest<{ providers: ProviderInfo[] }>("/api/providers")).providers;
}

export async function createProvider(payload: Record<string, unknown>): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>("/api/providers", { method: "POST", body: payload });
}

export async function updateProvider(
  id: string,
  payload: Record<string, unknown>,
): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>(`/api/providers/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteProvider(id: string): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>(`/api/providers/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function deleteProviderKey(id: string): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>(`/api/providers/${encodeURIComponent(id)}/key`, {
    method: "DELETE",
  });
}

export async function duplicateProvider(
  id: string,
  newId: string,
): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>(`/api/providers/${encodeURIComponent(id)}/duplicate`, {
    method: "POST",
    body: { id: newId },
  });
}

export async function testProviderDraft(
  payload: Record<string, unknown>,
): Promise<ConnectionTestResult> {
  return apiRequest<ConnectionTestResult>("/api/providers/test", { method: "POST", body: payload });
}

export async function testProvider(
  id: string,
  payload: Record<string, unknown> = {},
): Promise<ConnectionTestResult> {
  return apiRequest<ConnectionTestResult>(`/api/providers/${encodeURIComponent(id)}/test`, {
    method: "POST",
    body: payload,
  });
}

export async function fetchSubscriptionProviders(): Promise<SubscriptionProviderInfo[]> {
  return (await apiRequest<{ providers: SubscriptionProviderInfo[] }>("/api/subscriptions/providers"))
    .providers;
}

export async function startSubscriptionLogin(provider: string): Promise<SubscriptionLoginStart> {
  return apiRequest<SubscriptionLoginStart>("/api/subscriptions/login/start", {
    method: "POST",
    body: { provider },
  });
}

export async function fetchSubscriptionLoginStatus(
  loginId: string,
): Promise<SubscriptionLoginStatus> {
  return apiRequest<SubscriptionLoginStatus>(
    `/api/subscriptions/login/status?loginId=${encodeURIComponent(loginId)}`,
  );
}

export async function cancelSubscriptionLogin(loginId: string): Promise<void> {
  await apiRequest<{ cancelled: boolean }>("/api/subscriptions/login/cancel", {
    method: "POST",
    body: { loginId },
  });
}

export async function fetchSubscriptions(): Promise<SubscriptionInfo[]> {
  return (await apiRequest<{ subscriptions: SubscriptionInfo[] }>("/api/subscriptions"))
    .subscriptions;
}

export async function fetchModels(): Promise<ModelsResponse> {
  return apiRequest<ModelsResponse>("/api/models");
}

export async function createModel(payload: Record<string, unknown>): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>("/api/models", { method: "POST", body: payload });
}

export async function updateModel(
  id: string,
  payload: Record<string, unknown>,
): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>(`/api/models/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteModel(id: string): Promise<ConfigSaveResult> {
  return apiRequest<ConfigSaveResult>(`/api/models/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function discoverModels(
  upstreamId: string,
  apply: boolean,
): Promise<Record<string, unknown>> {
  return apiRequest<Record<string, unknown>>("/api/models/discover", {
    method: "POST",
    body: { upstreamId, apply },
  });
}

export async function testModel(
  id: string,
  payload: Record<string, unknown> = {},
): Promise<ConnectionTestResult> {
  return apiRequest<ConnectionTestResult>(`/api/models/${encodeURIComponent(id)}/test`, {
    method: "POST",
    body: payload,
  });
}

export async function fetchUsage(
  period: "today" | "7d" | "30d" = "today",
  group: "provider" | "account" | "model" | "client" = "provider",
): Promise<UsageResponse> {
  return apiRequest<UsageResponse>(`/api/usage?period=${period}&group=${encodeURIComponent(group)}`);
}

export async function fetchDiagnostics(): Promise<DiagnosticsResponse> {
  return apiRequest<DiagnosticsResponse>("/api/diagnostics");
}

export function exportConfigUrl(): string {
  return "/api/config/export";
}

export async function fetchWiringDetection(): Promise<WiringDetection> {
  return apiRequest<WiringDetection>("/api/wiring/detect");
}

export async function fetchWiringConfig(client: string): Promise<WiringConfig> {
  return apiRequest<WiringConfig>("/api/wiring/config", { method: "POST", body: { client } });
}

export async function verifyWiring(client: string): Promise<{ verified: boolean; code?: string }> {
  return apiRequest<{ verified: boolean; code?: string }>("/api/wiring/verify", {
    method: "POST",
    body: { client },
  });
}

export async function applyWiring(client: string): Promise<WiringApplyResult> {
  return apiRequest<WiringApplyResult>("/api/wiring/apply", { method: "POST", body: { client } });
}

export async function restoreWiring(client: string): Promise<{ restored: boolean }> {
  return apiRequest<{ restored: boolean }>("/api/wiring/restore", {
    method: "POST",
    body: { client },
  });
}

export async function subscriptionAction(
  id: string,
  action: "validate" | "refresh" | "models" | "quota" | "send-request" | "logout",
  body: Record<string, unknown> = {},
): Promise<Record<string, unknown>> {
  return apiRequest<Record<string, unknown>>(
    `/api/subscriptions/${encodeURIComponent(id)}/${action}`,
    { method: "POST", body },
  );
}
