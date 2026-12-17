# ai-deck

macOS 本地多 AI Agent 统一控制台。一个窗口加一个菜单栏图标，管 **Claude Code、Codex、Antigravity** 的用量、额度、账号、MCP、Skills、多模型工作流和共享记忆。

Tauri v2 · Rust · React 19 · TypeScript · Tailwind v4，Material 3 卡片风格，支持明暗主题。

## 功能

| 页面 | 能做什么 |
|---|---|
| 仪表盘 | 按 Agent / 账号 × 今日（按小时）/ 7 天 / 30 天 / 全部 / 自定义起止日期（单日按小时，多日按天），看 Token、请求、估算费用、缓存命中率、输出速度；趋势图与模型排行、模型速度、最近 53 周热力图，点一格看当天；各账号额度、重置时间和预计用完时间 |
| 额度 | 当前 5 小时 / 7 天窗口的推算限额（默认按 Token，可切按费用）和预计用完时间；按官方周期对比历史限额，自动标出提前重置、换模型、样本偏小等；点任意周期看消耗花在哪个仓库、哪个 worktree、哪些会话 |
| 账号 | 一个目录一个账号；每张卡片直接看额度和今日用量；添加或导入账号、配置默认模型与代理、重命名、在 Finder 中打开、打开会话、官方登录、复制启动命令和别名、账号变更提醒 |
| MCP | 一份模板写进三家，格式自动转换；支持粘贴 JSON 片段一键导入；开关点一下直接生效，可撤销；密钥默认打码；按 Agent、启用状态筛选和搜索 |
| Skills | 以 `~/.agents/skills` 为准；支持新增技能、在线编辑 `SKILL.md`、安全删除（移入废纸篓可撤销）；Claude 四态悬停说明，Codex / Antigravity 开关；软链一键修复 |
| 工作流 | 顶部统一设置 **主 / 次模型**（`~/.agents/model-roles.json`，支持一键对调与全局联动展开）；可视化管理多阶段流水线（`~/.agents/workflows/*.json`），每个节点可设跟随主/次模型或固定指定、开关跳过、调序、在线编辑关联 Prompt，并联动本地 Orca 定时任务与运行记录 |
| 记忆 | 共享记忆 `~/.agents/memory` 的搜索、分类、预览、编辑、新建、删除与一键在常驻/归档索引间切换；各 Agent 的全局指令文件（`CLAUDE.md`、`AGENTS.md`、`GEMINI.md`），可手动添加其它文件 |
| 设置 | 终端、启动目录、刷新间隔、开机自动启动、菜单栏显示内容（仅图标 / 今日 Token / 今日费用 / 跟随主模型额度 / 各家 5 小时）；实时额度同步；环境检查；操作历史（可按类型筛选）与撤销；自定义覆盖参考单价 |
| 菜单栏 | 左键弹出紧凑毛玻璃浮窗：今日 Token、费用和速度，当前活跃主力额度（闲置或过期账号自动折叠成单行）、当前主/次模型快捷入口；右键是「打开主窗口 / 立即刷新 / 退出」 |

快捷键：`⌘1–8` 切页，`⌘R` 立即刷新，`⌘F` 搜索当前页，`⌘S` 保存正在编辑的文档。

### 三家支持情况

| | Claude Code | Codex | Antigravity |
|---|---|---|---|
| 用量来源 | `projects/**/*.jsonl` | `sessions/**/rollout-*.jsonl` | `brain/*/…/transcript.jsonl` |
| 额度来源 | 终端状态栏同步，未开启时用本地缓存 | 会话日志里的 `rate_limits` | 官方命令 `agy usage --json`，每 10 分钟自动（本机半小时没用过时放慢到 30 分钟）或仅手动 |
| 多账号 | `CLAUDE_CONFIG_DIR` | `CODEX_HOME` | 只显示本机账号 |
| MCP 写入 | 官方 `claude mcp` 命令 | `config.toml` | `mcp_config.json`，SSE 经 `mcp-remote` 转接 |
| Skill 开关 | `skillOverrides` | 软链 + `[[skills.config]]` | 软链 + `skills.json` 排除名单 |

费用按公开 API 价估算，**不是实际账单**；没有公开单价的模型不计费用，会单独标出。已被 Agent 自己清理掉的日志无法补回。

### 限额怎么推算

官方只给已用百分比，不给总额。ai-deck 把每次读到的百分比存成采样，再和本机消耗对上：

- **按官方周期分**：重置时间相差 10 分钟以内算同一个周期，窗口起点是重置时间往前推 5 小时或 7 天，不按自然周。
- **推算限额** = 周期内本机消耗 ÷ 最多用到的百分比。不到 5% 不推算，5%–15% 标「样本偏小」。不占官方额度的第三方模型（例如 Codex 里的 `deepseek-*`）不计入。
- **1 周 ≈ 几个 5 小时窗口**：只用两种官方百分比算，不受单价和漏记日志影响。
- **预计用完**：5 小时窗口看最近一小时的速度，7 天窗口看本周期平均速度；用量不到 10% 不预估。
- Codex 的历史采样来自本机会话日志；Claude 从状态栏快照、本地缓存和日志里「额度已用完」的提示积累；Antigravity 从每次 `agy usage` 积累。

