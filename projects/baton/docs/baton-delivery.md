# Baton 产品功能补齐交付记录

基线：`fongap-labs/app-source` main @ `79169f68c41bb59f5e989efe6e8e97cfa723dc0d`
施工分支：`feat/baton-product-completion`
参考：`yetone/magpie` @ `1f112fdb0424bec6548075edea1aa0452fdc2825`（MIT；仅借鉴授权/路由/隐私/接入设计与测试场景，未复制 Go 源码）

最终状态：**PARTIAL**（可独立执行的开发、模拟与集成验证全部通过；真实 ChatGPT 凭据、Docker 引擎与本机 Agent 客户端缺失，对应真实验收项标记 BLOCKED）

## 1. 实际修改文件清单

- 后端新增：`src/config/presets.rs`、`src/core/subscription.rs`、`src/server/providers.rs`、`src/server/models.rs`、`src/server/subscriptions.rs`、`src/server/wiring.rs`、`src/server/analytics.rs`
- 后端修改：`src/app.rs`、`src/main.rs`、`src/config/mod.rs`、`src/config/credential.rs`、`src/core/mod.rs`、`src/core/protocol.rs`、`src/core/routing.rs`、`src/forward/mod.rs`、`src/forward/sse.rs`、`src/privacy/mod.rs`、`src/server/admin.rs`、`src/server/gateway.rs`、`src/server/mod.rs`、`src/server/security.rs`、`src/storage/mod.rs`、`rules/privacy.json`、`Dockerfile`、`Cargo.toml`、`Cargo.lock`
- 前端新增：`web/src/views/accounts.ts`
- 前端修改：`web/src/api.ts`、`web/src/app.ts`、`web/src/i18n.ts`、`web/src/styles.css`、`web/src/types.ts`、`web/src/views/access.ts`、`web/src/views/models.ts`、`web/src/views/observability.ts`、`web/src/views/overview.ts`、`web/src/views/privacy.ts`、`web/src/views/providers.ts`、`web/src/views/routing.ts`、`web/src/views/settings.ts`、`web/tests/console.test.mjs`
- 测试新增：`tests/config_apply.rs`、`tests/providers.rs`、`tests/subscription_siwc.rs`、`tests/protocol_compat.rs`、`tests/wiring.rs`、`tests/routing_policy.rs`、`tests/privacy_modes.rs`、`tests/analytics.rs`；`web/tests/config.test.mjs`、`providers.test.mjs`、`subscriptions.test.mjs`、`models.test.mjs`、`wiring.test.mjs`、`analytics.test.mjs`
- 文档：`docs/baton-tasks.json`、`docs/baton-magpie-matrix.md`、`docs/baton-delivery.md`

## 2. Magpie 能力借鉴及移植清单

| 能力 | 来源与借鉴内容 | Baton 实现 |
|---|---|---|
| 服务商与预设 | providers-accounts.md 的预设/账号分层 | 集中式 `presets.rs` 8 个预设 + 服务商 CRUD/连接测试 |
| 会员账号授权 | provider-accounts.md、signin.go、chatgpt_api.go 的 OAuth PKCE 与刷新规则 | `core/subscription.rs` SIWC 动态注册、JWKS 校验、刷新/取消/退出 |
| Agent Wiring | agent-wiring.md 的检测、预览、备份、最小化修改与恢复 | `server/wiring.rs` 6 类客户端、外部修改保护 |
| 路由与故障 | gateway-routing.md 的优先级、冷却、付费切换约束与会话亲和 | `core/routing.rs` 三种模式、付费回退授权、会话亲和 |
| 会话隐私 | gateway-sessions.md 的脱敏与规则 | `privacy/mod.rs` 三模式、自定义正则、真实请求生效 |
| 测试场景 | Magpie 文档中的 OAuth/刷新/故障/取消/隐私场景 | 8 个 Rust 集成测试文件 + 6 个 Web 测试文件 |

## 3. Baton 原有能力复用清单

- Rust 2024 单一 crate/bin、Axum 0.8 + Tokio + Reqwest(rustls)、零框架 TypeScript 控制台与 Design Tokens
- `Config::from_value` / `normalized` / `validate`、`save_config_atomic` 备份、私密原子写入
- `RuntimeRouter` 优先级/权重/冷却/限流/多账号轮转、协议 IR 与 SSE 流转换
- `PrivacyEngine` 占位符可逆脱敏与流式还原
- 管理令牌、会话 Cookie、CSRF、Host/Origin 防护与网关密钥分离
- 中央治理 CI `scripts/ci.mjs`、`execution-manifest.json`、Desktop/Docker 交付脚本

## 4. 新增功能清单

