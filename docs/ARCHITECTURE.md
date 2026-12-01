# 架构说明

本文描述 `nezha` 0.2 的整体结构、一次对话的完整数据流，以及扩展点。
更细的时序图见 [`diagrams/`](./diagrams)。

## 设计目标

1. **终端原生**：单二进制、无守护进程、无系统依赖，`cargo install` 即可用。
2. **Claude Code 形状**：一个会话、一套工具、三层配置、`NEZHA.md` 记忆、
   `⏺/⎿` 转录、权限模式、生命周期钩子。
3. **可审计**：每次工具调用都要过权限与钩子；所有对话落到 JSONL。
4. **可扩展**：工具、命令、子智能体、钩子都是数据或 trait，不侵入核心循环。

## 分层

```text
┌──────────────────────────────────────────────────────────────┐
│  cli.rs / main.rs        参数解析、TUI 事件循环、无头模式分发      │
├──────────────────────────────────────────────────────────────┤
│  ui/                     ratatui：转录、输入框、弹窗、主题         │
│    app.rs 状态与按键      render.rs 布局   transcript.rs ⏺/⎿     │
├──────────────────────────────────────────────────────────────┤
│  query/                  智能体循环（模型 → 工具 → 结果 → 模型）    │
│    engine.rs 工具往返     prompt.rs 系统提示词（人格/环境/记忆）    │
├──────────────────────────────────────────────────────────────┤
│  tools/                  Read Write Edit Bash Glob Grep LS       │
│                          WebFetch TodoWrite Task                 │
│  permissions/            allow/ask/deny + 4 种权限模式            │
│  hooks/                  PreToolUse PostToolUse Stop ...         │
├──────────────────────────────────────────────────────────────┤
│  api/                    DeepSeek / OpenAI 兼容 SSE 客户端        │
│  session/                JSONL transcript、/resume、/compact     │
│  config/                 settings.json 三层合并 + NEZHA.md 记忆   │
│  commands/ agents/       内置 + Markdown 扩展                     │
└──────────────────────────────────────────────────────────────┘
```

| 模块 | 职责 | 关键类型 |
| --- | --- | --- |
| `cli` | 解析 `-p`、`--resume`、`--permission-mode` 等参数 | `Cli`、`CommonArgs` |
| `headless` | 无头模式：流式输出 / JSON 结果 | `run` |
| `ui::app` | 会话状态、按键、斜杠命令、权限弹窗 | `App`、`Dialog`、`UiEvent` |
| `ui::transcript` | 把消息渲染成 `⏺` / `⎿` 行 | `RenderContext` |
| `query::engine` | 工具往返、权限询问、子智能体 | `TurnRequest`、`EngineEvent` |
| `query::prompt` | 系统提示词拼装 | `PromptContext` |
| `tools` | 工具注册表与实现 | `Tool`、`ToolRegistry` |
| `permissions` | 规则解析与判定 | `PermissionEngine`、`Decision` |
| `hooks` | 钩子执行与结果解释 | `HookRunner`、`HookPayload` |
| `session` | 会话与 JSONL 读写 | `Session`、`TranscriptStore` |
| `config` | 配置合并、路径、记忆 | `Config`、`Settings`、`ConfigPaths` |
| `commands` / `agents` | Markdown 扩展加载 | `SlashCommand`、`AgentDefinition` |
| `api` | 流式客户端（rustls）、工具调用拼装 | `ApiClient`、`StreamEvent` |
| `platform` | Termux / Android 检测与行为差异 | `Platform` |

## 一次 turn 的时序

```mermaid
sequenceDiagram
    participant U as 用户
    participant A as App
    participant E as QueryEngine
    participant M as 模型 API
    participant P as 权限/钩子
    participant T as 工具

    U->>A: Enter 提交
    A->>A: 写入会话 + transcript
    A->>E: run_turn(TurnRequest)
    loop 直到没有工具调用
        E->>M: POST /chat/completions (stream)
        M-->>E: SSE 文本增量
        E-->>A: TextDelta
        M-->>E: tool_calls
        E-->>A: AssistantCommitted
        loop 每个工具调用
            E->>P: PreToolUse 钩子
            alt 钩子阻止
                P-->>E: blocked
            else 需要确认
                E-->>A: PermissionNeeded
                A-->>E: Allow / Deny
            end
            E->>T: execute(tool_input)
            T-->>E: ToolOutput
            E->>P: PostToolUse 钩子
            E->>E: 追加 tool 消息 + transcript
            E-->>A: ToolFinished
        end
    end
    E-->>A: TurnFinished
    A->>A: 保存会话
```

## 权限模型

