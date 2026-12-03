# 更新日志

本文件记录面向用户的变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)。

## 0.6.7 — 最终确认：免费池限流

### 修复

- 再次实测：OpenCode CLI 本身也返回 `429` 与 `retryAfterMs`，证明 0.6.6
  的「仅客户端」判断错误；已改回「共享免费池限流」。
- 429 恢复提示保留 `retryAfterMs` 换算；OpenCode 客户端同样受限。
- 停止继续请求 OpenCode 免费池，避免进一步消耗额度。

### 版本

- 版本号 0.6.7。

## 0.6.6 — 修正 OpenCode 免费模型的判断

### 修复

- 实测同一分钟 OpenCode CLI 成功、公共 HTTP（含 Bun/curl/完全相同的
  headers 与 public key）返回 429，因此 0.6.5 的「按 IP 限流、等待恢复」
  结论是错的；已改回「免费通道仅对 OpenCode 客户端开放」。
- 移除误导性的恢复时间提示。
- 模型菜单继续标注「仅 OpenCode 客户端」。

### 版本

- 版本号 0.6.6。

## 0.6.5 — 显示 OpenCode 免费池恢复时间

### 修复

- OpenCode `429` 会解析 `retryAfterMs`，显示「约 N 小时后恢复」，不再笼统提示稍后重试。
- 修正 0.6.4 的错误说明：免费池是按 IP 共享限流，不是仅限 OpenCode 客户端。
- 模型菜单标注「免费（限流）」；`/usage` 与 `/doctor` 同步说明。

### 版本

- 版本号 0.6.5。

## 0.6.4 — 说明 OpenCode 免费通道限制

### 修复

- 明确 OpenCode 免费模型仅对 OpenCode 客户端开放；第三方直连会返回 `429`，
  不再显示「稍后重试即可」这类误导信息。
- 模型菜单中 OpenCode 免费项标注「仅 OpenCode 客户端」。
- `401` / `429` 错误保持中文，不再出现 OpenCode Go 提示。

### 版本

- 版本号 0.6.4。

## 0.6.3 — 真正移除重复的 OpenCode 提示

### 修复

- 请求失败后只保留一条 OpenCode 错误，不再追加第二条「OpenCode 免费模型提示」。
- 版本号 0.6.3。

## 0.6.2 — OpenCode 免费额度提示中文化

### 修复

- OpenCode `401` / `429` 错误不再显示英文原始响应与「OpenCode Go」提示，
  统一输出中文：鉴权失败 / 免费额度暂时用尽、稍后重试。
- 移除请求失败后重复追加的 OpenCode 提示，错误信息只出现一次。

### 版本

- 版本号 0.6.2。

## 0.6.1 — OpenCode 免费模型无需注册/密钥

### 修复

- OpenCode 免费模型默认使用公共 Key `public`，不再要求 `OPENCODE_API_KEY`；
  修复此前发送空 `Authorization` 导致的 `401 authentication_error`。
- 未配置密钥时不再提示注册或 OpenCode Go；`429` 仅表示共享免费额度
  暂时用尽，稍后重试即可。
- API 客户端只在密钥非空时发送 `Authorization`，无鉴权的本地
  OpenAI 兼容网关也能直接使用。
- `OPENCODE_API_KEY` 仍可选：配置后覆盖公共访问，使用自己的 Console 密钥。

### 版本

- 版本号 0.6.1。

## 0.6.0 — 全中文界面

### 变更

- 欢迎语、提示、输入占位符、活动状态、页脚、帮助标题、权限徽标全部改为中文。
- 权限模式显示名改为「默认模式 / 自动接受编辑 / 计划模式 / 跳过权限确认」；
  配置文件里的 `default` / `acceptEdits` / `plan` / `bypassPermissions` 仍保持兼容。
- `/status`、`/usage`、`/context`、`/config`、`/doctor`、`/permissions`、`/todos`
  的输出标签全部中文化；原 Token 计数统一显示为「词元」，单位为「千 / 万」。
