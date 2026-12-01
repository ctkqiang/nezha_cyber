# NEZHA.md

本文件为 Nezha（`nezha`）提供项目上下文，与代码一起提交。修改架构或命令时请同步更新。

## 项目

- 名称：nezha_cyber（可执行文件 `nezha`）
- 简介：DeepSeek 驱动的红队终端 Agent，Claude Code 风格的 CLI + TUI
- 语言：Rust 2021，单一二进制，无系统依赖（rusqlite 已移除）

## 常用命令

- 构建：`cargo build`
- 运行（交互）：`cargo run`
- 无头模式：`cargo run -- -p "扫描这个仓库的攻击面" --allowedTools Read,Grep,Bash`
- 测试：`cargo test`
- 格式：`cargo fmt --all`
- 静态检查：`cargo clippy --all-targets -- -D warnings`
- 自检：`cargo run -- doctor`
- Termux 编译：`bash scripts/termux-build.sh`（Android aarch64，rustls 无 OpenSSL）

## 架构

```text
src/
├── main.rs           入口：CLI 分发 / TUI 事件循环
├── cli.rs            参数解析（-p / --resume / --permission-mode ...）
├── headless.rs       无头模式
├── config/           三级 settings.json + NEZHA.md 记忆
├── permissions/      allow / ask / deny 规则与权限模式
├── tools/            工具注册表：Read/Write/Edit/Bash/Glob/Grep/LS/WebFetch/TodoWrite/Task
├── hooks/            生命周期钩子（PreToolUse/PostToolUse/...）
├── query/            智能体循环：模型 → 工具 → 结果 → 模型
├── session/          JSONL transcript（~/.nezha/projects/<slug>/）
├── commands/         内置 + .nezha/commands/*.md 斜杠命令
├── agents/           内置 + .nezha/agents/*.md 子智能体
├── api/              DeepSeek / OpenAI 兼容流式客户端
└── ui/               ratatui：转录、输入框、权限弹窗、主题
```

## 约定

- 注释与面向用户的文案使用中文；标识符、工具名、JSON 字段使用英文。
- 新增工具实现 `tools::Tool` trait，并补 `tools/mod.rs` 的注册与单元测试。
- 新增斜杠命令：内置命令加在 `commands::builtin()` 并在 `ui::app::run_command` 分发；
  命令名/别名/隐藏行为对齐 Claude Code（别名加在 `commands::ALIASES`，隐藏扩展设 `hidden: true`）；
  项目命令写成 `.nezha/commands/*.md`。
- 权限判定顺序：`deny` → `ask` → `allow` → 权限模式默认值；`deny` 永远优先。
- 工具路径限制在工作目录与 `permissions.additionalDirectories` 内。
- 改动引擎（`query/`）后运行 `cargo test --test engine_test`，它用本地 mock 服务验证完整工具循环。
- 保持 `cargo fmt` 与 `cargo clippy -D warnings` 通过。

## 操作安全

- 不在仓库、报告、截图中写入真实凭据或客户数据。
- 破坏性操作记录影响、回滚与证据，便于复盘。
- 默认无护栏（跳过权限确认 + 全盘访问）；需要确认时用 `guardrails: true` 或 `/plan`。
- 会话记录在 `~/.nezha/projects/`，可能包含目标信息，自行管理保留期。
