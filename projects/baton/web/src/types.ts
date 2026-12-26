export type Locale = "zh-CN" | "en-US";

export interface UpstreamHealth {
  id: string;
  protocol: "openai" | "anthropic" | "gemini";
  health: string;
  priority: number;
  weight: number;
  enabled: boolean;
  models: string[];
  remaining_quota: number | null;
  timeout_ms: number;
  cooldown_ms: number | null;
  requests: number;
  failures: number;
  consecutive_failures: number;
  rate_limit_rps: number | null;
}

export interface ModelInfo {
  id: string;
  displayName: string;
  aliases: string[];
  capabilities: string[];
  upstreams: string[];
  target?: string;
  enabled?: boolean;
  isDefault?: boolean;
  sourceUpstreams?: string[];
}

export interface ModelsResponse {
  models: ModelInfo[];
  aliases: Record<string, string>;
  defaultModel: string | null;
}

export interface UsageTotals {
  requests: number;
  successes: number;
  errors: number;
  cancelled: number;
  input_tokens: number;
  output_tokens: number;
  duration_ms: number;
}

export interface ProviderUsage {
  requests: number;
  successes: number;
  errors: number;
  input_tokens: number;
  output_tokens: number;
  duration_ms: number;
}

export interface RequestLog {
  id: string;
  timestamp_ms: number;
  kind: string;
  method: string;
  path: string;
  model: string | null;
  provider: string | null;
  status: number;
  duration_ms: number;
  ttft_ms: number | null;
  input_tokens: number;
  output_tokens: number;
  stream: boolean;
  error_code: string | null;
}

export interface AppState {
  version: string;
  configured: boolean;
  uptime_ms: number;
  listen: { host: string; port: number; loopback: boolean };
  gatewayUrl: string;
  privacy: {
    enabled: boolean;
    mode: "off" | "standard" | "custom";
    rulesVersion: string;
    rulesCount: number;
    customRulesCount: number;
    maskToolArguments: boolean;
    warning: string | null;
  };
  upstreams: UpstreamHealth[];
  models: ModelInfo[];
  aliases: Record<string, string>;
  routing: {
    max_attempts: number;
    cooldown_ms: number;
    failure_threshold: number;
    default_timeout_ms: number;
    require_entitlements: boolean;
    mode: "prefer_membership" | "prefer_api" | "manual";
    allow_paid_fallback: boolean;
    session_affinity: boolean;
    session_affinity_ttl_ms: number;
    manual_upstream_id: string | null;
  };
  limits: {
    max_request_bytes: number;
    max_response_bytes: number;
    max_concurrent_requests: number;
    max_logs: number;
    max_mask_entries: number;
    max_history: number;
    max_mask_preview_chars: number;
    max_model_chars: number;
  };
  network: {
    proxyConfigured: boolean;
    customCaConfigured: boolean;
    connectTimeoutMs: number;
    poolIdlePerHost: number;
  };
  storage: { persistUsage: boolean; dataDirConfigured: boolean };
  entitlements: {
    configured: boolean;
    member: { status: string; planId: string } | null;
    plans: Array<{ id: string; capabilities: string[] }>;
    capabilities: string[];
  };
  usage: { totals: UsageTotals; providers: Record<string, ProviderUsage> };
  server: { secureCookies: boolean };
}

export interface RouteDecision {
  decision: "route" | "deny";
  model: string;
  primary: string | null;
  fallbacks: string[];
  candidates: Array<{
    id: string;
    protocol: string;
    health: string;
    priority: number;
    weight: number;
    remaining_quota: number | null;
    cooldown: boolean;
    accounts: number;
    upstream_configured: boolean;
  }>;
  reason: string | null;
  error_code: string | null;
}

export interface MaskPreviewResult {
  masked: string;
  stats: Record<string, number>;
}

export interface AgentConfigResult {
  protocol: string;
  gatewayUrl: string;
  env: Record<string, string>;
}

export interface ClientDetection {
  id: string;
  name: string;
  configPath: string;
  detected: boolean;
}