- 平台名改为「macOS（ARM64）」「Linux（x86_64）」「Termux（Android / ARM64）」等中文格式。
- WebFetch 输出、钩子原因、任务状态等内部展示文案中文化。
- 文档、README 与截图同步更新。

### 版本

- 版本号 0.6.0。

## 0.5.1 — `/` 菜单显示完整命令列表

### 修复

- 命令补全不再硬截断为 8 条：返回全部斜杠命令，按终端高度显示，
  至少保留 3 行转录区。
- 放不下时底部显示 `1-29 / 31  ↑↓ 滚动` 计数提示，`PageUp/PageDown`
  可快速移动选择。
- 文件 `@` 补全仍限制 8 条，避免大仓库刷屏。
- 截图与文档更新。

### 变更

- 版本号 0.5.1。

## 0.5.0 — DeepSeek 全系 + OpenCode 免费模型

### 新增

- 新增模型目录 `src/models.rs`：DeepSeek 官方/legacy 模型与 OpenCode 免费模型；
  `/model` 菜单按 provider 分组展示，选中后自动切换 base URL 与 Key。
- DeepSeek：`deepseek-v4-pro`、`deepseek-flash`（V4.1-Flash），以及
  `deepseek-v4-flash`、`deepseek-v4-flash-vision-exp`、`deepseek-chat`、
  `deepseek-reasoner` 兼容名。
- OpenCode 免费：`deepseek-v4.1-flash-free`、`big-pickle`、`mimo-v2.6-flash-free`、
  `nemotron-3.5-lightning-free`、`nemotron-3.5-super-vl-free`、`flint-40b-free`、
  `hy4-flash-free`、`seaglass-alpha-free`、`iceman-free`、`beam-free`。
- 支持短别名：`/model flash`、`/model pro`、`/model big-pickle`；
  免费模型费用显示为 0。
- 新增配置 `opencodeApiKey` 与环境变量 `OPENCODE_API_KEY`；
  OpenCode 请求固定走 `https://opencode.ai/inference/openai/v1`。
- `/status`、`/usage` 显示 provider 与端点；OpenCode 429/401 时给出
  Key / OpenCode Go 提示。

### 变更

- 版本号 0.5.0。

## 0.4.1 — 选择菜单与补全修复

### 修复

- `/model`、`/theme`、`/agent`、`/mode` 不带参数时打开交互选择菜单
  （↑/↓ 选择、Enter 确认、Esc 取消），不再把 `[模型名]` 等占位符当成真实参数。
- 补全菜单只插入命令名；参数提示移到描述列，输入框不会再被填入 `[参数]`。
- `/model` 拒绝包含 `[` / `]` 的占位符值，并提示从菜单选择或输入真实模型名。
- `/model` 菜单末尾新增「自定义…」，选中后回到输入框填写任意值。

### 变更

- 版本号 0.4.1。

## 0.4.0 — 无护栏进攻性安全作业框架

### 变更

- **默认无护栏**：未显式配置 `defaultMode` 时使用 `bypassPermissions`；
  工具目录追加文件系统根目录，`Read`/`Write`/`Glob`/`Grep` 可访问工作目录之外；
  `Bash` 子进程继承完整环境变量。
- 新增顶层配置 `guardrails`（默认 `false`）。设为 `true` 时恢复
  `default` 权限模式与路径沙箱；显式 `defaultMode` 永远优先。
- 移除仓库默认的 `deny` 规则（`rm -rf`、`.env`、`sudo` 等）；规则机制保留，
  默认列表为空。
- 系统提示词与内置命令去掉授权前置条件/拒绝逻辑，改为中性的红队执行风格。
- 项目命令 `/recon` `/audit` `/report` `/triage` `/exploit-review` 去掉授权门槛，
  `/exploit-review` 改为评估 PoC 的可靠性、影响面与证据质量。
