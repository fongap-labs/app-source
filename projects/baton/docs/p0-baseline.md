# P0 核查基线与证据

本文件汇总 P0.0–P0.7 只读核查结果，作为实施与验收基线。核查日期：2026-12-25（CST）。

## 基线与权限

- `fongap-labs/app-source`：`main` @ `ee6d5f7f5a82455862b4d522ba68a4016166d324`（本轮实施前）。
- `fongap-labs/action-worker`：`main` @ `32b67fa8ef40bf2145639e35b361e8f8b779c859`；app-source grants 已包含 `pr, task, release-source, release-target`。
- 本机环境：Windows 11 Enterprise LTSC `10.0.26100`，14 逻辑 CPU，31.4 GiB RAM；rustc/cargo `1.100.1`（与中央 `tool:rust` 一致）；Node 本地 `v26.13.0`（项目/中央要求 `24.24.0`，构建脚本保持 Node 24 兼容）；pnpm `11.28.5`；缺失 Docker、jq、Go、PATH 中 Python；存在 Windows SDK `signtool`。
- 工作区初始仅存在未跟踪的 `.work-action-worker/` 嵌套克隆；未提交、未修改。

## 参考源码核查摘要

| 项目 | 版本/提交 | 许可证 | 结论 |
| --- | --- | --- | --- |
| Baton（原实现） | `app-source@ee6d5f7f` | MIT | 72 个旧 Node 测试通过（Node v26.13.0，~1.2s）；无 Rust、无前端构建、无持久化存储；品牌为旧值 `#2458CC` |
| Delta Native | `main@648d4a0b` | MIT | 同步 ureq/tiny_http 网络栈；可借鉴取消/SSE/SSRF/原子写；不引入完整 Agent 内核、Tauri、bundled SQLite 等重依赖 |
| AI Gateway | `main@99c00378` | MIT | Cloudflare Workers 多 Worker 架构；协议 IR/错误归一/重试预算/SSE 测试向量可参考；排除 Workers/D1/KV/Service Bindings |
| Magpie | `9758cb0e` | MIT | Go 网关；路由/故障/隐私/代理规则可参考；未复制源码 |
| ClashEdge | `52f30f8d` | GPL-3.0-only | Vue 3 + Pinia + Vite + Tauri UI；实施期按 Clear Edge 布局、图标、状态核心、Sparkline 与 Tokens 分层思路适配到 Baton 自有 TypeScript 控制台（品牌 `#005A9C`，无 Tauri/Mihomo/VPN） |
| Action Worker | `main@32b67fa8` | MIT | 发布/验收/attestation/任务状态契约完整；`setup_rust` 可选；公共 CI 沙箱仅固定 Node/Python，Rust 工具链固定需中央适配 |

## 旧 Baton 基线（迁移前）

- 源文件：`src/*.mjs` 11 个模块共 2748 行；测试 17 个文件共 2836 行（72 测试）。
- 能力：OpenAI Chat + Anthropic Messages 同协议透传；非流式整包 collect；无跨协议转换、无流式 SSE、无模型别名/映射、无多账号/熔断/限流、无代理/TLS 配置、无管理鉴权、无持久化。
- 基线测量（Node v26.13.0）：健康检查 200 次 p50 `0.423 ms`、p95 `1.076 ms`、p99 `1.37 ms`；`/` 24592 B、`/app.css` 18523 B、`/app.js` 19593 B、`/icon.svg` 520 B、`/api/state` 8506 B。

## 本轮实施后验证入口

- Rust 测试：`cargo test --locked --all-targets`
- 控制台：`npm --prefix web run typecheck`、`node web/scripts/build.mjs`、`node --test web/tests/*.test.mjs`
- Windows 原生包：`node scripts/build-desktop.mjs --target x86_64-pc-windows-msvc --version 0.1.0 --output-dir target/release-assets` 与 `accept-desktop.mjs`
- 统一入口：`node scripts/ci.mjs`
- 实际性能与安全证据见 `docs/performance.md`、`docs/security.md`。
