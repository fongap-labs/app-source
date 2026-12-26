# Baton

Baton 是 `fongap-labs/app-source` 中的轻量、商业级个人及自托管 AI Gateway，采用 **Rust 唯一权威内核 + TypeScript 控制台**，提供 Desktop 与 Docker 两种交付形态。

- 核心内核：Rust（Tokio + Axum + Reqwest + Rustls）
- 控制台：TypeScript + CSS Design Tokens，编译后由 Rust 编译期内嵌，无独立 Node.js 生产服务
- 品牌主色：`#2458CC`（唯一来源：`web/design/tokens.json`）
- 界面语言：`zh-CN`、`en-US`
- 版本：源码占位 `0.0.0`；发布版本由中央 Release 的 `requested_version` 通过 `--version` / `BATON_VERSION` 注入，不在源码固定
- 许可证：MIT（见仓库根 `LICENSE`）

## 核心能力

- 入站协议：OpenAI Chat Completions（`/v1/chat/completions`）、Anthropic Messages（`/v1/messages`）、Gemini `generateContent` / `streamGenerateContent`（`/v1beta/models/{model}:...`）、模型发现（`/v1/models`、`/v1beta/models`）
- 出站协议：OpenAI、Anthropic、Gemini；同协议请求/响应透明透传并保留原生扩展字段；跨协议非流式请求/响应按统一 IR 转换（文本、图片、工具调用、工具结果、停止原因、用量、推理内容、结构化输出映射）
- 流式：同协议 SSE 流式转发，逐事件解包/脱敏还原/用量统计；客户端断开时传播取消并释放上游连接
- 模型与路由：模型别名、上游模型映射、确定性排序（优先级 → 健康状态 → 权重 → ID）、多账号加权轮转、故障切换、尝试预算、限流与熔断冷却
- 隐私：编译期内嵌规则基线、受控外部规则覆盖与失败回退、可逆占位符、流式跨分片还原、容量上限失败关闭
- 网络：默认回环监听、完整 TLS 证书验证、自定义 CA 合并、HTTP/SOCKS5 出站代理
- 桌面客户端：独立 Baton 窗口承载控制台，通过系统 WebView 加载本机回环服务；托盘可重新打开窗口，关闭窗口后服务留在托盘运行；保留中英文、主题、键盘操作与明确空/错/加载状态
- UI 实现：三种桌面客户端与 Docker 共用同一套 TypeScript/CSS；桌面客户端无登录页、浏览器根页面拒绝访问，Docker 仍通过浏览器登录管理
- 控制台：借鉴 ClashEdge Clear Edge 紧凑视觉与图标/Tokens 分层；平铺侧栏按 `概览 → 上游 → 模型 → 路由 → 接入 → 隐私 → 观测 → 设置` 排序（中文统一 2 字），真实运行数据、浅色/深色/系统主题、中英文、键盘与焦点可见性、明确空/错/加载状态
- 管理安全：管理令牌登录换取 HttpOnly + SameSite=Strict 会话 Cookie；管理令牌与网关调用密钥分离；Cookie 写操作要求 CSRF 标记；Host/Origin/Sec-Fetch-Site 校验；严格 CSP
- 存储：有界请求日志与用量台账；原子私密写入、备份恢复与版本标识；不记录请求/响应正文与凭据

## 当前协议能力矩阵

| 方向 | 能力 | 状态 |
| --- | --- | --- |
| 入站 OpenAI | 非流式、同协议流式、工具调用透传、完整原生字段保留 | 支持 |
| 入站 Anthropic | 非流式、同协议流式、工具调用透传、完整原生字段保留 | 支持 |
| 入站 Gemini | 非流式、同协议流式（`alt=sse`）、函数调用透传 | 支持 |
| 流式（同协议） | SSE 转发，逐事件解包、脱敏还原、用量统计与终端校验 | 支持 |
| 流式（跨协议） | OpenAI / Anthropic / Gemini 两两流式转换（文本、推理、工具调用、用量、停止原因）；首事件提交后不重放 | 支持 |
| 无法无损转换的字段 | 返回明确结构化错误（`UNSUPPORTED_FEATURE` / `INVALID_REQUEST` / `INVALID_UPSTREAM_RESPONSE`），不静默降级 | 明确拒绝 |
| 流式取消 | 下游断开触发上游请求/响应流取消释放 | 支持 |

## 快速开始

### 本地构建与运行

要求：Node.js `24.24.0`（与 `.node-version` 一致）、Rust `1.100.1`。