- 权限弹窗文案从「需要授权」改为「需要确认」；仅在非 bypass 模式下出现。
- `SECURITY.md` 改写为操作安全说明，不再包含强制授权检查。
- Termux 示例配置去掉默认 deny 列表。
- 版本号 0.4.0。

## 0.3.0 — 斜杠命令对齐 Claude Code

### 变更

- `/` 菜单改为 Claude Code 的命令集：同名命令、同样的别名与隐藏命令行为。
  新增 `/add-dir`、`/bug`、`/context`、`/diff`、`/plan`、`/recap`、
  `/release-notes`、`/rename`、`/review`、`/security-review`、`/statusline`、
  `/tasks`、`/terminal-setup`、`/todos`、`/usage`。
- 别名：`/new` `/reset` → `/clear`，`/quit` → `/exit`，`/continue` → `/resume`，
  `/allowed-tools` → `/permissions`，`/code-review` → `/review`，
  `/cost` `/stats` → `/usage`，`/checkup` → `/doctor`，`?` → `/help`。
- `/cost` 迁移为 `/usage`（增加会话时长与账户余额查询）；`/quit` 迁移为 `/exit`。
- `/mode`、`/agent`、`/tools` 改为隐藏扩展：不出现在菜单，完整输入仍可执行。
- `/plan [任务]` 直接进入 plan 模式；`/review` 与 `/security-review` 将当前
  `git diff` 交给只读工具集做审查；`/recap` 异步生成一句话摘要。
- `/config` 支持 `key=value`（model/theme/agent/maxTurns/permissionMode）。
- 帮助面板只显示菜单可见命令；`/help` 仍可滚动查看快捷键。
- 版本号 0.3.0。

## 0.2.1 — Termux / Android 支持

### 新增

- **Termux（Android）支持**：
  - 依赖改用纯 Rust TLS（reqwest + rustls），移除 OpenSSL，Termux 内无需
    `libssl-dev` 即可编译。
  - 平台检测（`TERMUX_VERSION` / `PREFIX`）：Termux 下默认关闭鼠标捕获，
    避免触摸选择文本误触；`F2` / `--mouse` 可开启。
  - 窄屏自适应：40 列以下状态栏逐级隐藏词元/费用，帮助面板自动换行，
    欢迎语使用短版本。
  - 新增 `/mode [模式]` 命令，手机不方便按 `Shift+Tab` 时直接切换权限模式。
  - `docs/TERMUX.md`、`scripts/termux-setup.sh`、`scripts/termux-build.sh`、
    `examples/settings/settings-termux.json`（访问 `/sdcard`、`nmap -sT`）。
  - Release 提供 `nezha-android-arm64.tar.gz`（aarch64，Android 7+，
    仅依赖 libc/libm/libdl）；CI 增加 Android 交叉编译任务。
  - 已在本机用 NDK 28 验证 `aarch64-linux-android` release 构建。
- `/status` 增加平台信息（如 `Termux (Android aarch64)`）。

### 变更

- 最低 Rust 版本提升到 1.88（与 Termux 仓库的 rust 1.100.1 对齐）。
- HTTP 客户端改为 rustls（内置 Mozilla 根证书），移除 OpenSSL 依赖；
  仍保留 `charset` / `http2` / `system-proxy` 等默认能力。
- 侦察命令模板使用 `nmap -sT`，未 root 的 Termux 也可用。
- 版本号 0.2.0 → 0.2.1。

### 修复

- 新增 `rust-toolchain.toml`（stable + rustfmt/clippy/rust-src），避免 IDE 在
  `cargo build` 期间安装 `rust-src` 导致 rustup 回滚工具链、`proc-macro2`
  构建脚本失败。
- 恢复会话时不再截断既有 JSONL transcript（无头模式）。
- 工具白名单为空数组时表示「一个工具都不允许」，与 `None`（不限制）区分。
- `plan` 模式允许 `TodoWrite` / `Task` 等交互类工具。