export interface WiringDetection {
  delivery: "desktop" | "docker";
  detectionAvailable: boolean;
  home: string;
  clients: ClientDetection[];
  gatewayUrl: string | null;
  gatewayKeyConfigured: boolean;
  defaultModel: string | null;
}

export interface WiringConfig {
  client: string;
  name: string;
  gatewayUrl: string;
  model: string;
  env: Record<string, string>;
  configFiles: Array<{ path: string; format: string; content: string | Record<string, unknown> }>;
  delivery: "desktop" | "docker";
}

export interface WiringApplyResult {
  applied: boolean;
  client: string;
  path: string;
  backupPath: string | null;
  preview: string;
}

export interface LogsResponse {
  logs: RequestLog[];
}

export interface ConfigResponse {
  config: Record<string, unknown>;
  runningConfig: Record<string, unknown>;
  pathConfigured: boolean;
  revision: number;
}

export interface ConfigStatus {
  saved: boolean;
  applied: boolean;
  restartRequired: boolean;
  restartFields: string[];
  revision: number;
  configPath: string | null;
}

export interface ConfigSaveResult {
  saved: boolean;
  applied: boolean;
  restartRequired: boolean;
  restartReason: string | null;
  revision: number;
  restored?: boolean;
}

export interface ConfigValidationResult {
  valid: boolean;
  error?: { code: string; path: string; message: string };
}

export interface PresetProvider {
  id: string;
  name: string;
  protocol: "openai" | "anthropic" | "gemini";
  baseUrl: string;
  models: string[];
  defaultModel: string | null;
  keyName: string;
  docsUrl: string | null;
}

export interface ProviderInfo extends UpstreamHealth {
  displayName: string;
  hasKey: boolean;
  keyRef: "keyring" | "file" | "env" | null;
  defaultModel: string | null;
}

export interface ConnectionTestResult {
  status: "ok" | "error" | "confirmation_required";
  code: string;
  message: string;
  models: string[];
  latency_ms: number;
  cost_warning: boolean;
  probe?: boolean;
}

export interface SubscriptionProviderInfo {
  id: string;
  name: string;
  status: "PASS" | "BLOCKED" | "PARTIAL";
  auth?: string;
  refresh?: string;
  quota?: string;
  reason?: string;
}

export interface SubscriptionLoginStart {
  loginId: string;
  authorizeUrl: string;
  provider: string;
  expiresAtMs: number;
}

export type SubscriptionLoginStatus =
  | { state: "pending" }
  | { state: "success"; account_id: string; email: string | null }
  | { state: "failed"; code: string; message: string }
  | { state: "cancelled" };

export interface SubscriptionQuota {
  available: boolean;
  plan: string | null;
  remaining: number | null;
  used_percent: number | null;
  period: string | null;
  resets_at: string | null;
  updated_at_ms: number | null;
  message: string | null;
}

export interface UsageResponse {
  period: "today" | "7d" | "30d";
  group: "provider" | "account" | "model" | "client";
  estimated: boolean;
  totals: {
    requests: number;
    successes: number;
    errors: number;
    success_rate: number;
    input_tokens: number;
    output_tokens: number;
    avg_latency_ms: number;
    avg_ttft_ms: number;
  };
  series: Array<{ bucket: string; requests: number; tokens: number; successes: number }>;
  groups: Array<{
    key: string;
    requests: number;
    successes: number;
    errors: number;
    input_tokens: number;
    output_tokens: number;
    avg_latency_ms: number;
  }>;
}

export interface DiagnosticCheck {
  id: string;
  status: "ok" | "warn" | "fail";
  detail: string;
  suggestion: string | null;
}

export interface DiagnosticsResponse {
  status: "ok" | "warn" | "fail";
  checkedAtMs: number;
  checks: DiagnosticCheck[];
  missingCredentials: string[];
  unreachableProviders: Array<{ provider: string; code: string; message: string }>;
}

export interface SubscriptionInfo {
  account_id: string;
  provider: string;
  email: string | null;
  subject: string;
  status: string;
  scopes: string[];
  expires_at_ms: number;
  updated_at_ms: number;
  models: string[];
  quota: SubscriptionQuota;
}