```powershell
cd projects/baton/web
npm ci
npm run typecheck
npm run build
cd ..
cargo build --release --features desktop-ui
$env:BATON_ADMIN_TOKEN = "replace-with-a-long-admin-token"
$env:BATON_GATEWAY_KEY = "replace-with-a-long-gateway-key"
$env:BATON_CONFIG = "config.example.json"
$env:OPENAI_API_KEY = "your-upstream-key"
.\target\release\baton.exe --port 8787
```

控制台地址：`http://127.0.0.1:8787/`，使用 `BATON_ADMIN_TOKEN` 登录。网关调用地址：`http://127.0.0.1:8787/v1`，携带 `Authorization: Bearer <BATON_GATEWAY_KEY>`（Anthropic 可用 `x-api-key`，Gemini 可用 `x-goog-api-key` 或 `key` 查询参数）。

未设置管理令牌时，回环监听会生成仅当前用户可读的 `<data_dir>/admin.token` 并把路径记录到日志（不打印令牌）。非回环监听必须显式配置管理令牌与网关密钥，否则拒绝启动。

### CLI

```text
baton [--config <path>] [--host <address>] [--port <port>]
baton healthcheck
baton update check --manifest <path|url> [--output <file>]
baton update apply --manifest <path|url> [--install-dir <dir>]
baton [--config <path>] --install-autostart | --uninstall-autostart
baton --version
baton --help
```

自动更新策略借鉴 ClashEdge 的安全模型并适配 Baton 多平台清单：

- 清单 `schema_version: 1`，含版本号和各平台键（如 `windows-x64`、`linux-arm64`、`macos-arm64`）的制品 URL/路径与 SHA-256。
- 远程 HTTPS 清单强制内置 Minisign 公钥（构建期 `BATON_UPDATE_PUBKEY`）验签 `<清单 URL>.minisig`，并校验制品地址落在构建期允许的 Release 路径前缀（`BATON_UPDATE_URL_PREFIX`）；未内置公钥/前缀时远程更新失败关闭。本地文件清单仅用于离线/验收，不要求远程验签。
- 记录已见最高版本（`BATON_UPDATE_STATE_FILE`、`BATON_DATA_DIR` 或默认数据目录的 `update-state.json`；apply 写入安装目录 `update-state.json`），拒绝旧版本清单回滚。
- `check` 仅提示或下载暂存并校验 SHA-256；`apply` 还会校验归档 `VERSION` 与清单版本一致、限制压缩包条目数与大小、更新安装清单版本，并以同目录事务日志在替换前落盘，异常中断后启动时自动恢复新文件或旧备份；不修改用户数据目录。Windows 上运行中的可执行文件无法替换，需先停止 Baton 再执行 apply。

同一数据目录只允许一个 Baton 实例（操作系统文件锁，异常退出后自动释放），重复启动会以退出码 73 拒绝。开机启动由用户主动执行 `--install-autostart` 启用：Windows 写入当前用户 Startup 目录的 `Baton.cmd`，macOS 写入 `~/Library/LaunchAgents/com.fongap.baton.plist`，Linux 写入 `~/.config/autostart/baton.desktop`；`--uninstall-autostart` 只移除该入口，不删除配置与数据。设置 `BATON_AUTOSTART_DIR` 可覆盖目标目录（用于便携部署或验收）。

桌面环境默认启用独立客户端窗口与系统托盘（Windows/macOS 始终尝试；Linux 仅在存在 `DISPLAY`/`WAYLAND_DISPLAY` 时启用），可用 `--tray` 启用，或用 `--no-tray` / `BATON_TRAY=0` 进入无界面服务模式。窗口使用系统 WebView 渲染本机控制台，不打开外部浏览器；窗口关闭后服务继续在托盘运行，托盘菜单可重新打开窗口或退出 Baton。托盘/窗口不可用时记录错误，不阻止网关服务启动。桌面包启用 `desktop-ui` Cargo feature；Docker 构建不启用该 feature。Windows/macOS 托盘与窗口使用 `tray-icon`、`tao` 和 `wry`，Linux 使用 `ksni` 与 `wry`。

## 配置

参考 `config.example.json`。配置 schema 版本为 `1`，JSON 格式，未知字段会被拒绝。

主要字段：

