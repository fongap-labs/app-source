# Baton 交付状态与验收门禁

本文件记录当前已取得的真实证据与仍需外部环境完成的门禁。状态仅按实际运行结果标记。源码版本号为占位 `0.0.0`，正式版本由中央 Release 的 `requested_version` 通过 `--version` / `BATON_VERSION` 注入。

## 已通过（本地真实运行证据）

| 项目 | 状态 | 证据 |
| --- | --- | --- |
| Rust 唯一网关内核 | PASS | `cargo test --locked --all-targets` 51 个测试（48 集成 + 3 单元）通过；`cargo clippy --locked --all-targets -- -D warnings` 通过；`cargo fmt --check` 通过；`node scripts/ci.mjs` 通过 |
| TypeScript 控制台 | PASS | `npm --prefix web run typecheck`、`node web/scripts/build.mjs`、15 个 Node 测试通过；Rust 编译期内嵌静态资源 |
| 协议与流式 | PASS | 同/跨协议 OpenAI、Anthropic、Gemini 请求/响应/SSE 转换；取消传播、工具调用、用量、脱敏还原测试 |
| 安全与隐私 | PASS | 管理鉴权/Cookie CSRF/Host/Origin/CSP、凭据引用、脱敏失败关闭、TLS 自定义 CA、HTTP 代理、并发上限测试；详见 `docs/security.md` |
| 控制台 MECE 与 Clear Edge 风格 | PASS | 平铺 2 字导航 `概览/上游/模型/路由/接入/隐私/观测/设置`；真实浏览器验证 8 页面无控制台错误、无横向溢出；截图见 `target/ui-*.png` |
| Windows Desktop 归档 | PASS | `Baton-desktop-win-x64.zip`（3,326,403 字节，按 `--version 0.1.0` 注入版本；含系统凭据库、单实例锁、开机启动、安装/卸载脚本、本地网页安装向导、更新器与系统托盘）构建并由 `accept-desktop.mjs` 实际启动验证健康检查、静态资源、管理鉴权与网关密钥 |
| 系统凭据库（Windows） | PASS | 使用真实 Windows Credential Manager 写入测试凭据，配置 keyring 引用且将环境变量设为错误值：管理登录仅 keyring 令牌返回 200，错误环境值 401；网关鉴权错误环境值 401，keyring 密钥 200 且连续 3 次请求命中缓存并注入上游；上游收到 keyring 注入的 `Authorization` 并成功返回；缺失凭据配置在启动时以 `CONFIG_SECRET_ERROR`（exit 64）拒绝启动；测试后已删除临时凭据与文件 |
| 性能基线 | PASS | 空闲 RSS 约 8.7 MiB；`/healthz` p50 约 0.28 ms；网关相对直连本地 mock 额外开销处于噪声范围；详见 `docs/performance.md` |
| 隐私扫描 | PASS | `node scripts/privacy-check.mjs` 通过 |

## 外部环境门禁（需要真实平台/凭据/中央治理）

