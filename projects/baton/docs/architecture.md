# Baton 架构与实施决策

## 总体结构

Baton 采用单一 Cargo package 与单一生产进程，不引入微服务、独立数据库服务、跨仓 SDK 或插件框架。

```text
projects/baton/
├── Cargo.toml / Cargo.lock / build.rs
├── src/
│   ├── main.rs              CLI、生命周期、healthcheck
│   ├── app.rs               AppState、会话、令牌、持久化状态
│   ├── config/              版本化配置、校验、凭据引用解析、旧版配置迁移
│   ├── core/                协议 IR、确定性路由、熔断/限流/账号状态
│   ├── forward/             上游 HTTP 客户端、代理/TLS、SSE 与跨协议流式转换
│   ├── privacy/             规则引擎、可逆脱敏、流式占位符还原
│   ├── storage/             原子写入、台账、备份恢复
│   └── server/              入站 HTTP、管理 API、网关、安全中间件、内嵌静态资源
├── rules/privacy.json       编译期内嵌隐私规则基线
├── web/                     TypeScript 控制台、Design Tokens、构建与测试
├── scripts/                 CI、隐私扫描、Desktop/Docker 构建与验收
├── tests/                   Rust 集成测试
├── Dockerfile
├── config.example.json
└── release.manifest.json
```

## 已锁定技术决策

| 决策项 | 结果 | 依据 |
| --- | --- | --- |
| 网关内核 | Rust 2024，单一 `baton` crate/bin | v4.2 唯一权威内核；当前规模不需要拆分 crate |
| HTTP 服务 | Axum 0.8 + Tokio 1.55 | 与 Rust 1.100.1 工具链兼容，内嵌资源与流式响应支持成熟 |
| 上游客户端 | Reqwest 0.12 + rustls（ring provider） | 统一连接池、流式 body、SOCKS/HTTP 代理、自定义 CA、禁用重定向 |
| 前端框架 | 零框架原生 TypeScript 模块 + CSS Design Tokens | 保持单一前端体系；借鉴 ClashEdge Clear Edge 的紧凑界面、控件与 Token 分层，但采用 Baton 自有实现与品牌 `#005A9C` |
| 桌面客户端窗口 | Tao + Wry 系统 WebView（`desktop-ui` feature） | 提供独立桌面窗口而不启动外部浏览器；窗口只允许导航到当前本机回环服务；桌面构建启用，Docker 构建不启用 |
| 令牌 | `web/design/tokens.json` 单一来源 | 生成 CSS 变量、校验品牌 `#005A9C` 与对比度；控制台禁止字面量颜色 |
| 控制台内嵌 | Rust `build.rs` 生成资源表并 `include_bytes!` | 生产无 Node.js/pnpm/静态服务依赖 |
| 凭据来源 | 环境变量、受控密钥文件（Docker Secrets 兼容）或系统凭据库（Windows Credential Manager / macOS Keychain / Linux Secret Service） | 配置与序列化中无明文密钥；密钥头字段在配置层被拒绝；每组引用三选一互斥且凭据库服务/账号成对校验；启动期预检上游 keyring 并缓存于进程内，避免请求路径同步访问系统凭据库 |
| 存储 | 版本化 JSON 台账 + 原子私密写入 + 备份 | 现有 Baton 无运行时数据库；请求日志仅元数据且严格有界；避免为形式引入 SQLite |
| 隐私规则 | `rules/privacy.json` 编译期内嵌；外部文件可覆盖；失败回退基线 | 单一权威、版本化、可验证；脱敏容量上限失败关闭 |
| 代理/TLS | 仅显式代理，TLS 始终校验，自定义 CA 合并根证书 | 禁用自动重定向；代理失败不回退直连 |
| 协议矩阵 | OpenAI / Anthropic / Gemini 三个方向同协议透传 + 跨协议转换（含流式） | 相同协议保留未知原生字段；跨协议未知/不可无损字段显式拒绝 |
| 管理权限 | 管理令牌登录 → HttpOnly SameSite=Strict 会话 Cookie；与网关密钥分离 | REST 管理 API、Cookie 写操作 CSRF 标记、Bearer 直连支持 |
| 交付 | Desktop 原生二进制归档（Win/Linux/macOS）+ Docker OCI（amd64/arm64） | `release.manifest.json` 声明，`setup_rust: true` 用于编出原生内核 |
| 版本 | 源码占位 `0.0.0`，发布版本由中央 `requested_version` 注入 | 源码不固定发布版本号；`--version` 传入 `BATON_VERSION`，由 `build.rs` 编入二进制，`VERSION` 写入产物，Dockerfile 同样接收 `ARG BATON_VERSION` |