- `server`：监听地址、端口、允许的 Host、管理令牌/网关密钥凭据引用（环境变量、密钥文件或系统凭据库）、安全 Cookie 开关
- `network`：显式代理、自定义 CA 文件、连接超时、每主机空闲连接数
- `routing`：最大尝试次数、冷却时间、熔断阈值、默认超时、是否强制权益检查
- `privacy`：脱敏开关、外部规则文件路径
- `limits`：请求体/响应体上限、并发上限、日志上限、脱敏缓存条数、预览长度、模型名长度
- `storage`：数据目录、是否持久化用量
- `models`：模型元数据、别名、能力
- `model_aliases`：全局逻辑模型名到真实模型名映射
- `upstreams`：上游 ID、协议、基础 URL、模型列表、每上游模型映射、优先级、权重、超时、限流、配额、自定义非敏感头、凭据引用、多个账号
- `entitlements`：可选的会员/计划能力限制（兼容旧 Baton 配置）

凭据只能通过引用提供：`auth.key_env`（环境变量名）、`auth.key_file`（密钥文件路径，如 Docker Secrets）或 `auth.keyring_service` + `auth.keyring_account`（系统凭据库，Windows Credential Manager / macOS Keychain / Linux Secret Service）。服务端管理令牌与网关密钥对应使用 `server.admin_token_keyring_service/account` 与 `server.gateway_key_keyring_service/account`。每组引用只能选一种来源，凭据库服务与账号必须成对配置；未显式配置来源时服务端回退到 `BATON_ADMIN_TOKEN` / `BATON_GATEWAY_KEY`。凭据库引用在启动时预检并缓存于进程内，凭据库不可用会拒绝启动，轮换凭据后需重启。`BATON_ADMIN_TOKEN_FILE`/`BATON_GATEWAY_KEY_FILE` 环境变量仍作为显式覆盖优先于配置文件来源。配置中直接写入 `authorization`、`x-api-key`、`x-goog-api-key` 或包含 `secret/token/key/auth/cookie` 的自定义头会被拒绝。

旧版 `projects/baton` 配置（`member`、`plans`、`providers`、`upstreams` 对象、`masking`）会在内存中迁移为当前结构；旧 `upstreams.*.headers` 中的敏感头只保留在内存中，不会被序列化或回写到新配置。

### 环境变量

| 变量 | 说明 |
| --- | --- |
| `BATON_CONFIG` / `BATON_GATEWAY_CONFIG` | 配置文件路径（后者为旧版兼容名） |
| `BATON_HOST` / `BATON_PORT` | 监听地址与端口 |
| `BATON_DATA_DIR` | 数据目录（台账、默认管理令牌） |
| `BATON_ADMIN_TOKEN` / `BATON_ADMIN_TOKEN_FILE` | 管理令牌或令牌文件 |
| `BATON_GATEWAY_KEY` / `BATON_GATEWAY_KEY_FILE` | 网关调用密钥或密钥文件，多个密钥可用换行/逗号分隔 |
| `BATON_ALLOWED_HOSTS` | 覆盖允许的 Host 列表（逗号分隔） |
| `BATON_GATEWAY_URL` | 覆盖控制台展示/Agent 配置使用的回环网关地址 |
| `BATON_PROXY` | 出站代理 URL（`http`、`https`、`socks5`、`socks5h`） |
| `BATON_CA_FILE` | 自定义 CA PEM 文件路径 |
| `BATON_PRIVACY_RULES` | 外部隐私规则 JSON 文件路径 |
| `BATON_LOG` | 日志过滤级别（默认 `info`） |

## HTTP 接口

### 管理接口（需要管理会话 Cookie 或 `Authorization: Bearer <BATON_ADMIN_TOKEN>`）

| 方法与路径 | 说明 |
| --- | --- |
| `POST /api/session` | 使用管理令牌登录并设置 HttpOnly 会话 Cookie |
| `DELETE /api/session` | 注销会话 |
| `GET /api/state` | 运行摘要、上游健康、模型、路由/隐私/限额/用量摘要（无凭据与上游 URL） |
| `GET /api/usage` | 用量汇总 |
| `GET /api/logs?limit=N` | 最近有界请求日志元数据 |
| `GET /api/models` / `GET /api/providers` | 模型清单 / 服务商健康 |
| `POST /api/route-preview` | 使用当前配置计算路由 |
| `POST /api/mask-preview` | 使用真实脱敏器计算预览 |
| `POST /api/agent-config` | 生成指向本机回环地址的客户端环境变量 |
| `GET /api/config` / `PUT /api/config` | 读取脱敏配置 / 原子保存并提示需要重启 |

