# 安全与隐私验证记录

## 已实现控制

| 风险面 | 控制措施 | 自动化证据 |
| --- | --- | --- |
| 管理接口未授权 | 管理令牌登录换随机 256-bit 会话；HttpOnly + SameSite=Strict；无令牌/错误令牌 401；管理凭据与网关密钥分离；登录失败限速 | `server_security::admin_requires_authentication_and_csrf_for_cookie_mutations`、`gateway_authentication_is_separate_from_admin` |
| CSRF / 跨站 | Cookie 写操作要求 `X-Baton-CSRF: 1`；Origin 必须与 Host 同源；`Sec-Fetch-Site` 拒绝跨站；不启用宽松 CORS | 同上、`host_and_origin_validation_reject_rebinding_and_cross_site` |
| DNS Rebinding | 所有请求校验 Host 属于允许列表；非回环监听必须显式配置管理令牌与网关密钥 | `host_and_origin_validation_reject_rebinding_and_cross_site`、`server_security` 真实 HTTP 测试 |
| XSS / 静态资源 | 严格 CSP（无 inline/unsafe-inline）、`nosniff`、`X-Frame-Options: DENY`、`Referrer-Policy: no-referrer`；控制台不使用 `innerHTML` 注入不可信数据；仅静态受控 SVG 模板在构建产物中 | `static_console_is_served_with_csp_and_agent_config_uses_loopback`、`web/tests/console.test.mjs` |
| 凭据泄漏 | 配置仅保存 `key_env`/`key_file`/`keyring_service`+`keyring_account` 引用；含 `secret/token/key/auth/cookie` 的自定义头上限拒绝；状态/日志/错误不包含令牌、密钥、代理账号或上游 URL | `config_validation_fails_closed`、`keyring_credentials_validate_pairing_and_exclusivity`、`upstream_request_headers_do_not_leak_secret_into_logs`、`multiple_accounts_rotate_on_auth_failure_and_circuit_breaker_opens` |
| 系统凭据库 | 管理令牌、网关密钥与上游凭据支持从系统凭据库读取；配置层强制每组凭据来源互斥（env/file/keyring 三选一）、服务/账号成对校验、控制字符/空值拒绝；上游 keyring 在启动时预检并缓存于进程内，失败即拒绝启动，运行期不再重复阻塞读取；显式配置的网关密钥来源若解析不出可用密钥则失败关闭 | `keyring_credentials_validate_pairing_and_exclusivity`；Windows Credential Manager 实机验证管理登录、网关鉴权、上游 Authorization 注入，错误环境变量值均被拒绝，缺失凭据启动返回 `CONFIG_SECRET_ERROR` |
| 隐私脱敏 | 内嵌规则基线 + 外部规则校验/失败回退；单请求随机 nonce 占位符；容量上限失败关闭；非流式/SSE（含跨分片占位符）还原；预览不返回原文 | `masking_round_trips_and_hides_original_values`、`capacity_is_bounded_fail_closed`、`invalid_external_rules_fall_back_to_baseline`、`streaming_unmasks_split_placeholders`、`streaming_sse_unmasks_split_placeholders_and_records_usage` |
| TLS 验证 | Reqwest/rustls 默认根证书验证；仅通过 `add_root_certificate` 合并自定义 CA，从不关闭验证；无重定向跟随 | `custom_ca_is_trusted_and_untrusted_self_signed_tls_is_rejected`（自签 CA 可信通过、未配置 CA 拒绝） |
| 代理安全 | 仅显式配置 `BATON_PROXY`/`network.proxy`；支持 HTTP Basic 代理认证；代理失败不回退直连；状态不暴露代理 URL/凭据 | `explicit_http_proxy_is_used_with_basic_auth` |
| 请求边界 | 请求体上限 1 MiB（可配）、响应体上限 16 MiB（可配）、SSE 事件缓冲上限、并发信号量（`max_concurrent_requests`，超限返回 503 `SERVER_BUSY`）、HTML/JSON 响应 `Cache-Control: no-store` | `server_security`、`concurrency_limit_rejects_excess_requests_and_releases_after_completion`、`rate_limit_prevents_extra_upstream_requests`、`structured_method_not_allowed_errors_are_protocol_specific` |
| 取消与资源释放 | SSE 下游断开触发 `tx.closed()`，drop 上游响应流；记录取消计数；流式空闲超时与整体尝试超时；有界日志/脱敏容量 | `client_disconnect_cancels_upstream_stream`、`streaming_sse_unmasks_split_placeholders_and_records_usage` |
| 存储完整性 | 原子临时文件 + `sync_all` + rename；私密目录/文件权限；写入前校验大小；台账损坏时回退备份并移走损坏文件；配置保存前备份（旧版含明文凭据的配置不自动复制备份） | `config_save_creates_backup`、`session_status_and_config_api_are_bounded_and_backed_up` |
| 协议流完整性 | SSE 事件分帧支持 CRLF/LF；终端事件校验（OpenAI `[DONE]`、Anthropic `message_stop`、Gemini `finishReason`）；首事件后不重放；中途失败发送协议错误事件并记录错误码；跨协议流转换有状态、无静默截断 | `streaming_sse_unmasks_split_placeholders_and_records_usage`、`cross_protocol_streaming_openai_inbound_from_anthropic_upstream`、`cross_protocol_streaming_anthropic_inbound_from_openai_upstream_with_tools`、`cross_protocol_streaming_gemini_inbound_from_openai_upstream` |
| 更新器完整性 | 借鉴 ClashEdge 更新策略：远程清单 Minisign 验签（内置公钥）与 Release URL 前缀白名单；已见最高版本回滚拒绝；清单严格 schema/版本/平台键/SHA-256 校验；制品流式大小限制与先校验后落盘；`apply` 安全解析 zip/tar.gz（路径、条目数、大小上限）、校验归档 VERSION、替换前写事务日志、崩溃恢复优先新文件或旧备份，且不触碰数据目录 | `tests/update.rs`（清单失败关闭、回滚与验签/前缀校验、校验下载、篡改与目标存在拒绝）、`tests/update_apply.rs`（zip/tar.gz 替换、版本/校验失败关闭、回滚拒绝、崩溃恢复） |
| 安装向导本地服务 | 仅绑定回环地址；随机会话令牌校验页面与 API；严格 CSP（nonce、禁止外链/框架）；仅接受 application/json 且限制请求体大小；安装/卸载复用同一逻辑，默认保留数据，清除需显式勾选 | `web/tests/wizard.test.mjs` |

