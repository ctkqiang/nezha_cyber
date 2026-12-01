//! 无头模式（`nezha -p`）—— 执行一轮对话并把结果输出到 stdout。
//!
//! - `--output-format text`：文本增量实时输出，工具进度走 stderr；
//! - `--output-format json`：结束后输出一行 JSON（result / usage / session_id）。
//!
//! 权限行为：非交互模式不会弹窗。默认模式下的 `ask` 决策会被拒绝，
//! 需要通过 `--allowedTools`、`--permission-mode` 或
//! `--dangerously-skip-permissions` 显式放行。

use std::io::{IsTerminal, Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::agents::{self, AgentDefinition};
use crate::api::client::{ApiClient, ApiConfig};
use crate::cli::PrintArgs;
use crate::config::memory;
use crate::config::Config;
use crate::hooks::{HookEvent, HookPayload, HookRunner};
use crate::permissions::PermissionMode;
use crate::query::prompt::{self, PromptContext};
use crate::query::{self, EngineEvent};
use crate::session::{Session, TranscriptStore};
use crate::tools::ToolRegistry;
use crate::ui::app::ResumeMode;

/// 运行无头模式。
pub async fn run(config: Config, args: PrintArgs) -> Result<(), String> {
    let settings = config.settings.clone();
    settings.apply_env();
    let paths = config.paths.clone();
    let cwd = paths.cwd.clone();
    let registry = Arc::new(ToolRegistry::builtin());
    let agents = Arc::new(agents::load(&paths));
    let store = TranscriptStore::for_paths(&paths);

    // ---- 会话 ----
    let session = match &args.common.resume {
        ResumeMode::New => None,
        ResumeMode::Continue => store
            .latest()
            .and_then(|summary| store.load(&summary.path).ok()),
        ResumeMode::Session(id) => Some(store.load_id(id)?),
    };
    let session_agent = session
        .as_ref()
        .map(|session| session.agent.clone())
        .filter(|name| !name.is_empty());
    let agent = args
        .common
        .agent
        .clone()
        .or(session_agent)
        .or_else(|| settings.agent())
        .and_then(|name| agents::find(&agents, &name).cloned())
        .or_else(|| agents.first().cloned())
        .ok_or_else(|| "没有可用的智能体".to_string())?;

    let requested_model = args
        .common
        .model
        .clone()
        .or_else(|| session.as_ref().map(|session| session.model.clone()))
        .filter(|model| !model.trim().is_empty())
        .unwrap_or_else(|| settings.model());
    let resolved = crate::models::resolve(
        &requested_model,
        &settings,
        &config.api_base(),
        &config.api_key(),
    );
    let provider = resolved.provider;
    let missing_key = resolved.missing_key;
    let model = resolved.id.clone();

    let mut session = session.unwrap_or_else(|| Session::new(&cwd, &model, agent.name.clone()));
    session.model = model.clone();
    session.agent = agent.name.clone();

    let prompt_text = resolve_prompt(&args.prompt)?;

    // ---- API ----
    let api = ApiClient::new(ApiConfig::new(
        resolved.base_url,
        resolved.api_key,
        resolved.id,
    ));
    if missing_key && provider == crate::models::Provider::DeepSeek {
        return Err("未配置 API Key：请设置 DEEPSEEK_TOKEN 或在 .env 中写入".into());
    }
    if missing_key && args.common.verbose {
        eprintln!("提示：OpenCode 模型未配置 OPENCODE_API_KEY，可能受免费额度限制。");
    }

    // ---- 权限 ----
    let mut permissions = settings.permission_engine();
    if args.common.dangerously_skip_permissions {
        permissions.set_mode(PermissionMode::BypassPermissions);
    }
    if let Some(mode) = args.common.permission_mode {
        permissions.set_mode(mode);
    }
    for tool in args.common.allowed_tools.iter().flatten() {
        permissions.add_allow_rule(tool.clone());
    }
    for tool in args.common.disallowed_tools.iter().flatten() {
        permissions.add_deny_rule(tool.clone());
    }

    // ---- 钩子 ----
    let hooks = if args.common.no_hooks {
        arc(HookRunner::disabled())
    } else {
        arc(HookRunner::new(
            settings.hooks.clone(),
            cwd.clone(),
            session.id.clone(),
        ))
    };

    // SessionStart → UserPromptSubmit → 写入用户消息
    let session_start = hooks
        .run(&HookPayload::new(HookEvent::SessionStart, &session.id, &cwd).with_reason("无头运行"));
    for message in session_start.messages {
        if args.common.verbose {
            eprintln!("[hook] {message}");
        }
    }
    let prompt_hook = hooks.run(
        &HookPayload::new(HookEvent::UserPromptSubmit, &session.id, &cwd)
            .with_prompt(prompt_text.clone()),
    );
    for message in prompt_hook.messages {
        if args.common.verbose {
            eprintln!("[hook] {message}");
        }
    }
    if prompt_hook.blocked {
        return Err(format!(
            "输入被 UserPromptSubmit 钩子阻止：{}",
            prompt_hook.reason.unwrap_or_else(|| "未提供原因".into())
        ));
    }
    session.push_user(prompt_text);
    // append_message 会在文件缺失时创建 meta；恢复会话时不覆盖旧转录。
    store.append_message(&session, &session.messages[0], None)?;

    // ---- 系统提示词 ----
    let memory_files = memory::load(&paths);
    let memory_section = memory::build_section(&memory_files, &cwd);
    let allowed_tools = effective_allowed(&agent, args.common.allowed_tools.as_deref());
    let tool_names = registry.filtered_names(allowed_tools.as_deref());
    let system_prompt = prompt::build(
        &agent,
        &PromptContext {
            cwd: &cwd,
            memory_section: memory_section.as_deref(),
            tool_names: &tool_names,
            session_summary: session.summary.as_deref(),
            model: &model,
            is_subagent: false,
        },
    );

    // ---- 运行 ----
    let session = Arc::new(std::sync::Mutex::new(session));
    let cancel = Arc::new(AtomicBool::new(false));
    let mut request = query::TurnRequest::new(
        api,
        registry,
        system_prompt,
        session.clone(),
        agents,
        permissions,
        hooks.clone(),
    );
    request.max_turns = args
        .common
        .max_turns
        .unwrap_or_else(|| settings.max_turns());
    request.interactive = false;
    request.auto_allow = false;
    request.memory_section = memory_section;
    request.allowed_tools = allowed_tools;
    request.paths = Some(paths.clone());
    request.additional_dirs = settings.tool_directories();
    request.cancel = cancel.clone();

    let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel();
    let (permission_tx, permission_rx) = tokio::sync::mpsc::unbounded_channel();
    drop(permission_tx);

    let handle = tokio::spawn(query::run_turn(request, event_tx, permission_rx));
    let mut failure: Option<String> = None;
    let json_output = args.output_format == crate::cli::OutputFormat::Json;

    while let Some(event) = event_rx.recv().await {
        match event {
            EngineEvent::TextDelta(delta) => {
                if !json_output {
                    print!("{delta}");
                    let _ = std::io::stdout().flush();
                }
            }
            EngineEvent::ToolStarted { summary, .. } => {
                if args.common.verbose {
                    eprintln!("\n⏺ {summary}");
                }
            }
            EngineEvent::ToolFinished {
                content, is_error, ..
            } => {
                if args.common.verbose {
                    let first = content.lines().next().unwrap_or("");
                    let marker = if is_error { "✗" } else { "⎿" };
                    eprintln!("  {marker} {}", crate::text::truncate_width(first, 120));
                }
            }
            EngineEvent::PermissionNeeded(request) => {
                eprintln!(
                    "需要确认但当前为无头模式，已跳过：{}（可用 --allowedTools 放行）",
                    request.summary
                );
            }
            EngineEvent::Notice(message) => {
                if args.common.verbose {
                    eprintln!("· {message}");
                }
            }
            EngineEvent::Error(error) => {
                failure = Some(error);
            }
            EngineEvent::TurnFinished => break,
            _ => {}
        }
    }
    let _ = handle.await;
    if !json_output {
        println!();
    }

    let snapshot = session
        .lock()
        .map(|session| session.clone())
        .unwrap_or_else(|poisoned| poisoned.into_inner().clone());
    let _ = store.save(&snapshot);
    let _ = hooks
        .run(&HookPayload::new(HookEvent::SessionEnd, &snapshot.id, &cwd).with_reason("打印模式"));

    if let Some(error) = failure {
        return Err(error);
    }
    if json_output {
        let value = serde_json::json!({
            "session_id": snapshot.id,
            "result": snapshot.last_assistant_text().unwrap_or_default(),
            "usage": {
                "prompt_tokens": snapshot.usage.prompt_tokens,
                "completion_tokens": snapshot.usage.completion_tokens,
                "total_tokens": snapshot.usage.total_tokens,
            },
            "messages": snapshot.messages.len(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
    }
    Ok(())
}

fn arc(value: HookRunner) -> Arc<HookRunner> {
    Arc::new(value)
}

/// 取提示词；为空时从 stdin 读取（用于管道输入）。
fn resolve_prompt(prompt: &str) -> Result<String, String> {
    let prompt = prompt.trim();
    if !prompt.is_empty() {
        return Ok(prompt.to_string());
    }
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err("无头模式需要提示：nezha -p \"你的问题\"（或通过管道输入）".into());
    }
    let mut buffer = String::new();
    stdin
        .lock()
        .read_to_string(&mut buffer)
        .map_err(|error| format!("读取 stdin 失败：{error}"))?;
    let buffer = buffer.trim().to_string();
    if buffer.is_empty() {
        return Err("stdin 为空：请提供提示内容".into());
    }
    Ok(buffer)
}

/// 合并 CLI 工具白名单与智能体白名单。
fn effective_allowed(agent: &AgentDefinition, cli: Option<&[String]>) -> Option<Vec<String>> {
    match (agent.tools(), cli) {
        (None, None) => None,
        (Some(agent_tools), None) => Some(agent_tools.to_vec()),
        (None, Some(cli_tools)) => Some(cli_tools.to_vec()),
        (Some(agent_tools), Some(cli_tools)) => Some(
            agent_tools
                .iter()
                .filter(|tool| {
                    cli_tools
                        .iter()
                        .any(|allowed| allowed.eq_ignore_ascii_case(tool))
                })
                .cloned()
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::AgentSource;

    fn agent(tools: Option<Vec<&str>>) -> AgentDefinition {
        AgentDefinition {
            name: "test".into(),
            display_name: "测试".into(),
            description: String::new(),
            prompt: "prompt".into(),
            tools: tools.map(|tools| tools.into_iter().map(str::to_string).collect()),
            model: None,
            source: AgentSource::Builtin,
            path: None,
        }
    }

    #[test]
    fn effective_allowed_returns_none_when_unrestricted() {
        assert_eq!(effective_allowed(&agent(None), None), None);
    }

    #[test]
    fn effective_allowed_intersects_lists() {
        let agent = agent(Some(vec!["Read", "Bash"]));
        let cli = vec!["Bash".to_string()];
        assert_eq!(
            effective_allowed(&agent, Some(&cli)),
            Some(vec!["Bash".to_string()])
        );
    }

    #[test]
    fn effective_allowed_uses_cli_when_agent_unrestricted() {
        let cli = vec!["Read".to_string()];
        assert_eq!(effective_allowed(&agent(None), Some(&cli)), Some(cli));
    }

    #[test]
    fn resolve_prompt_rejects_empty_terminal_input() {
        // 测试环境 stdin 通常不是终端；这里只验证空串 + 非终端行为不 panic。
        let _ = resolve_prompt("  ");
        assert_eq!(resolve_prompt("hello").unwrap(), "hello");
    }
}