管理错误统一为 `{ "code": "...", "params": {}, "request_id": "..." }`。Cookie 鉴权的写操作必须附带 `X-Baton-CSRF: 1`。

### 网关接口（配置了网关密钥时需携带）

- `POST /v1/chat/completions`
- `POST /v1/messages`
- `POST /v1beta/models/{model}:generateContent`
- `POST /v1beta/models/{model}:streamGenerateContent?alt=sse`
- `GET /v1/models`
- `GET /v1beta/models`
- `GET /healthz`（公开存活检查）

网关错误按入站协议返回对应结构（OpenAI / Anthropic / Gemini），并附带 `x-request-id`。

## 隐私规则

内嵌基线位于 `rules/privacy.json`，覆盖私钥块、Bearer 令牌、`sk-` API Key、GitHub Token、AWS Access Key、Google API Key、Slack Token、npm Token、邮箱地址。规则版本随控制台状态展示。

- 命中值在单次请求内存中替换为 `{{BATON_<KIND>_<nonce>_<seq>}}` 占位符；同一请求同值一致，响应与 SSE 流中还原
- 占位符映射有数量上限，超过上限返回 503 `MASKING_FAILED` 并失败关闭
- 外部规则必须符合 schema、版本与正则约束；加载失败记录告警并保留内嵌可信基线
- 支持规则首事件、跨 SSE 分片占位符还原

## 安全边界

- 默认仅监听回环地址；非回环监听要求管理令牌与网关密钥
- Host 校验防 DNS Rebinding；敏感路径校验 Origin 与 `Sec-Fetch-Site`；不启用宽松 CORS
- 全局安全响应头：CSP、`X-Content-Type-Options`、`Referrer-Policy`、`X-Frame-Options`
- 上游客户端禁用自动重定向，禁止将入站认证头转发到上游
- TLS 始终验证证书；自定义 CA 以合并根证书方式加载，不关闭验证
- 代理仅使用显式配置或 `BATON_PROXY`，失败不会回退为直连
- 请求体、响应体、并发数、日志、脱敏条目均有上限
- 日志与台账不记录请求/响应正文、认证头或密钥；错误消息不包含凭据

## 数据与迁移

当前 Baton 不存在既有运行时数据库；首版采用原子写入的版本化 JSON 台账（`<data_dir>/ledger.json`，schema v1，私密权限，损坏时回退备份并移走损坏文件），不引入 SQLite 或独立数据库服务。

- 设置保存前备份非旧版明文配置到 `config.json.bak`，通过临时文件 + 同步 + 原子替换写入
- 旧版配置在内存中兼容加载，不自动将明文凭据写入磁盘
- 用量与日志有界保留；请求日志仅包含安全元数据

## 打包与交付

### Desktop

发布清单 `release.manifest.json` 声明：

- `desktop-linux-x64`（`x86_64-unknown-linux-gnu`）
- `desktop-windows-x64`（`x86_64-pc-windows-msvc`）
- `desktop-macos-arm64`（`aarch64-apple-darwin`）

发布构建步骤：安装前端依赖并构建控制台 → `cargo build --release --locked --features desktop-ui --target <target>` → 打包原生二进制、`LICENSE`、`THIRD_PARTY_NOTICES.md`、`README.md`、`VERSION`、`config.example.json` 与 `scripts/` 安装/卸载脚本 → `accept-desktop.mjs` 在目标平台真实启动二进制并验证健康检查、静态资源、管理鉴权与状态接口。

客户端窗口使用系统 WebView：Windows 需要 WebView2 Runtime，macOS 使用系统 WebKit，Linux 需要 GTK 与 WebKitGTK。Linux 桌面构建与运行需在对应发行版准备 WebKitGTK 开发/运行组件；Docker 服务不启用客户端窗口。

解压归档后可直接用随包脚本安装/卸载（默认保留用户数据，`--purge-data` 显式清除）：

```text
node scripts/install-desktop.mjs --source <解压目录> [--install-dir <目录>] [--data-dir <目录>] [--config <配置文件>] [--autostart]
node scripts/uninstall-desktop.mjs [--install-dir <目录>] [--data-dir <目录>] [--purge-data]
node scripts/installer-wizard.mjs [--source <解压目录>] [--install-dir <目录>] [--data-dir <目录>] [--port <端口>] [--no-open]
```

`installer-wizard.mjs` 启动仅监听回环地址的本地网页安装向导（随机会话令牌、严格 CSP、仅接受 JSON POST），用默认浏览器完成安装/卸载与开机启动勾选；默认不修改数据目录，只有显式勾选才会清除数据。