| 门禁 | 当前状态 | 所需真实环境与验收方式 |
| --- | --- | --- |
| Docker amd64/arm64 实机构建与运行 | BLOCKED（本机无 Docker） | 在安装 Docker Buildx 的环境执行 `node scripts/build-docker.mjs --target x86_64-unknown-linux-gnu --version <requested_version> --output-dir out` 与 `--target aarch64-unknown-linux-gnu`；解包/加载 OCI 后运行容器，验证非 root、`/healthz`、控制台中英文/主题、管理鉴权、网关密钥、无 Node/Go/Tauri 进程、数据卷持久化与信号优雅退出 |
| Docker 内隐私/取消/权限验收 | BLOCKED（依赖 Docker 环境） | 容器内配置 mock 上游执行脱敏命中、SSE 断连取消、未授权 API 拒绝与健康检查 |
| macOS 构建/运行/签名/公证 | WAITING_APPROVAL（无 macOS 与签名凭据） | 在 macOS runner 执行 `desktop-macos-arm64` 的 build/acceptance，核对 `codesign --verify --deep --strict`、`spctl` 与 notarization 票据 |
| Linux Desktop 实机 | BLOCKED（本机为 Windows 且无 Docker/WSL） | 在 Linux 桌面/CI 运行 linux 归档 `accept-desktop.mjs` 并验证启动、控制台、卸载/数据保留 |
| 系统凭据库集成 | PARTIAL（Windows 已实测，macOS/Linux 待实机） | 已接入 `keyring` 4.2：Windows Credential Manager 真实凭证验证管理令牌、网关密钥与上游 Authorization 注入，错误环境变量值被拒绝（`delivery-status.md`）；macOS Keychain、Linux Secret Service 需在对应平台再次运行相同验收 |
| Desktop 单实例/开机启动 | PARTIAL（Windows 已实测，macOS/Linux 待实机） | 已实现同数据目录 OS 文件锁（`fs2`），真实启动第二实例输出锁定错误并以 73 退出，首实例 `/healthz` 200；`--install-autostart`/`--uninstall-autostart` 在 Windows `BATON_AUTOSTART_DIR` 覆盖目录真实写入并删除 `Baton.cmd`（含正确可执行与 `--config` 参数）；macOS LaunchAgent 与 Linux `.desktop` 计划生成有单元测试，需平台实机验证 |
| Desktop 安装/卸载脚本 | PARTIAL（Windows 端到端已实测，其余平台待实机） | 归档随附 `scripts/install-desktop.mjs`、`uninstall-desktop.mjs`、`desktop-install.mjs`；Windows 归档实测：安装复制二进制并写清单、`--autostart` 调用已安装二进制生成 `Baton.cmd`、卸载默认保留 `ledger.json` 并移除二进制/清单/开机启动项、重装后 `--purge-data` 删除数据目录；清单路径逃逸校验有测试。Linux/macOS 路径与安装计划有单元测试，需实机验证 |
| 更新器（清单检查、校验下载与自动替换） | PARTIAL（本地/未签名实跑通过，远程签名发布待密钥） | 借鉴 ClashEdge 策略实现：远程 HTTPS 清单 Minisign 验签与 Release URL 前缀白名单（缺内置公钥/前缀失败关闭）、最高版本回滚保护、`check` SHA-256 校验暂存、`apply` 支持 zip/tar.gz 安全解析（条目/大小上限、路径校验、VERSION 与清单一致）、安装清单版本更新、事务日志与启动恢复、失败不破坏旧二进制。4 个 `tests/update.rs` + 4 个 `tests/update_apply.rs` 通过；本地 CLI 实跑 apply 替换二进制并更新清单版本、回滚清单被拒绝且旧二进制保持不变。远程签名清单需发布密钥配置后实机验证；图形自动更新交互尚未实现 |
| Desktop 图形安装向导 | PARTIAL（本地网页向导已实现/测试，原生 GUI 与平台实机待验证） | `scripts/installer-wizard.mjs` 仅监听回环地址，回环 + 随机令牌 + 严格 CSP 提供安装/卸载页面，调用同一安装逻辑（`--autostart`、默认保留数据、显式清除）；Node 测试覆盖无令牌拒绝、错误 Content-Type 拒绝、安装/卸载/保留数据/清除数据与平台打开浏览器命令；随归档分发。原生桌面窗口未实现，托盘见下一条 |
| Desktop 系统托盘 | PARTIAL（Windows 实机启动验证，macOS/Linux 待实机） | Windows/macOS 使用 `tray-icon` + `tao` 事件循环（服务跑独立线程），Linux 使用 `ksni`（StatusNotifierItem/D-Bus）；菜单含打开控制台与退出；默认桌面启用、`--tray/--no-tray`/`BATON_TRAY` 可覆盖，托盘不可用时不阻断服务。Windows 实跑开启托盘模式，`/healthz` 返回 200 且无托盘创建错误；macOS/Linux 编译与实机托盘交互需在对应平台验证 |
| 公共 CI 固定 Rust 工具链 | PASS（中央治理已具备） | Action Worker 中央 CI 固定 `AW_RUST_VERSION=1.100.1`（`policies/dependency-versions.json` 的 `tool:rust`），Baton 发布构建声明 `setup_rust: true`；Baton 的中央 Linux CI 已实际编译并运行 `cargo test --locked --all-targets` |
| 正式 Release 发布 | WAITING_APPROVAL | 版本由中央 Release 请求 `requested_version` 决定（源码仅占位 `0.0.0`），例如用户请求 `0.1.0` 时构建/产物标为 `0.1.0`；需通过中央 Release 构建/attestation/打包/发布门禁与标签规则，不伪造发布结果 |

## 中央治理适配说明

- `projects/baton/release.manifest.json` 已为桌面构建声明 `setup_rust: true`，并为 Docker 声明 `x64`/`arm64` OCI 资产。
- `.github/execution-manifest.json` 仍调用 `node projects/baton/scripts/ci.mjs`；该脚本会运行 TypeScript 检查、前端测试与 `cargo test`。公共 CI runner 是否提供 Rust 由中央策略决定，需 Action Worker 单独 PR 固定工具链。
- 未经授权未修改 Action Worker 仓库、未创建 Token、未修改仓库保护规则。
