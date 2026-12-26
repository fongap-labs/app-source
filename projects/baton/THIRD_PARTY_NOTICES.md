# Third-Party Notices

Baton 是 Fongap Labs 的 MIT 许可产品（见仓库根 `LICENSE`）。本文档记录设计参考、上游项目与运行时/构建依赖声明。

## Reference and design-review projects

### yetone/magpie

- Repository: https://github.com/yetone/magpie
- Pinned commit: `9758cb0e1c86b4b579481a3bff68958c8ce4877e`
- License: MIT
- Reuse type: `REFERENCE_ONLY`（产品设计、路由/故障切换/隐私规则与代理经验）
- Baton Rust 实现为独立原生代码，未复制 Magpie 源码；`upstream.json` 保持固定提交与 PR-only 更新策略。

### akaspyrean/clashedge

- Repository: https://github.com/akaspyrean/clashedge
- Reviewed commit: `52f30f8d421f09c848258a79fdfa9bda242145bc`
- License: `GPL-3.0-only`
- Reuse type: `ADAPT`（借鉴 Clear Edge 界面布局、紧凑控件、图标风格、状态核心、Sparkline 与 Design Tokens 分层，并按 Baton 品牌与零框架 TypeScript 架构适配）
- Scope: 不引入其 Vue 框架运行时、Tauri、Mihomo、VPN 或代理业务；Baton 控制台保持独立 TypeScript 模块与单一 Design Tokens 权威。

### fongap-labs/ai-gateway

- Repository: https://github.com/fongap-labs/ai-gateway
- License: MIT
- Reuse type: `REFERENCE_ONLY` for protocol/error/reliability rules and test-vector design; Cloudflare Workers runtime, D1/KV, Service Bindings and multi-tenant features are excluded.
- Baton Rust implementation is independent and does not depend on the Cloudflare Worker architecture.

### fongap-labs/delta

- Repository: https://github.com/fongap-labs/delta
- License: MIT
- Reuse type: `REFERENCE_ONLY` for Rust engineering patterns (cancellation, SSE framing, SSRF guard, atomic private writes, process lifecycle); no Delta Agent kernel, sandbox, document, connector or runtime code is included in Baton.

## Runtime and build dependencies

Baton 的 Rust 依赖通过 `Cargo.lock` 固定版本，前端构建依赖通过 `web/package-lock.json` 固定版本。主要组件：

- Axum — MIT
- Tokio — MIT
- Reqwest — MIT OR Apache-2.0
- fs2 — MIT OR Apache-2.0
- Rustls — Apache-2.0 OR ISC OR MIT
- Serde / Serde JSON — MIT OR Apache-2.0
- Regex — MIT OR Apache-2.0
- Tracing / Tracing Subscriber — MIT
- keyring / keyring-core（及 windows-native-keyring-store、apple-native-keyring-store、zbus-secret-service-keyring-store、zbus）— MIT OR Apache-2.0（zbus 为 MIT）
- base64 — MIT OR Apache-2.0
- flate2 — MIT OR Apache-2.0
- minisign-verify — MIT
- tar — MIT OR Apache-2.0
- zip — MIT（含 zopfli Apache-2.0）
- tray-icon — MIT OR Apache-2.0
- tao — Apache-2.0
- wry — Apache-2.0 OR MIT（桌面客户端系统 WebView 容器）
- ksni — Unlicense
- TypeScript（仅开发与构建期）— Apache-2.0
- Node.js（仅构建与测试期，不进入生产镜像/Desktop 产物）— MIT 及其他开源许可

发布产物不包含独立 Node.js 运行时、Go 工具链、Electron、Tauri、Mihomo 或 ClashEdge 源码。