## P0 复用决策摘要

| 来源 | 决策 | 说明 |
| --- | --- | --- |
| Baton 现有实现 | KEEP（功能语义）/ 迁移（内核） | 保留会员权益、模型路由、故障回退、会话脱敏、Agent 接入、控制台操作语义与旧配置兼容 |
| `fongap-labs/delta` main `648d4a0b...` | REFERENCE_ONLY | 借鉴取消/SSE 帧/SSRF 防护/原子私有写/进程生命周期模式；不引入 Agent 内核、Tauri、SQLite 捆绑重型依赖或审批/沙箱系统 |
| `fongap-labs/ai-gateway` main `99c00378...` | REFERENCE_ONLY | 参考协议矩阵、错误归一、重试预算与测试向量；排除 Cloudflare Worker/D1/KV/Service Binding 架构 |
| `yetone/magpie@9758cb0e...`（MIT） | REFERENCE_ONLY | 参考产品路由/故障/隐私/代理经验；未复制 Go 源码 |
| `akaspyrean/clashedge@52f30f8d...`（GPL-3.0-only） | ADAPT | 借鉴 Clear Edge 紧凑布局、线框图标、状态核心、Sparkline、Segmented 控件与 Token 分层，按 Baton `#005A9C` 品牌与零框架 TypeScript 架构适配；不引入 Tauri/Mihomo/VPN 业务 |
| `action-worker` main `32b67fa8...` | KEEP / 接入 | 复用发布契约、app-source grants、runner profiles；中央 CI 固定 Rust 1.100.1 并实际编译/测试 Baton |

## 协议实现说明

- 同协议请求与响应原始 JSON 透传，仅按 `model_map` 改写模型名；未知字段与原生扩展字段完整保留。
- 跨协议使用 `CanonicalRequest` / `CanonicalResponse` IR；严格检查不支持字段，避免静默丢弃结构化输出、工具、推理等语义。
- 流式转换通过 `StreamConverter` 将上游 SSE 事件解析为增量并编码为入站协议事件；首事件/首块按状态提交，终端事件校验防止截断流被当作成功。
- 客户端断开时下行流被丢弃，出站任务 `tx.closed()` 触发并 drop 上游连接/响应流，记录取消计数与受限错误码。
- 上游 4xx（非 429/401/402/403/404/408）直接返回或归一化为入站协议错误，不盲目故障切换；429/5xx/网络/超时进入有限尝试与熔断冷却。

## 交付与环境说明

- Desktop 归档包含原生二进制、README、LICENSE、第三方声明、版本与配置示例；`accept-desktop.mjs` 在目标平台实际启动二进制并验证健康、静态资源、鉴权与状态接口。
- Docker 多阶段：Node 构建静态资源 → Rust 交叉编译（`TARGETARCH=arm64` 使用 `aarch64-linux-gnu-gcc`）→ Debian slim 非 root 运行；不包含 Node/Cargo/源码。
- 当前缺少本机 Docker、macOS 签名/公证凭据及中央公共 CI 固定 Rust 工具链；这些属于外部环境门禁，文档与任务记录如实标记，未伪造验证结果。