判定顺序：`deny` → `ask` → `allow` → 权限模式默认值。
默认 `guardrails: false`：未显式设置模式时使用 `bypassPermissions`，并把文件系统根目录
加入工具可访问目录；`guardrails: true` 时恢复 `default` 模式与路径沙箱。

```text
PermissionMode:
  default            只读放行；编辑/执行/联网询问
  acceptEdits        编辑放行；执行/联网仍询问
  plan               只读放行；其余拒绝（bypass 除外）
  bypassPermissions  全部放行（deny 规则仍生效）
```

规则语法：

```text
Read                     所有 Read 调用
Bash(git diff:*)         以 git diff 开头的命令
Bash(nmap -sV:*)         以 nmap -sV 开头的命令
Write(src/**)            路径 glob
WebFetch(domain:example.com)
Task(recon)              指定子智能体
```

非交互（`-p`）模式下 `ask` 会被拒绝，除非用 `--allowedTools`、
`--permission-mode` 或 `--dangerously-skip-permissions` 显式放行。

## 配置合并

```text
~/.nezha/settings.json
.nezha/settings.json
.nezha/settings.local.json     ← 三级依次覆盖
```

- 标量字段：后者覆盖前者。
- `permissions.allow/ask/deny`、`hooks`：累加并去重。
- `env`：逐键覆盖，启动时写入当前进程环境。

`NEZHA.md` 的加载顺序：`~/.nezha/NEZHA.md` → 仓库根 → 当前目录，
内容按文件路径分节注入系统提示词。

## 会话格式

`~/.nezha/projects/<slug>/<session-id>.jsonl`，逐行追加：

```jsonl
{"type":"meta","session":{"id":"…","cwd":"/work","model":"deepseek-v4-pro","agent":"general-purpose","createdAt":"…"}}
{"type":"message","timestamp":"…","message":{"id":"…","role":"user","content":"…"}}
{"type":"message","timestamp":"…","message":{"id":"…","role":"assistant","content":"","tool_calls":[…]}}
{"type":"message","timestamp":"…","message":{"id":"…","role":"tool","tool_call_id":"call_1","content":"…"},"display":{"kind":"diff","Diff":"…"}}
{"type":"summary","summary":"…"}
{"type":"usage","usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}
```

`role: system` 的本地提示不会发送给模型，只用于界面与转录。
`/compact` 生成 `summary` 后清空消息，摘要会注入下一轮系统提示词。

## 扩展点

### 新增工具

1. 在 `src/tools/` 新建模块，实现 `Tool`（name/description/schema/kind/summary/execute）。
2. 在 `ToolRegistry::builtin()` 注册。
3. 补单元测试；需要权限询问的给 `ToolKind::Execute/Edit/Network`。
4. 同步 README 与 `NEZHA.md` 的工具表。

### 新增斜杠命令

- **内置**：加入 `commands::builtin()`，在 `ui::app::run_command` 分发；
- **项目**：写 `.nezha/commands/<name>.md`，支持 `$ARGUMENTS`、`$1..$9`、
  `` !`cmd` `` 预执行与 `@file` 引用。

### 新增子智能体

写 `.nezha/agents/<name>.md`：

```markdown
---
name: reviewer
description: 代码评审
tools: Read, Grep, Glob
---
系统提示词……
```

模型通过 `Task` 工具派生它；子智能体拥有独立上下文，最多嵌套 2 层。

### 新增钩子

在 `settings.json` 的 `hooks` 中添加事件与命令，见
[`examples/settings/settings-hooks.json`](../examples/settings/settings-hooks.json)。

## 测试策略

| 层次 | 位置 | 内容 |
| --- | --- | --- |
| 单元 | `src/**` 内 `#[cfg(test)]` | 规则、工具、配置、渲染、输入编辑 |
| 引擎集成 | `tests/engine_test.rs` | 本地 mock HTTP：工具往返、钩子拦截、权限拒绝、子智能体 |
| 界面 | `src/ui/render.rs` 测试 | `TestBackend` 渲染断言（`⏺`、弹窗、spinner） |

```bash
cargo test
cargo test --test engine_test
```

## 平台支持

| 平台 | 状态 | 说明 |
| --- | --- | --- |
| macOS / Linux / Windows | 支持 | 原生编译，纯 Rust TLS |
| Termux（Android） | 支持 | 预编译 aarch64 包 + 本地编译；默认关闭鼠标捕获、窄屏自适应 |

跨编译（Termux 同目标）：

```bash
rustup target add aarch64-linux-android
CC_aarch64_linux_android=$NDK/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android24-clang \
AR_aarch64_linux_android=$NDK/toolchains/llvm/prebuilt/*/bin/llvm-ar \
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$NDK/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android24-clang \
cargo build --release --target aarch64-linux-android
```

详见 [TERMUX.md](TERMUX.md)。
