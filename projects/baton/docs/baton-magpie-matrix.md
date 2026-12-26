# Magpie 订阅能力与授权核查矩阵（T301）

参考：`yetone/magpie` @ `1f112fdb0424bec6548075edea1aa0452fdc2825`（MIT，与 Baton MIT 兼容；仅参考设计、授权流程与测试场景，未复制 Go 源码）。

| 服务商 | 授权方式 | 凭据刷新 | 额度查询 | Baton 可实施性 |
| --- | --- | --- | --- | --- |
| ChatGPT / Codex（Sign in with ChatGPT，SIWC） | OAuth 2.0 + PKCE，动态客户端注册 `client_id=dynamic_agent_client`，`ext_agent_host_id` 稳定主机标识，回环回调 `/auth/callback`，scope 含 `chatgpt.tokens.use.direct` | `refresh_token` 在 `https://auth.openai.com/api/accounts/oauth/token` 轮换 | OpenAI 公开 API 不提供官方剩余额度字段（仅 `chatgpt.com/settings/usage` 页面）→ 统一显示“暂不可用”，不估算 | **PASS**：真实官方授权、ID Token/JWKS 校验、模型发现、Responses/Chat 真实调用、刷新/失效/退出 |
| ChatGPT / Codex CLI | OAuth PKCE `client_id=app_EMoamEEZ73f0CkXaXp7hrann`，回调 `127.0.0.1:1455`，Codex 后端 `/backend-api/codex/models`、`/responses` | `auth.openai.com/oauth/token` 轮换并写回 Codex 凭据存储 | `/backend-api/wham/usage`（非公开后端接口） | PARTIAL：由 SIWC 覆盖同一 ChatGPT 会员权益；不直接复用 Codex 私有后端协议 |
| Claude（Claude Code） | Claude Code 自身浏览器 OAuth，凭据保存在其目录或 macOS Keychain | Claude Code 自行刷新 | Claude 用量接口 | **BLOCKED**：缺少独立第三方浏览器 OAuth 客户端注册；读取代理会话凭据超出 Baton 边界 |
| Gemini CLI / Google | Google OAuth + Cloud Code 项目 | Google `oauth2.googleapis.com/token` | Cloud Code 配额接口 | **BLOCKED**：需 Google OAuth 客户端注册与 Cloud Code 项目授权 |
| GitHub Copilot | GitHub Device Flow（`github.com/login/device/code`）+ token 交换 | 短期 token 重新交换 | GitHub 用量接口 | **BLOCKED**：需验证 Copilot CLI 客户端注册范围与使用条款 |
| 其他 Magpie 插件账号 | 插件各自授权 | 各异 | 各异 | **BLOCKED**：插件市场暂不引入 |

## 实施约束

- 凭据仅存系统凭据库（Desktop）或受保护私有文件，配置文件与日志只存引用和非敏感元数据。
- 不将静态 `entitlements.member.status` 字段视为真实会员授权；不将普通 API Key 冒充会员权益。
- 上游未提供官方额度数据时显示“暂不可用”，不估算、不伪造。