## 执行证据

- `cargo test --locked --all-targets`：Rust 集成测试全部通过（配置/隐私、路由/协议、网络/TLS/代理、管理安全、网关转发/流式/取消/多账号/熔断/限流、方法错误）。
- `node --test web/tests/*.test.mjs`：10 个 Node 测试通过（i18n 键集与占位符一致、主题/格式化、品牌 Token、构建产物无 Tauri/Mihomo/Electron 引用、归档与 Docker/Desktop 脚本、发布清单、Dockerfile 非 root 多阶段）。
- `node scripts/accept-desktop.mjs --target x86_64-pc-windows-msvc --version 0.1.0 --output-dir target/release-assets`：Windows 原生归档解包后真实启动二进制，验证 `/healthz`、`/`、`/app.js`、`/app.css`、`/icon.svg` 品牌色、未授权 `/api/state` 401、管理登录 Cookie、状态版本、网关密钥校验。
- 真实浏览器（Chromium / Edge）与 DOM 快照验证：未授权显示登录页；登录后概览、隐私脱敏预览、路由预览、接入页 Agent 配置、用量与日志（含延迟 Sparkline）、设置页主题/语言切换均正常；平铺侧栏顺序为概览/上游/模型/路由/接入/隐私/观测/设置；新会话加载无控制台错误（登录前通过 `GET /api/session` 检测状态返回 200）；窄视口（320–488px）与桌面 1440px 均无水平溢出。真实截图保存在本地构建目录 `target/ui-login.png`、`ui-overview.png`、`ui-access.png`、`ui-observability.png`、`ui-privacy.png`、`ui-settings.png`（构建产物不入库）。

## 尚未取得真实环境证据的项目

- Docker 镜像实机构建与容器运行（当前机器无 Docker）：脚本与 Dockerfile 静态/模拟测试已通过，需在 Docker Buildx 环境执行 `docker-linux-x64` / `docker-linux-arm64` 实际构建与容器验收。
- macOS 构建、签名、公证与 Gatekeeper 检查（需 macOS runner 与中央签名凭据）。
- Linux Desktop 实机运行与浏览器控制台打开流程。
- 系统凭据库的 macOS Keychain 与 Linux Secret Service 后端：已接入 `keyring` 并完成 Windows Credential Manager 真实运行验证；macOS/Linux 需在对应平台实机验证。
- 本地网络代理不支持系统代理自动探测；当前仅显式配置代理（`BATON_PROXY`/`network.proxy`）。