安装脚本复制二进制并写入 `.baton-install.json` 清单；启用 `--autostart` 时调用已安装二进制的 `--install-autostart`。卸载脚本移除清单记录的二进制与开机启动项；仅当显式传入 `--purge-data` 且数据目录安全（非根目录、非用户主目录、不与安装目录重叠）时才删除数据目录。

本地执行（Windows 示例）：

```powershell
node scripts/build-desktop.mjs --target x86_64-pc-windows-msvc --version 0.1.0 --output-dir target/release-assets
node scripts/accept-desktop.mjs --target x86_64-pc-windows-msvc --version 0.1.0 --output-dir target/release-assets
```

### Docker

`Dockerfile` 多阶段构建：

1. Node 24.24.0 构建并验证 TypeScript 控制台
2. Rust 1.100.1 编译原生二进制并内嵌静态资源（支持 amd64 与 arm64 交叉编译）
3. Debian Bookworm slim 最小运行镜像，仅包含二进制、CA 证书与许可证文件，非 root（UID/GID 65534），内置 `baton healthcheck`

发布清单包含 `docker-linux-x64` 与 `docker-linux-arm64`，输出 OCI 归档 `Baton-linux-x64.oci` / `Baton-linux-arm64.oci`。

从仓库根目录手工构建示例：

```bash
docker buildx build --platform linux/amd64 -f projects/baton/Dockerfile -t baton:0.1.0 .
docker run --rm -p 8787:8787 \
  -e BATON_ADMIN_TOKEN=replace-with-a-long-admin-token \
  -e BATON_GATEWAY_KEY=replace-with-a-long-gateway-key \
  -e BATON_ALLOWED_HOSTS=localhost,127.0.0.1 \
  -v baton-data:/data \
  baton:0.1.0
```

容器内监听 `0.0.0.0:8787`，必须提供管理令牌与网关密钥，否则拒绝启动。

## 开发与验证

```powershell
cd projects/baton
node scripts/ci.mjs
```

`scripts/ci.mjs` 依次执行：隐私扫描、前端依赖检查、TypeScript 类型检查、控制台构建、控制台与工具链 Node 测试、Rust 全量测试。等价分项命令：

```powershell
cd projects/baton/web
npm run typecheck
npm run build
node --test tests/*.test.mjs
cd ..
cargo test --locked --all-targets
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

## 已知外部门禁与未完成验证

- **Docker 真实运行验证**：当前开发机未安装 Docker，`build-docker.mjs` 只完成脚本级测试；需要在具备 Docker Buildx 的环境或中央 Release 构建链执行 OCI 构建与容器实跑验收。
- **macOS 构建与签名/公证**：本地为 Windows，`desktop-macos-arm64` 需在 macOS runner 执行构建、验收及后续签名/公证；当前未取得签名凭据。
- **ClashEdge UI 借鉴**：控制台采用 ClashEdge Clear Edge 风格的紧凑布局、线框图标、Segmented 控件、状态核心与 Design Tokens 分层思路，并按 Baton 品牌色 `#2458CC` 与零框架 TypeScript 架构落地；不引入 Tauri、Mihomo、VPN 或代理业务代码。
- **中央公共 CI Rust 工具链**：中央 CI 已固定 `AW_RUST_VERSION=1.100.1`（`policies/dependency-versions.json` 的 `tool:rust`），Baton 的 Linux 中央 CI 已实际编译并运行 `cargo test --locked --all-targets`；Baton 发布的 `setup_rust: true` 与中央工具链一致。
- **系统凭据库**：已通过 `keyring` 接入 Windows Credential Manager、macOS Keychain 与 Linux Secret Service 后端；Windows 管理令牌、网关密钥与上游凭据三条链路已用真实 Credential Manager 验证（错误环境变量值被拒绝），macOS/Linux 后端仍待在对应平台实机验证。
- **Desktop 平台化能力**：已实现并验证同数据目录单实例文件锁（重复启动退出码 73）、用户主动启用的跨平台开机启动入口、随归档分发的安装/卸载脚本、更新器（校验暂存/事务替换/回滚与崩溃恢复/远程签名策略）、本地网页图形安装向导和跨平台系统托盘（Windows 实机启动；Linux 编译通过；macOS/Linux 实机交互待验证）；代码签名、公证与正式发布仍需外部凭据和中央发布门禁。

详细设计、审计与复用记录见 `docs/`。
