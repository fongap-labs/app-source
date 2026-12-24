# Baton

Baton 是 `fongap-labs/app-source` 中的智能 AI 权益网关产品，位于 `projects/baton/`。

- 形态：Desktop、Docker
- 语言：中文 / English
- 品牌色：`#2458CC`（Token 见 `src/tokens.mjs`，应用图标见 `assets/icon.svg`）
- 核心能力：会员权益、API 网关、智能分流、Agent 接入、会话脱敏、极简客户端 UI
- 上游：[yetone/magpie](https://github.com/yetone/magpie)（MIT），复用其成熟模块，不重复开发已有能力

## 当前状态

P1 产品基础切片：会员权益解析（`src/entitlements.mjs`）与产品 CI 入口（`scripts/ci.mjs`）。

P2 智能分流切片：确定性路由决策（`src/routing.mjs`）——校验 `smart-routing` 权益，按优先级、健康状态、权重与 ID 排序候选，过滤禁用、下线、配额耗尽及不支持所请求模型的 provider。

P3 会话脱敏切片：可逆占位符掩码（`src/masking.mjs`）——掩码 API Key、Bearer、私钥、GitHub/AWS/Google/Slack/npm Token 与邮箱，同会话一致占位，响应还原且不修改输入。

P4 品牌切片：品牌 Token（`src/tokens.mjs`，品牌色 `#2458CC`）与应用图标（`assets/icon.svg`）。

P5 API 网关切片：网关请求核心（`src/gateway.mjs`）——校验 POST 路径（`/v1/chat/completions`、`/v1/messages`）、`api-gateway` 权益、请求体与消息结构，经脱敏器处理消息后调用智能分流返回主路由与回退目标，失败按 400/403/404/405/503 结构化拒绝。

P6 中英文切片：国际化词典（`src/i18n.mjs`）——支持 `zh-CN` 与 `en`，键集一致校验、语言变体归一化、未知语言回退默认语言、参数插值与缺失键/参数 fail-closed。

P7 Agent 接入切片：Agent 连接配置（`src/agents.mjs`）——为 OpenAI / Anthropic / Gemini 兼容客户端生成环境变量，仅允许回环网关地址、拒绝内嵌凭据与非根路径、校验本地占位 Key。

P8 极简客户端 UI 切片：客户端 HTML 渲染（`src/client.mjs`）——使用品牌 Token 生成全部色值/间距/字号 CSS 变量，复用中英文词典渲染图标、导航、状态与语言切换，转义网关地址并校验状态。

P9 本地服务切片：回环 HTTP 服务（`src/server.mjs`）——提供 `/` 中英文客户端页面、`/icon.svg`、`/healthz`，仅监听回环主机，带 CSP 等安全响应头；CLI 通过 `--port` 或 `BATON_PORT` 配置端口。

P10 构建与发布清单切片：`release.manifest.json`（`root: projects/baton`、`release_key: baton`、`target_repository: fongap-labs/app-source`）声明 Desktop（Linux tar.gz / Windows zip）与 Docker（OCI）构建；`scripts/build-desktop.mjs` 纯 Node 产出可复现归档，`scripts/build-docker.mjs` 通过 `docker buildx` 输出 OCI 归档，`Dockerfile` 以非 root 运行服务。正式发布因缺少 `release-target` 权限记为 BLOCKED。

P11 上游受控更新切片：`upstream.json` 固定上游 `yetone/magpie`（MIT）到不可变提交 `9758cb0e1c86b4b579481a3bff68958c8ce4877e`，更新策略为仅通过 PR；`THIRD_PARTY_NOTICES.md` 记录上游仓库、许可证与固定提交，当前未引入上游源码文件。

P12 隐私安全切片：`scripts/privacy-check.mjs` 产品级隐私扫描并接入 `scripts/ci.mjs` 作为 CI 前置门禁——拒绝 `.env`、私钥/证书、凭据文件，以及源码中的私钥块、云/API Token 与本机用户目录路径。

P13 真实上游转发切片：`src/forwarder.mjs` 通过真实 HTTP 将脱敏后的请求转发到配置的上游 provider，支持超时、网络错误、429/5xx 回退、4xx 直返、响应还原与上游配置校验；`src/server.mjs` 的 `/v1/chat/completions` 与 `/v1/messages` 接入网关转发（1 MiB 请求上限、无效 JSON 400、未配置 503）。测试使用本地回环 mock 上游完成真实 HTTP 端到端验证。

P14 Magpie 网关经验吸收切片：参考固定提交 `9758cb0e1c86b4b579481a3bff68958c8ce4877e` 的网关路由与故障切换设计，将上游超时延长到完整响应正文收齐；正文中途超时或断连时，记录失败并尝试下一个 provider。实现为 Baton 原生代码，没有复制 Magpie 源码。
