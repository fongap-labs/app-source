# 控制台与 UI 验收记录

## 信息架构（MECE）

侧栏保持平铺导航，不设分组标题；中文标签统一为 2 字，顺序为：`概览 → 上游 → 模型 → 路由 → 接入 → 隐私 → 观测 → 设置`（英文：Overview / Upstreams / Models / Routing / Access / Privacy / Insights / Settings）。页面按运行 → 网关 → 安全 → 观测 → 系统的逻辑顺序排列；每个页面只承担一个互斥职责，不在多个页面重复同一数据或操作：

| 页面 | 唯一职责 |
| --- | --- |
| 概览 | 当前运行状态、状态核心环、上游健康摘要与概览表格；不包含工具、详细统计或配置 |
| 上游 | 上游服务协议、调度权重/优先级、健康、配额、限流、冷却；不含客户端配置 |
| 模型 | 模型清单、显示名、别名映射、能力与可用上游 |
| 路由 | 确定性路由策略、模型路由检查与候选/拒绝原因 |
| 接入 | 网关地址、兼容端点、客户端 Agent 环境变量生成、会员与权益状态 |
| 隐私 | 脱敏规则状态与脱敏预览（请求离开本机前） |
| 观测 | 用量统计、上游用量、延迟趋势 Sparkline、有界请求日志（页标题“用量与日志”） |
| 设置 | 外观、语言、系统配置、配置来源与更新；不含业务统计、权益或重复的退出入口 |

顶栏不重复页面大标题、不显示分组标签，只保留全局操作（刷新、外观、语言、退出登录）；退出登录不在设置页重复。

## 组件与设计体系

- 单一前端方案：原生 TypeScript ES Modules + CSS 变量，无框架运行时；不引入 Vue/React/Element/Tailwind 等第二套体系。
- 桌面客户端：Windows/macOS/Linux 桌面归档启用 Tao + Wry 窗口壳，通过本机回环 HTTP 服务复用控制台与管理会话；窗口关闭隐藏到托盘，显式退出菜单结束进程；不启动系统浏览器。Docker 与无桌面构建不启用 WebView feature。
- UI 源码在三种桌面客户端与 Docker 间共享。桌面客户端使用启动时生成的短期内存能力令牌直接进入主界面；HTTP 根页面没有令牌时拒绝响应，浏览器登录端点关闭，管理写操作仍要求 CSRF 标记。Docker 构建保留浏览器登录与现有会话流程。
- WebView 导航限定在当前 Baton 回环服务来源，外部新窗口默认不创建；Docker 管理 API 继续使用同源会话与现有 CSRF 校验。
- 原生窗口初始尺寸及最小尺寸来自 Design Tokens，避免与控制台设计变量分叉。
- 单一视觉权威：`web/design/tokens.json`（品牌主色 `#2458CC`、浅色/深色语义色、字体、字号、间距、圆角、边框、布局断点、动效时长、阴影）。
- 构建脚本 `web/scripts/build.mjs`：从 Tokens 生成 CSS 变量与图标 SVG；拒绝 `styles.css` 中的字面量颜色；执行浅色/深色关键对比度校验（≥4.5:1）；编译 TS 到 `web/dist`；由 Rust `build.rs` 生成资源表并以 `include_bytes!` 内嵌。
- 依赖：TypeScript `7.0.2` 仅作为构建/类型检查开发依赖，生产包无 Node.js/前端服务运行时。
- ClashEdge 设计借鉴：参考 `akaspyrean/clashedge@52f30f8d421f09c848258a79fdfa9bda242145bc` 的 Clear Edge 设计体系，在零框架 TypeScript 架构中适配紧凑侧栏、线框图标、圆角/中性色 Token、状态核心环、Segmented 控件与延迟 Sparkline；品牌色保持 `#2458CC`，不引入 Tauri、Mihomo、VPN 或代理业务。

## 交互与无障碍

- 中文与英文词典键集及参数占位符一致（`web/tests/console.test.mjs` 校验）；页面支持 `?lang=zh-CN|en-US`、本地持久化及切换后重渲染。
- 状态不以颜色为唯一线索：徽章同时包含图形形状与文字（正常圆点、降级菱形、危险方形、中性横线等）。
- 键盘与焦点：登录表单自动聚焦、按钮/输入可见 `:focus-visible` 轮廓、导航切换聚焦 `<h1>`、`aria-current`、`aria-pressed`、`aria-live` 结果区域、`role="alert"` 错误提示。
- 响应式：侧栏在 960px 断点转为顶部导航，680px 断点单列布局；窄视口实测无水平溢出。
- 减少动效：`prefers-reduced-motion` 降级过渡与平滑滚动。
- 空/错/加载状态：无配置、无上游、无模型、无日志、未登录、CSRF、限流、脱敏失败、协议拒绝等均有本地化提示。
- 无后台轮询：仅在初始化、手动刷新、进入日志页、表单提交时发请求；控制台关闭/切走后无定时器请求。

## 验证证据

- `npm --prefix web run typecheck`：通过。
- `node web/scripts/build.mjs`：生成 TypeScript 模块、`app.css`、`icon.svg`、`logo.png`、`index.html`；对比度检查通过。
- `node --test web/tests/*.test.mjs`：10 个测试通过（键集/占位符、主题、格式化、品牌 Token、禁止旧运行时、归档与 Docker/Desktop 脚本、发布清单、Dockerfile 约束）。
- 真实浏览器（Edge/Chromium headless 与 OpenCode 浏览器）：登录 → 概览 → 隐私脱敏预览 → 路由预览 → 接入配置生成 → 设置主题/语言切换全部成功；新会话无控制台错误；截图保存在本地构建目录 `target/ui-*.png`（构建产物不入库）。
- 品牌标识：控制台与网页图标使用 `assets/branding/logo-512.png` 原图；Windows 应用图标 `assets/baton.ico` 使用附件提供的 256/48/32 PNG 尺寸。

## 未在本机完成的验收项

- Docker 内控制台实跑、macOS 桌面 WebView/浏览器打开流程、Linux 桌面发行版适配。
- 视觉回归基线尚未接入中央 CI 的自动截图对比；当前由构建期 Tokens 校验、DOM/浏览器交互检查与手工截图记录覆盖。
