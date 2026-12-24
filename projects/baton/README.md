# Baton

Baton 是 `fongap-labs/app-source` 中的智能 AI 权益网关产品，位于 `projects/baton/`。

- 形态：Desktop、Docker
- 语言：中文 / English
- 核心能力：会员权益、API 网关、智能分流、Agent 接入、会话脱敏、极简客户端 UI
- 上游：[yetone/magpie](https://github.com/yetone/magpie)（MIT），复用其成熟模块，不重复开发已有能力

## 当前状态

P1 产品基础切片：会员权益解析（`src/entitlements.mjs`）与产品 CI 入口（`scripts/ci.mjs`）。
`release.manifest.json` 将在下一产品切片按 Action Worker 发布合同补充。
