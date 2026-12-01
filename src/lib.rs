//! 哪吒网络安全（nezha_cyber）—— DeepSeek 驱动的红队终端 Agent。
//!
//! 架构仿照 Claude Code 的「一个会话、一套工具、若干配置目录」模型：
//!
//! ```text
//!  cli            命令行入口（TUI / -p 无头模式 / doctor / config）
//!   └── query     智能体循环：调用模型 → 执行工具 → 回传结果 → 继续
//!        ├── api         DeepSeek / OpenAI 兼容流式客户端
//!        ├── tools       工具注册表（Read/Write/Edit/Bash/...）
//!        ├── permissions 权限规则与权限模式
//!        ├── hooks       生命周期钩子（PreToolUse/PostToolUse/...）
//!        ├── session     会话 transcript（JSONL）
//!        ├── commands    斜杠命令（内置 + .nezha/commands/*.md）
//!        └── agents      子智能体（.nezha/agents/*.md）
//!   └── ui         ratatui 终端界面（⏺/⎿ 转录、输入框、权限弹窗）
//! ```
//!
//! 配置层级与 Claude Code 对齐：
//!
//! - `~/.nezha/settings.json` 用户级配置
//! - `.nezha/settings.json` 项目配置（可提交到版本库）
//! - `.nezha/settings.local.json` 本地覆盖（不提交）
//! - `NEZHA.md` 项目记忆，自动注入系统提示词

pub mod agents;
pub mod api;
pub mod cli;
pub mod commands;
pub mod config;
pub mod frontmatter;
pub mod headless;
pub mod hooks;
pub mod models;
pub mod permissions;
pub mod platform;
pub mod process;
pub mod query;
pub mod session;
pub mod text;
pub mod tools;
pub mod ui;

/// 版本号，来自 Cargo.toml。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 产品名（界面标题、提示语使用）。
pub const PRODUCT: &str = "哪吒网络安全";

/// 英文产品名，用于启动横幅。
pub const PRODUCT_EN: &str = "Nezha";