推算值按公开 API 单价折算，在网页或别的电脑上也用了额度时会偏低，只适合看变化，不是官方公布的数字。

### 输出速度怎么算

日志里没有现成的速度，只用能确认起止时间的单步回复推算：输出不少于 1000 Token，且最多调用一个工具。耗时包含首字等待，所以一律显示为下界 `≥X token/秒`；没有可靠样本的显示 `—`。

| | 开始 | 结束 |
|---|---|---|
| Claude Code | `requestRef` 对应的 `api-request` 时间 | 最后一个内容块写完 |
| Codex | 用户消息或工具结果写入 | `token_usage_record` 之前最后一段输出（老版本日志没有这个记录，不计时） |
| Antigravity | 回复步骤的 `created_at` | 下一个工具步骤的 `created_at`；时间只到秒，按多 1 秒算 |

## 开发与打包

需要 macOS、Xcode Command Line Tools、Node 22+、pnpm 和 Rust stable。

```sh
export PATH="$HOME/.cargo/bin:$PATH"   # rustup 没写进 shell 配置时需要
pnpm install

pnpm tauri dev                 # 开发启动
pnpm tauri build --debug       # 调试包：src-tauri/target/debug/bundle/macos/ai-deck.app
pnpm tauri build               # 正式包：src-tauri/target/release/bundle/macos/ai-deck.app
open src-tauri/target/release/bundle/macos/ai-deck.app
```

安装包没有做 Apple Developer 签名与公证；直接从 GitHub Releases 下载 `.dmg` 拖入「应用程序」后，如遇系统拦截，在终端执行一次放行即可：

```sh
xattr -cr /Applications/ai-deck.app
```

```sh
pnpm typecheck && pnpm build
(cd src-tauri && cargo test)
# 只读扫描本机真实日志，结果写到指定的临时目录；目录里会有 MCP 明文配置，看完请删
(cd src-tauri && cargo run --release --example smoke -- /tmp/ai-deck-smoke)
```

## 安全边界

- 不读 Keychain，不保存或转发 OAuth token，不做本地转发网关，不自动切号，不改官方 CLI。
- 应用自己不发任何外网请求，也没有引入 HTTP 客户端。检查本地代理时只连本机回环地址的端口。
- 不保存对话正文，只存 token 数、耗时、模型、时间、会话标识，以及会话所在的仓库和 worktree 名。
- 开机自启只写一个 `~/Library/LaunchAgents/dev.aideck.desktop.plist`，关掉开关就删除。
- 仅通过官方 `agy usage` 查询 Antigravity 额度（可在设置中改为仅手动），其余全部纯本地。这个命令每次会在 `~/.gemini/antigravity-cli/log` 留一个小日志。
- 改配置一律自动备份、原子写入，未知字段原样保留；可在提示里或「设置 → 操作历史」撤销，保留最近 200 份。MCP 和技能开关直接生效，其余重操作先确认，弹窗里可展开看具体改动。
- 生成改动后文件又被别的程序改过时拒绝写入，需要再操作一次。
- 编辑记忆和指令文件时，如果文件已被别的程序改过，会先给出差异，由你决定重新载入还是以自己的版本为准。
- 账号用官方环境变量隔离，只对新开的会话生效。Team 账号只能由被分配的人使用。

应用数据在 `~/Library/Application Support/ai-deck/`，目录权限 700。其中 **`mcp-catalog.json` 和 `backups/` 含明文内容**（MCP 密钥，以及改动前的记忆和指令原文），不要同步或分享。想改单价，在这里放一个与 `src-tauri/src/usage/pricing.json` 同结构的 `pricing.json`，按模型覆盖。

## 架构

```
src/
├── components/        Material 3 原语（ui/）、安全 Markdown 预览（markdown/）
├── features/          dashboard · quota · seats · mcp · skills · workflows · memory · settings · tray，各自带 api.ts
└── lib/               IPC、共享状态、导航与草稿拦截、主题、格式化
src-tauri/src/
├── core/              能力 Trait 与 AgentRegistry
├── agents/            claude · codex · antigravity，各自实现能力
├── usage/ quota/ skills/ mcp/ workflows/ memory/ seats/ health/ settings/ tray/
└── infra/             路径、打码、diff、事务写入（预览 → 备份 → 原子写 → 还原）
```

- 领域模块只依赖 `core` 里的 Trait，不认识具体 Agent。某家没装或配置损坏，只影响它自己那一列。
- 新增一个 Agent：在 `agents/` 下实现需要的 Trait，再到 `core/registry.rs` 注册；不支持的能力返回 `None`。
- 日志按「文件大小 + 修改时间 + 偏移」增量读取，按请求去重后写入 SQLite。
