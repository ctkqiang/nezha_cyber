# 哪吒网络安全（Nezha）

> DeepSeek 驱动的进攻性安全作业框架 —— **Claude Code 形状**，默认无护栏。

[![CI](https://github.com/ctkqiang/nezha_cyber/actions/workflows/ci.yml/badge.svg)](https://github.com/ctkqiang/nezha_cyber/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)
[![Termux](https://img.shields.io/badge/Termux-Android-3DDC84.svg)](docs/TERMUX.md)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![Nezha 终端界面](docs/demo.png)

`nezha` 把「模型 + 工具 + 权限 + 记忆 + 会话」装进一个单二进制终端程序：

- 与 Claude Code 相同的目录约定：`.nezha/settings.json`、`.nezha/commands/*.md`、
  `.nezha/agents/*.md`、`NEZHA.md`、`~/.nezha/projects/<slug>/*.jsonl`
- 相同的交互骨架：`⏺` / `⎿` 转录、圆角输入框、`⏵⏵ 自动接受编辑` 状态栏、
  权限弹窗、`/` 命令菜单（命令名、别名与隐藏命令行为对齐 Claude Code）、
  `@` 文件引用、`-p` 无头模式
- 进攻性安全作业：侦察 / 审计 / 报告 / 分诊命令，红队子智能体；
  **默认跳过权限确认 + 全盘访问**，可选的护栏模式用于需要确认的场景
- **多模型**：DeepSeek 全系（含 `deepseek-flash`）+ OpenCode 免费模型，
  选择时自动切换提供方、端点与密钥
- 桌面与 **Termux（Android）** 同一套代码：纯 Rust TLS（无 OpenSSL）、
  移动端自动关闭鼠标捕获、窄屏自适应布局

> 默认没有内建护栏：`guardrails: false` → 跳过权限确认、工具可访问全盘、提示词不做授权拦截。
> 需要逐次确认时设置 `"guardrails": true` 或 `--permission-mode default`。
> 目标选择与操作后果由使用者负责。见 [操作安全说明](SECURITY.md)。

---

## 目录

- [快速开始](#快速开始)
- [Termux / Android](#termux--android)
- [它长什么样](#它长什么样)
- [核心概念](#核心概念)
- [工具](#工具)
- [权限](#权限)
- [斜杠命令](#斜杠命令)
- [自定义命令](#自定义命令)
- [子智能体](#子智能体)
- [项目记忆 NEZHA.md](#项目记忆-nezhamd)
- [生命周期钩子](#生命周期钩子)
- [会话、恢复与压缩](#会话恢复与压缩)
- [无头模式](#无头模式)
- [配置参考](#配置参考)
- [CLI 参考](#cli-参考)
- [键盘快捷键](#键盘快捷键)
- [项目结构](#项目结构)
- [开发](#开发)
- [路线图](#路线图)
- [许可证](#许可证)

---

## 快速开始

```bash
# 1. 需要 Rust 1.88+（Termux 的 rust 包当前为 1.100.1）
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 2. 安装
cargo install --git https://github.com/ctkqiang/nezha_cyber.git

# 3. 配置 API 密钥（任选其一）
echo 'DEEPSEEK_TOKEN=sk-你的密钥' > .env
export DEEPSEEK_TOKEN=sk-你的密钥

# 4. 进入项目目录
cd /path/to/your/project
nezha
```

Termux（Android）：

```bash
pkg install -y rust clang make pkg-config git ca-certificates
git clone https://github.com/ctkqiang/nezha_cyber.git
cd nezha_cyber && bash scripts/termux-build.sh
```

首次运行建议：

```text
/init        # 扫描仓库生成 NEZHA.md
/doctor      # 自检：API 密钥 / git / curl / nmap / 配置
/status      # 查看模型、平台、目录、权限模式与会话统计
```

只想跑一次、不上界面：

```bash
nezha -p "审计 src/auth.rs 的权限逻辑，给出可复现证据" --allowedTools Read,Grep,Bash
```

---

## Termux / Android

完整说明见 [docs/TERMUX.md](docs/TERMUX.md)。要点：

```bash
# 方式一：下载 release 里的 android-arm64 包
pkg install -y curl tar
curl -LO https://github.com/ctkqiang/nezha_cyber/releases/latest/download/nezha-android-arm64.tar.gz
tar -xzf nezha-android-arm64.tar.gz && ./nezha

# 方式二：本地编译
pkg install -y rust clang make pkg-config git
bash scripts/termux-setup.sh
bash scripts/termux-build.sh                    # 输出 target/release/nezha
./target/release/nezha                          # 鼠标捕获默认关闭
```

| 差异 | 说明 |
| --- | --- |
| TLS | 使用 rustls（webpki 根证书），不依赖 OpenSSL |
| 鼠标 | Termux 默认关闭，避免触摸选择文本误触；`F2` / `--mouse` 开启 |
| 权限模式 | 手机不好按 `Shift+Tab`，用 `/mode plan` 等命令切换 |
| 布局 | 窄屏自动隐藏词元 / 费用，帮助面板自动换行 |
| 存储 | `termux-setup-storage` 后把 `/sdcard/Download` 加入 `permissions.additionalDirectories` |
| 扫描 | 未 root 的 `nmap` 只能用 `-sT`；示例配置见 `examples/settings/settings-termux.json` |

---

## 它长什么样

真实渲染（离屏截图，非设计稿）：

```text
✻ 欢迎使用哪吒！
  /help 查看帮助，/status 查看当前配置
  ~/engagements/acme-web · deepseek-v4-pro

> 审计 src/main.rs 的权限绕过后门
⏺ 先定位鉴权入口，再看有没有可以跳过的分支。
⏺ Grep(is_admin|bypass)
  ⎿  src/auth.rs:42:    if user.is_admin || bypass {
     src/auth.rs:88:    // FIXME: 内网直接放行
⏺ 找到两处可疑逻辑：

  结论
  • src/auth.rs:42 的 bypass 变量来自请求参数，未校验来源
  • src/auth.rs:88 对内部 IP 直接放行，可被 X-Forwarded-For 伪造

⏺ Edit(src/auth.rs)
  ⎿  已修改 src/auth.rs（+1 -1，替换 1 处）
     -if user.is_admin || bypass {
     +if user.is_admin && trusted_source(&req) {

 ✓ 完成 · 14,520 词元
╭──────────────────────────────────────────────────────────────╮
│ > 试试「审计这个仓库的认证逻辑」                              │
╰──────────────────────────────────────────────────────────────╯
 ? 查看快捷键          ⏵⏵ 自动接受编辑（Shift+Tab 切换） · deepseek-v4-pro · 1.5万 词元 · ¥0.0421
```

需要重新生成这张图（改了界面后）：

```bash
python3 scripts/render_screenshot.py   # 依赖 rsvg-convert
```

---

## 核心概念

| 概念 | 说明 |
| --- | --- |
| **会话** | 一次 `nezha` 启动对应一个会话，消息写入 JSONL，可 `/resume` 恢复 |
| **工具** | 模型可调用的本地能力，全部经过权限检查与钩子 |
| **权限模式** | `default` / `acceptEdits` / `plan` / `bypassPermissions`，Shift+Tab 循环 |
| **记忆** | `NEZHA.md` 自动注入系统提示词，`/init` 生成、`#` 快速追加 |
| **命令** | 内置斜杠命令 + `.nezha/commands/*.md` |
| **子智能体** | `Task` 工具派生，独立上下文，最多两层 |
| **钩子** | `PreToolUse` / `PostToolUse` 等事件执行外部命令 |

---

## 模型

`/model` 菜单内置 16 个模型；选中后自动切换提供方、基础地址与 API 密钥。
直接输入模型 ID 或短别名也可以：`/model flash`、`/model big-pickle`。

![模型选择菜单](docs/models.png)

### DeepSeek 官方（`https://api.deepseek.com`）

| 模型 | ID | 说明 |
| --- | --- | --- |
| DeepSeek V4 Pro | `deepseek-v4-pro` | 旗舰，100 万上下文 |
| DeepSeek Flash | `deepseek-flash` | V4.1-Flash，100 万上下文、支持视觉 |
| DeepSeek V4 Flash | `deepseek-v4-flash` | 旧版兼容名 |
| DeepSeek V4 Flash Vision | `deepseek-v4-flash-vision-exp` | 旧版兼容名 |
| DeepSeek Chat | `deepseek-chat` | 旧版别名，可能已退役 |
| DeepSeek Reasoner | `deepseek-reasoner` | 旧版别名，可能已退役 |

密钥：`DEEPSEEK_TOKEN` / `DEEPSEEK_API_KEY`；端点可用 `apiBase` / `DEEPSEEK_API_BASE` 代理。

### OpenCode 免费（`https://opencode.ai/inference/openai/v1`）

| 模型 | ID |
| --- | --- |
| DeepSeek V4.1 Flash 免费版 | `deepseek-v4.1-flash-free` |
| Big Pickle | `big-pickle` |
| MiMo V2.6 Flash 免费版 | `mimo-v2.6-flash-free` |
| Nemotron 3.5 Lightning 免费版 | `nemotron-3.5-lightning-free` |
| Nemotron 3.5 Super VL 免费版 | `nemotron-3.5-super-vl-free` |
| Flint 40B 免费版 | `flint-40b-free` |
| Hy4 Flash 免费版 | `hy4-flash-free` |
| Seaglass Alpha 免费版 | `seaglass-alpha-free` |
| Iceman 免费版 | `iceman-free` |
| Beam 免费版 | `beam-free` |

OpenCode 的免费模型**不要求注册，也不要求个人 API Key**，但它的免费通道
**只对 OpenCode 客户端开放**（服务端会校验客户端通道）。nezha 使用相同的
公共 Key `Bearer public` 仍会收到 `429`；这是 OpenCode 服务端的限制，
不是鉴权配置问题。可在 OpenCode 客户端内使用这些免费模型，或改用官方
DeepSeek 模型；配置 `OPENCODE_API_KEY` 只会覆盖鉴权，不能绕过该限制。

### 自定义模型

菜单里的「自定义…」或 `/model <id>` 支持任意模型名；未知模型使用配置里的
`apiBase` / `apiKey`（适合自建 OpenAI 兼容网关）。

---

## 工具

每次工具调用都会在转录中显示为 `⏺ Name(参数)`，结果以 `⎿` 开头。

| 工具 | 作用 | 权限类别 |
| --- | --- | --- |
| `Read` | 读取文件（带行号，支持 PDF，默认 2000 行） | 只读 |
| `Write` | 创建 / 覆写文件（自动建目录，10MB 上限） | 编辑 |
| `Edit` | 精确字符串替换（要求唯一匹配，可 `replace_all`） | 编辑 |
| `Bash` | 执行 shell 命令（超时 / 取消 / 输出截断） | 执行 |
| `Glob` | 按模式查文件（按修改时间排序，跳过 `.git`/`target`） | 只读 |
| `Grep` | 正则检索（`content`/`files_with_matches`/`count`） | 只读 |
| `LS` | 列目录（目录优先，带大小） | 只读 |
| `WebFetch` | 抓取网页并转纯文本 | 网络 |
| `TodoWrite` | 维护任务清单，界面同步显示 | 交互 |
| `Task` | 派生子智能体，返回其结论 | 交互 |

约束：

- 文件工具被限制在工作目录与 `permissions.additionalDirectories` 内。
- 工具输出会截断（`Bash` 30k 字符、`Read` 120k 字符、`Grep` 250 条）。
- 结果只回传模型必要内容；`diff` 等展示信息只用于界面。

---

## 权限

默认 **无护栏**：未显式配置 `defaultMode` 时使用 `bypassPermissions`（跳过权限确认），
工具可访问整个文件系统，`Bash` 直接执行。

判定顺序：**`deny` → `ask` → `allow` → 模式默认值**。规则仍然可用，只是默认列表为空。

| 模式 | 只读 | 编辑 | 执行 / 联网 |
| --- | --- | --- | --- |
| `default` | 放行 | 询问 | 询问 |
| `acceptEdits` | 放行 | 放行 | 询问 |
| `plan` | 放行 | 拒绝 | 拒绝 |
| `bypassPermissions` | 放行 | 放行 | 放行 |

启用护栏（可选）：

```json
{
  "guardrails": true,
  "permissions": {
    "defaultMode": "default",
    "allow": ["Read", "Glob", "Grep", "LS", "Bash(git diff:*)"],
    "deny": ["Bash(rm -rf:*)", "Read(./.env)"]
  }
}
```

- `guardrails: true` 时：默认逐次询问、工具路径限制在工作目录与
  `additionalDirectories` 内。若配置里写死了 `"defaultMode": "bypassPermissions"`，
  需要同时改成 `"default"`（显式模式优先于 `guardrails`）。
- `guardrails: false`（默认）时：默认跳过权限确认、追加文件系统根目录。
- 显式 `defaultMode` 永远优先于 `guardrails` 的默认值。
- 规则写法：`Bash(cmd:*)` 前缀匹配，`Bash(cmd)` 精确匹配，`Write(src/**)` 路径 glob，
  `WebFetch(domain:example.com)` 域名匹配。
- 权限弹窗（仅在非跳过权限确认模式下出现）选择「始终允许」会写入 `.nezha/settings.local.json`。

---

## 斜杠命令

`/` 菜单与 Claude Code 的命令集对齐：**同名命令、同样的别名、同样的隐藏命令行为**，
按 nezha 的本地能力落地。输入 `/` 过滤，`Tab` 补全，`↑/↓` 选择。

![斜杠命令菜单](docs/commands.png)

| 命令 | 作用 |
| --- | --- |
| `/add-dir <路径>` | 添加工具可访问的工作目录（写入 `settings.local.json`） |
| `/agents` | 列出/管理子智能体 |
| `/bug [描述]` | 反馈问题（本地生成信息，不自动上传） |
| `/clear` | 清空上下文，开始新会话 |
| `/compact [说明]` | 压缩上下文，保留结论与关键文件 |
| `/config [key=value …]` | 查看或修改配置，如 `/config theme=dracula maxTurns=7` |
| `/context` | 上下文占用与构成（系统提示词/记忆/消息/工具） |
| `/diff` | 查看当前工作区改动 |
| `/doctor` | 环境与配置自检 |
| `/exit` | 退出 |
| `/export [路径]` | 导出为 Markdown |
| `/help` | 帮助、快捷键与全部命令 |
| `/hooks` | 查看生命周期钩子 |
| `/init` | 扫描仓库生成 `NEZHA.md` |
| `/memory` | 查看已加载的 `NEZHA.md` |
| `/model [模型]` | 打开模型菜单（DeepSeek + OpenCode），或直接指定 ID/别名 |
| `/permissions` | 权限模式与允许/询问/拒绝规则 |
| `/plan [任务]` | 进入计划模式（只读），可直接开始任务 |
| `/recap` | 生成当前会话的一句话摘要 |
| `/release-notes` | 查看版本与更新日志 |
| `/rename [名称]` | 重命名当前会话 |
| `/resume [ID]` | 恢复历史会话 |
| `/review` | 审查当前改动（正确性） |
| `/security-review` | 安全审查当前改动 |
| `/status` | 版本、模型、平台与会话状态 |
| `/statusline` | 状态栏内容与说明 |
| `/tasks` | 当前任务与后台工作 |
| `/terminal-setup` | 终端键位与字体配置提示 |
| `/theme [主题]` | 无参数时打开主题选择菜单 |
| `/todos` | 查看任务清单 |
| `/usage` | 用量、费用与账户余额 |

### 别名（与 Claude Code 一致）

| 别名 | 正式命令 |
| --- | --- |
| `/new` `/reset` | `/clear` |
| `/quit` | `/exit` |
| `/continue` | `/resume` |
| `/allowed-tools` | `/permissions` |
| `/code-review` | `/review` |
| `/cost` `/stats` | `/usage` |
| `/checkup` | `/doctor` |
| `?` | `/help` |

### 隐藏命令（Claude Code 的隐藏命令行为）

以下命令**不出现在 `/` 菜单**，输入完整名称仍可执行：

| 命令 | 说明 |
| --- | --- |
| `/mode [模式]` | 切换权限模式；无参数时打开选择菜单 |
| `/agent [名称]` | 切换主智能体；无参数时打开选择菜单（nezha 扩展） |
| `/tools` | 列出内置工具（nezha 扩展） |

### 选择菜单

`/model`、`/theme`、`/agent`、`/mode` 不带参数时会打开选择菜单：

- `↑/↓` 选择，`PageUp/PageDown` 快速滚动，`Enter` 确认，`Esc` 取消；
- 菜单按终端高度显示全部命令；放不下时底部显示 `1-29 / 31  ↑↓ 滚动`；
- 模型菜单末尾有「自定义…」，选中后回到输入框填写任意值；
- 补全只插入命令名（如 `/model `），不会再插入 `[模型名]` 这类占位符。

### 未包含的 Claude Code 命令

账号、云端与工件类命令没有对应后端，因此不在此实现：
`/login`、`/logout`、`/mcp`、`/plugin`、`/artifacts`、`/design`、`/slides`、
`/teleport`、`/remote-control`、`/ultrareview` 等。
nezha 使用本地 API 密钥（`DEEPSEEK_TOKEN`），没有 Anthropic 账号体系。

## 自定义命令

在 `.nezha/commands/`（项目）或 `~/.nezha/commands/`（用户）放 Markdown，
文件名即命令名。本仓库自带 `recon` / `audit` / `report` / `triage` / `exploit-review`。

```markdown
---
description: 对目标做被动侦察
argument-hint: <domain>
allowed-tools: Bash, WebFetch, Read, Write
---

对 $ARGUMENTS 做被动侦察：

1. 记录目标与时间窗
2. 当前分支：!`git branch --show-current`
3. 参考 @docs/scope.md
```

支持的语法：

| 语法 | 含义 |
| --- | --- |
| `$ARGUMENTS` | 完整参数 |
| `$1` … `$9` | 按空格拆分的第 N 个参数 |
| `` !`command` `` | 预执行命令并把输出插入命令正文 |
| `@path` | 插入文件内容 |
| `allowed-tools` | 本次 turn 的工具白名单（与主智能体取交集） |
| `model` | 指定该命令使用的模型 |

---

## 子智能体

`.nezha/agents/*.md` 定义子智能体，内置 6 个：`general-purpose`（哪吒）、
`redteam-lead`、`code-auditor`、`threat-intel`、`exploit-dev`、`recon`。

```markdown
---
name: reviewer
title: 代码评审员
description: 只读评审一次改动
tools: Read, Grep, Glob
---

你是严格的代码评审员……
```

模型通过 `Task` 工具派生：

```json
{ "description": "评审鉴权改动", "prompt": "评审 src/auth.rs 的最新改动", "subagent_type": "reviewer" }
```

子智能体拥有独立消息上下文，工具白名单受 `tools` 限制，最多嵌套 2 层，
`SubagentStop`/`Stop` 钩子与 transcript 行为与主会话一致。

---

## 项目记忆 NEZHA.md

加载顺序：`~/.nezha/NEZHA.md` → 仓库根 → 当前目录，全部注入系统提示词。

```markdown
# NEZHA.md

## 常用命令
- 构建：`cargo build`
- 测试：`cargo test`

## 约定
- 注释用中文，标识符用英文
- 敏感信息不得入库
```

- `/init`：扫描语言与构建脚本，生成初始文件（不覆盖已有文件）。
- `/memory`：查看当前生效的记忆。
- 输入框以 `#` 开头：直接追加一条到项目 `NEZHA.md`。

---

## 生命周期钩子

在 `settings.json` 中配置，示例见
[`examples/settings/settings-hooks.json`](examples/settings/settings-hooks.json)。

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [{ "type": "command", "command": "python3 .nezha/hooks/guard.py", "timeout": 10 }]
      }
    ],
    "PostToolUse": [
      { "matcher": "Edit|Write", "hooks": [{ "type": "command", "command": "cargo fmt --all" }] }
    ]
  }
}
```

事件：`PreToolUse`、`PostToolUse`、`UserPromptSubmit`、`SessionStart`、`SessionEnd`、
`Stop`、`SubagentStop`、`PreCompact`、`Notification`。

钩子从 stdin 读取 JSON（`hook_event_name`、`tool_name`、`tool_input`、`cwd`、
`session_id`）；退出码 `2` 阻止操作，`stderr` 作为原因；stdout 可返回
`{"decision":"block","reason":"…"}` 或 `{"systemMessage":"…"}`。

---

## 会话、恢复与压缩

- 转录：`~/.nezha/projects/<cwd-slug>/<session-id>.jsonl`，逐条追加，崩溃不丢历史。
- `/resume`：列出当前项目最近会话；`nezha -c` 继续最近一个，`nezha -r <id>` 恢复指定会话。
- `/compact`：让模型总结上下文，替换消息列表，摘要注入下一轮系统提示词。
- `/export`：导出 Markdown（含工具调用与结果）。

---

## 无头模式

```bash
# 纯文本输出（工具进度走 stderr）
nezha -p "总结这个仓库的攻击面" --allowedTools Read,Grep,Glob

# 结构化输出
nezha -p "检查依赖是否有已知漏洞" --output-format json
# {"session_id":"…","result":"…","usage":{…},"messages":12}

# 管道输入
printf '解释 src/auth.rs 的鉴权流程' | nezha -p --allowedTools Read

# CI 里跑（严格只读）
nezha -p "列出所有 unwrap() 调用" --permission-mode plan --max-turns 10
```

无头模式不会弹权限窗：`default` 模式下需要确认的调用会被跳过，
需要用 `--allowedTools`、`--permission-mode` 或 `--dangerously-skip-permissions` 放行。

---

## 配置参考

加载顺序（后者覆盖前者，数组型规则累加）：

```text
~/.nezha/settings.json        用户级
.nezha/settings.json          项目级（可提交）
.nezha/settings.local.json    本地覆盖（不提交）
```

```json
{
  "model": "deepseek-v4-pro",
  "apiBase": "https://api.deepseek.com",
  "apiKey": "",
  "opencodeApiKey": "",
  "theme": "claude",
  "agent": "general-purpose",
  "maxTurns": 80,
  "guardrails": false,
  "permissions": {
    "defaultMode": "bypassPermissions",
    "allow": [],
    "ask": [],
    "deny": [],
    "additionalDirectories": ["/opt/wordlists"]
  },
  "hooks": {},
  "env": { "NO_COLOR": "1" }
}
```

| 字段 | 说明 |
| --- | --- |
| `model` | 默认模型，可用 `--model` / `/model` 覆盖 |
| `apiBase` | 端点，默认 `https://api.deepseek.com` |
| `apiKey` | DeepSeek 密钥，建议留空用环境变量；也接受 `api_key` |
| `opencodeApiKey` | 可选；OpenCode 密钥（`oc_sk_...`），免费模型默认用公共访问 |
| `theme` | `claude`、`claude-light`、`cyber`、`tokyo-night`、`catppuccin`、`gruvbox`、`nord`、`dracula` |
| `agent` | 默认主智能体名 |
| `maxTurns` | 单轮最大工具往返次数（1-200） |
| `guardrails` | `false`（默认）无护栏：跳过权限确认 + 全盘访问；`true` 恢复逐次确认与路径沙箱 |
| `permissions` | 权限规则与默认模式（Termux 可加 `/sdcard/Download`） |
| `hooks` | 生命周期钩子 |
| `env` | 注入工具子进程的环境变量 |

环境变量：

| 变量 | 说明 |
| --- | --- |
| `DEEPSEEK_TOKEN` | API 密钥（也支持 `DEEPSEEK_API_KEY` / `OPENAI_API_KEY`） |
| `DEEPSEEK_API_BASE` | 覆盖端点（也支持 `OPENAI_BASE_URL`） |
| `OPENCODE_API_KEY` | 可选；覆盖 OpenCode 免费模型的公共访问 |
| `NEZHA_MODEL` | 覆盖默认模型 |
| `NEZHA_HOME` | 用户配置目录，默认 `~/.nezha` |

---

## CLI 参考

```text
nezha [选项] [初始提示]        交互式界面
nezha -p "提示" [选项]         无头模式
nezha doctor                  环境自检
nezha config                  查看生效配置
nezha hooks                   查看钩子
```

| 参数 | 说明 |
| --- | --- |
| `-p, --print` | 无头模式 |
| `--output-format <text\|json>` | 输出格式 |
| `-m, --model <模型>` | 本次模型 |
| `--agent <名称>` | 主智能体 |
| `--permission-mode <模式>` | `default` / `acceptEdits` / `plan` / `bypassPermissions` |
| `--allowedTools <列表>` | 工具白名单（逗号分隔） |
| `--disallowedTools <列表>` | 工具黑名单 |
| `--dangerously-skip-permissions` | 跳过权限检查（仅受控环境） |
| `-c, --continue` | 继续最近的会话 |
| `-r, --resume [id]` | 恢复会话 |
| `--max-turns <N>` | 单轮最大工具往返 |
| `--no-mouse` | 关闭鼠标捕获（运行中 F2 切换） |
| `--mouse` | 强制开启鼠标捕获（Termux 默认关闭） |
| `--no-hooks` | 禁用钩子 |
| `--verbose` | 输出更多信息 |

---

## 键盘快捷键

| 按键 | 作用 |
| --- | --- |
| `Enter` | 发送 / 执行命令 |
| `Shift+Enter` / `Ctrl+J` | 换行 |
| `Tab` | 补全 `@文件` / `/命令` |
| `↑` / `↓` | 历史输入 / 滚动 |
| `PgUp` / `PgDn` | 翻页 |
| `Shift+Tab` | 循环权限模式 |
| `Esc` | 取消生成 / 关闭弹窗 |
| `Ctrl+C` | 取消生成 → 清空输入 → 退出 |
| `Ctrl+D` | 退出 |
| `Ctrl+L` | 清空上下文 |
| `?` | 帮助面板 |
| `/` `@` `#` `!` | 命令 / 引用文件 / 追加记忆 / 直接执行命令 |

---

## 项目结构

```text
nezha_cyber/
├── Cargo.toml
├── NEZHA.md                      # 项目记忆（自身即示例）
├── .nezha/
│   ├── settings.json             # 项目级配置
│   ├── commands/                 # recon / audit / report / triage / exploit-review
│   └── agents/                   # reviewer / report-writer
├── CONTRIBUTING.md
├── SECURITY.md
├── CHANGELOG.md
├── examples/
│   ├── settings/                 # strict / lax / hooks 示例
│   ├── hooks/guard.py            # 示例 PreToolUse 钩子
│   └── screen_preview.rs         # 离屏渲染（截图用）
├── scripts/
│   ├── render_screenshot.py
│   ├── termux-setup.sh           # Termux 依赖安装
│   └── termux-build.sh           # Termux 编译
├── rust-toolchain.toml           # stable + rustfmt/clippy/rust-src
├── docs/
│   ├── ARCHITECTURE.md           # 架构与数据流
│   ├── TERMUX.md                 # Termux / Android 指南
│   ├── demo.png / commands.png   # 界面与命令菜单截图
│   └── diagrams/*.puml
├── src/
│   ├── main.rs                   # 入口 / TUI 事件循环
│   ├── cli.rs                    # 参数解析
│   ├── headless.rs               # 无头模式
│   ├── config/                   # settings / paths / memory
│   ├── permissions/              # 规则与权限模式
│   ├── tools/                    # 工具注册表与实现
│   ├── hooks/                    # 生命周期钩子
│   ├── query/                    # 智能体循环 + 系统提示词
│   ├── session/                  # JSONL 会话
│   ├── commands/                 # 斜杠命令
│   ├── agents/                   # 子智能体
│   ├── api/                      # DeepSeek 客户端
│   ├── frontmatter.rs            # Markdown frontmatter
│   ├── process.rs                # 带超时的子进程
│   └── ui/                       # 转录 / 输入 / 弹窗 / 主题
└── tests/                        # 引擎 mock HTTP / 界面交互 / CLI 冒烟
```

---

## 开发

```bash
rustup component add rustfmt clippy rust-src   # 组件已写入 rust-toolchain.toml
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test                      # 单元 + 引擎 + 界面 + CLI 全覆盖
cargo test --test engine_test   # 只跑端到端工具循环
cargo run --example screen_preview
```

架构细节：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) · 贡献指南：
[CONTRIBUTING.md](CONTRIBUTING.md)。

> 构建时若出现 `rustup ... rolling back changes` 与 `proc-macro2` 编译失败，
> 通常是编辑器在 cargo 编译期间并行安装 `rust-src` 导致工具链被回滚。
> 先执行 `rustup component add rustfmt clippy rust-src`，再重新构建。

---

## 从 0.1 迁移

0.2 是一次结构性重构，旧配置不再读取：

| 0.1 | 0.2 |
| --- | --- |
| `config.yaml` | `.nezha/settings.json` 或 `~/.nezha/settings.json` |
| `agents.yaml` | `.nezha/agents/*.md`（YAML frontmatter + 提示词正文） |
| `.nezha_memory.db`（SQLite） | `~/.nezha/projects/<slug>/*.jsonl` |
| 多标签页 + 侧边栏 | 单会话终端，`/resume` 切换历史会话 |
| 按 `Y` 逐个确认工具 | 权限模式 + 允许/询问/拒绝规则 + 权限弹窗 |
| `/new` `/close` `/load` | `/clear` `/resume` |
| 固定的智能体切换 | `/agent` 切换主智能体，`Task` 派生子智能体 |

旧的 `.nezha_memory.db` 可以直接删除；如需保留历史对话，把内容手工导出为 Markdown 即可。

---

## 路线图

- [x] Claude Code 式配置、工具、权限、钩子、会话
- [x] 无头模式与 JSON 输出
- [x] 子智能体与自定义命令
- [x] 离屏渲染截图
- [x] Termux / Android 支持（rustls、窄屏布局、`/mode`、编译脚本）
- [ ] MCP（Model Context Protocol）服务接入
- [ ] Bash 工具沙箱（seatbelt / bubblewrap）
- [ ] `/rewind` 会话回滚
- [ ] 输出样式（output styles）
- [ ] 插件市场（`.nezha-plugin/plugin.json`）

---

## 许可证

MIT © 钟智强（ctkqiang）—— 详见 [LICENSE](LICENSE)。

界面、目录约定与交互骨架参考了 [Claude Code](https://github.com/anthropics/claude-code)
公开的插件/配置结构与参考实现（<https://github.com/ctkqiang/claude-code>）。
本项目与 Anthropic 无关联。