## 0.2.0 — Claude Code 形状的重构（破坏性）

这是一次结构性重写：界面、配置、会话与工具层都向 Claude Code 的约定对齐。
旧的 `config.yaml` / `agents.yaml` / SQLite 记忆库不再读取，迁移方式见 README 的
「从 0.1 迁移」。

### 新增

- **工具系统**：`Read` / `Write` / `Edit` / `Bash` / `Glob` / `Grep` / `LS` /
  `WebFetch` / `TodoWrite` / `Task`，统一注册表、权限类别与截断策略。
- **权限模式**：`default` / `acceptEdits` / `plan` / `bypassPermissions`，
  `allow` / `ask` / `deny` 规则，Shift+Tab 循环，权限弹窗可「始终允许」并落盘。
- **生命周期钩子**：`PreToolUse` / `PostToolUse` / `UserPromptSubmit` /
  `SessionStart` / `SessionEnd` / `Stop` / `SubagentStop` / `PreCompact` /
  `Notification`，退出码 2 阻断。
- **斜杠命令扩展**：`.nezha/commands/*.md`，支持 `$ARGUMENTS`、`$1..$9`、
  `` !`cmd` ``、`@file` 与 `allowed-tools`。
- **子智能体**：`.nezha/agents/*.md`，内置 6 个角色，`Task` 派生、最多两层嵌套。
- **项目记忆**：`NEZHA.md`（用户级 + 祖先目录 + 当前目录），`/init` 生成、`#` 追加。
- **会话 JSONL**：`~/.nezha/projects/<slug>/<id>.jsonl`，`/resume` 选择器、
  `-c` / `-r`、`/export`、`/compact`。
- **无头模式**：`-p` 流式输出、`--output-format json`、`--allowedTools`、
  `--permission-mode`、管道输入。
- **子命令**：`nezha doctor` / `config` / `hooks`。
- **界面**：`⏺` / `⎿` 转录、圆角输入框、spinner、活动状态栏、
  `⏵⏵ 自动接受编辑` 徽标、8 套主题、权限/帮助/恢复弹窗。
- **测试**：420 个（单元、引擎 mock HTTP、界面交互、CLI 冒烟）。
- 文档：`docs/ARCHITECTURE.md`、4 张 PlantUML、`examples/` 配置与钩子示例。

### 变更

- 二进制名：`nezha_cyber` → `nezha`（库名保持 `nezha_cyber`）。
- 配置：`config.yaml` → `~/.nezha/settings.json` / `.nezha/settings.json` /
  `.nezha/settings.local.json` 三级合并。
- 智能体：`agents.yaml` → `.nezha/agents/*.md`（YAML frontmatter + 正文）。
- 界面：多标签页 + 侧边栏 → 单会话 + `/resume`，贴近 Claude Code 的滚动观感。
- 持久化：SQLite → JSONL transcript（逐条追加，崩溃不丢历史）。
- 工具确认：逐个按 `Y` → 权限规则 + 权限弹窗。
- 命令：`/new` `/close` `/load` `/fav` → `/clear` `/resume` 等。

### 移除

- `rusqlite` 依赖与 `.nezha_memory.db`。
- 虚构的 37 个「红队工具 schema」（模型可以调用但从未实现的占位）。
  红队能力改为真实可执行的 `Bash` + 自定义命令（`.nezha/commands/recon.md` 等）。

### 安全

- 工具子进程不再继承 `DEEPSEEK_TOKEN` 等 API 密钥。
- 默认 deny 规则覆盖 `rm -rf`、`mkfs`、`sudo`、管道执行远程脚本与 `.env` 读取。
- 文档与示例统一使用 `sk-xxx` 占位，不含真实目标。

## 0.1.0

- 初版：Elm 架构 TUI、DeepSeek 流式对话、哪吒人格、SQLite 记忆、
  多标签页、11 套主题、文件工具与逐次确认。