- 配置统一来源（默认 `data_dir/config.json`）、校验、并发 revision、热应用/重启判定、备份恢复、配置导入导出
- 自定义 API 图形化管理、8 预设、系统凭据库/Docker 凭据引用、真实上游连接测试与错误分类
- ChatGPT SIWC 官方 OAuth 登录、JWKS ID Token 验签、模型发现、真实 Responses 调用、刷新/退出、诚实额度展示
- 模型发现/应用、手工添加、搜索、启停（路由生效）、别名、默认模型、可用性测试
- `/v1/responses` 原生透传（含 SSE 终止与用量解析）、Chat/Messages/Gemini 协议矩阵
- Agent 接入中心（Delta、DSH、OpenCode、Codex、Claude Code、Gemini CLI）、运行时配置生成、连接验证、桌面备份/应用/恢复
- 三种分流模式、付费切换授权、超时不重复提交保护、会话亲和
- 三模式会话脱敏、手机号/邮箱/身份证/API Key/Access Token/本地路径/自定义规则、工具参数安全开关
- 真实统计（今日/7天/30天 × 服务商/账号/模型/客户端）、趋势图、一键运行诊断

## 5. 前端已释放设置清单

网关配置（监听地址/端口等）、保存/校验/应用/恢复/重启、服务商管理、会员登录、模型管理、Agent 接入、路由策略、隐私规则、数据导入导出、运行诊断、外观与语言（仅简体中文与英文）。

## 6. 会员服务商支持矩阵

详见 `docs/baton-magpie-matrix.md`。ChatGPT（SIWC）PASS；Claude Code、Gemini CLI、GitHub Copilot、Codex CLI 私有后端标记 BLOCKED。

## 7. Agent 兼容性矩阵

| 客户端 | 配置生成 | 连接验证 | 桌面备份/应用/恢复 | 真机运行 |
|---|---|---|---|---|
| Delta | PASS | PASS | PASS | BLOCKED（未安装） |
| DSH | PASS | PASS | PASS | BLOCKED（未安装） |
| OpenCode | PASS | PASS | PASS | BLOCKED（未安装） |
| Codex | PASS | PASS | PASS | BLOCKED（未安装） |
| Claude Code | PASS | PASS | PASS | BLOCKED（未安装） |
| Gemini CLI | PASS | PASS | PASS | BLOCKED（未安装） |

## 8. 全部验收结果（A01–A24）

记录于 `docs/baton-tasks.json` 的 `acceptance` 字段。摘要：
- PASS（19）：A01、A02、A03、A04、A08、A09、A11、A12、A13、A14、A15、A16、A17、A18、A19、A21、A22、A23、A24
- PARTIAL（1）：A10（配置生成/验证/应用/恢复通过；真实 Agent 客户端未安装）
- BLOCKED（4）：A05、A06、A07（模拟/集成 OAuth、模型发现、Responses 推理与刷新全部通过；真实 ChatGPT 账号无凭据）、A20（本机无 Docker 引擎）

## 9. 尚未完成及受阻事项

- 真实 ChatGPT 会员账号登录/推理/刷新（A05–A07）：需要用户提供合法 ChatGPT 会员凭据。
- 真实 Agent 客户端运行（A10）：需要安装 Delta、DSH、OpenCode、Codex 等客户端。
- Docker 镜像构建与运行（A20）：当前环境无 Docker 引擎；Dockerfile 已更新 `BATON_DELIVERY=docker` 与外部地址约束。
- 会员官方额度：OpenAI 公开 API 不提供官方剩余额度，统一显示“暂不可用”，不估算。

## 10. Desktop / Docker 构建结果

- Desktop：`node scripts/build-desktop.mjs --target x86_64-pc-windows-msvc --version 0.1.0 --output-dir target/release-assets` → `Baton-desktop-win-x64.zip`（4,444,426 B）
- Desktop 验收：`node scripts/accept-desktop.mjs --target x86_64-pc-windows-msvc --version 0.1.0 --output-dir target/release-assets` → `Desktop acceptance passed for x86_64-pc-windows-msvc`
- CI：`node scripts/ci.mjs` → `Baton CI passed`（Web typecheck、Web 构建、Web 测试、Rust 全量测试）
- Docker：`docker` 命令不可用，BLOCKED

## 11. 独立审查修复

只读审查子 Agent 发现 6 项高危与多项中低危问题，已全部修复并新增 `tests/review_fixes.rs` 4 项回归测试（含全新安装热配置生效、gateway key 重启稳定、会员 401 自动刷新重试、订阅路径穿越拦截、草稿测试不落盘写密钥、更新保留既有字段）。修复后 `node scripts/ci.mjs`、Desktop 构建与 `accept-desktop.mjs` 再次通过。清单见 `docs/baton-tasks.json` 的 `review_fixes`。

## 12. PR 地址

https://github.com/fongap-labs/app-source/pull/31 （OPEN，未自动合并）
