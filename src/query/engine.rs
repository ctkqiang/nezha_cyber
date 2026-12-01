//! 查询引擎 —— 智能体循环（模型 → 工具 → 结果 → 模型）。
//!
//! 一次 [`run_turn`] 完成「用户输入 → 最终回复」的全过程：
//!
//! 1. 组装 API 消息（系统提示词 + 会话历史）。
//! 2. 流式请求模型，边收边把文本增量发给界面。
//! 3. 若模型请求工具：钩子 → 权限 → 执行 → 结果回填 → 继续下一轮。
//! 4. 没有工具调用时结束，写入 transcript。
//!
//! 权限询问通过独立的通道与界面交互：引擎发
//! [`EngineEvent::PermissionNeeded`]，界面回复 [`PermissionReply`]。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::agents::{self, AgentDefinition};
use crate::api::client::{ApiClient, StreamEvent};
use crate::api::types::{ApiMessage, Message, ToolCall, Usage};
use crate::config::paths::ConfigPaths;
use crate::config::update_local;
use crate::hooks::{matcher_matches, HookEvent, HookPayload, HookRunner};
use crate::permissions::{suggest_rule, Decision, PermissionEngine};
use crate::query::prompt::{self, PromptContext};
use crate::session::{Session, TranscriptStore};
use crate::tools::{TodoItem, ToolContext, ToolDisplay, ToolOutput, ToolRegistry};

/// 界面对权限询问的回复。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionReply {
    /// 允许本次调用；`remember` 为 true 时写入 allow 规则。
    Allow { remember: bool },
    /// 拒绝本次调用。
    Deny { reason: Option<String> },
}

/// 权限询问详情，界面据此渲染弹窗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRequest {
    pub call_id: String,
    pub tool: String,
    pub summary: String,
    pub detail: Option<String>,
    pub reason: String,
    /// 「始终允许」时写入的规则，例如 `Bash(nmap:*)`。
    pub rule_hint: String,
}

/// 引擎 → 界面事件。
#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// 开始一轮模型请求（用于启动 spinner）。
    TurnStarted,
    /// 文本增量。
    TextDelta(String),
    /// 助手消息已落盘（界面应清空流式缓冲）。
    AssistantCommitted,
    /// 工具开始执行。
    ToolStarted {
        call_id: String,
        name: String,
        summary: String,
        input: Value,
    },
    /// 需要用户确认。
    PermissionNeeded(PermissionRequest),
    /// 确认已完成（界面关闭弹窗）。
    PermissionResolved { call_id: String, allowed: bool },
    /// 工具执行完成（结果已写入会话）。
    ToolFinished {
        call_id: String,
        name: String,
        summary: String,
        is_error: bool,
        content: String,
    },
    /// 任务清单更新。
    TodosUpdated(Vec<TodoItem>),
    /// 提示信息（钩子输出、子智能体进度等）。
    Notice(String),
    /// 本轮 token 用量。
    Usage(Usage),
    /// 错误。
    Error(String),
    /// 本次 turn 结束。
    TurnFinished,
}

/// 一次 turn 的完整配置。
pub struct TurnRequest {
    pub api: ApiClient,
    pub registry: Arc<ToolRegistry>,
    pub system_prompt: String,
    pub session: Arc<Mutex<Session>>,
    pub agents: Arc<Vec<AgentDefinition>>,
    pub permissions: PermissionEngine,
    pub hooks: Arc<HookRunner>,
    pub transcript: Option<Arc<TranscriptStore>>,
    pub max_turns: u32,
    /// 是否允许弹出权限询问。
    pub interactive: bool,
    /// 非交互模式下 Ask 是否放行（子智能体使用）。
    pub auto_allow: bool,
    pub memory_section: Option<String>,
    pub todos: Arc<Mutex<Vec<TodoItem>>>,
    pub cancel: Arc<AtomicBool>,
    pub allowed_tools: Option<Vec<String>>,
    pub paths: Option<ConfigPaths>,
    pub additional_dirs: Vec<PathBuf>,
    /// 子智能体嵌套深度。
    pub depth: usize,
}

impl TurnRequest {
    /// 以最小必需字段创建请求，其余使用默认值。
    pub fn new(
        api: ApiClient,
        registry: Arc<ToolRegistry>,
        system_prompt: impl Into<String>,
        session: Arc<Mutex<Session>>,
        agents: Arc<Vec<AgentDefinition>>,
        permissions: PermissionEngine,
        hooks: Arc<HookRunner>,
    ) -> Self {
        Self {
            api,
            registry,
            system_prompt: system_prompt.into(),
            session,
            agents,
            permissions,
            hooks,
            transcript: None,
            max_turns: crate::config::DEFAULT_MAX_TURNS,
            interactive: true,
            auto_allow: false,
            memory_section: None,
            todos: Arc::new(Mutex::new(Vec::new())),
            cancel: Arc::new(AtomicBool::new(false)),
            allowed_tools: None,
            paths: None,
            additional_dirs: Vec::new(),
            depth: 0,
        }
    }

    pub fn cwd(&self) -> PathBuf {
        lock_session(&self.session).cwd.clone()
    }

    pub fn session_id(&self) -> String {
        lock_session(&self.session).id.clone()
    }

    fn tool_context(&self, cwd: &Path) -> ToolContext {
        ToolContext {
            cwd: cwd.to_path_buf(),
            additional_dirs: self.additional_dirs.clone(),
            session_id: self.session_id(),
            cancel: self.cancel.clone(),
            todos: self.todos.clone(),
            depth: self.depth,
        }
    }
}

fn lock_session(session: &Arc<Mutex<Session>>) -> MutexGuard<'_, Session> {
    session
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 盒装的 future，用于打断 `run_turn` ↔ `run_subagent` 的异步递归类型。
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// 运行一次 turn。函数返回后一定会发送 [`EngineEvent::TurnFinished`]。
///
/// 返回盒装 future 而不是 `async fn`：`Task` 工具会在执行中再次调用
/// `run_turn`，直接递归会让编译器无法推断 future 的大小与 `Send`。
pub fn run_turn(
    request: TurnRequest,
    events: UnboundedSender<EngineEvent>,
    mut permissions: UnboundedReceiver<(String, PermissionReply)>,
) -> BoxFuture<()> {
    Box::pin(async move {
        let result = run_inner(request, &events, &mut permissions).await;
        if let Err(error) = result {
            let _ = events.send(EngineEvent::Error(error));
        }
        let _ = events.send(EngineEvent::TurnFinished);
    })
}

async fn run_inner(
    req: TurnRequest,
    events: &UnboundedSender<EngineEvent>,
    permissions: &mut UnboundedReceiver<(String, PermissionReply)>,
) -> Result<(), String> {
    let cwd = req.cwd();
    let session_id = req.session_id();
    let mut permission_engine = req.permissions.clone();

    let tool_definitions = req.registry.definitions(req.allowed_tools.as_deref());
    let api_tools = if tool_definitions.is_empty() {
        None
    } else {
        Some(tool_definitions)
    };

    let mut iteration: u32 = 0;
    loop {
        iteration += 1;
        if iteration > req.max_turns {
            let _ = events.send(EngineEvent::Notice(format!(
                "已达到单轮最大工具往返次数（{}），停止自动继续",
                req.max_turns
            )));
            break;
        }
        if req.cancel.load(Ordering::Relaxed) {
            break;
        }

        let api_messages = {
            let session = lock_session(&req.session);
            let mut messages = Vec::with_capacity(session.messages.len() + 1);
            messages.push(ApiMessage {
                role: "system".into(),
                content: req.system_prompt.clone(),
                tool_calls: None,
                tool_call_id: None,
                name: None,
            });
            messages.extend(session.api_messages());
            messages
        };

        let (stream_tx, mut stream_rx) = tokio::sync::mpsc::unbounded_channel();
        req.api.stream(
            api_messages,
            api_tools.clone(),
            crate::api::client::DEFAULT_TEMPERATURE,
            stream_tx,
            req.cancel.clone(),
        );
        let _ = events.send(EngineEvent::TurnStarted);

        let mut text = String::new();
        let mut tool_calls: Vec<ToolCall> = Vec::new();
        let mut usage = Usage::default();
        let mut failure: Option<String> = None;

        loop {
            if req.cancel.load(Ordering::Relaxed) {
                break;
            }
            let Some(event) = stream_rx.recv().await else {
                break;
            };
            match event {
                StreamEvent::Start => {}
                StreamEvent::Text(delta) => {
                    text.push_str(&delta);
                    let _ = events.send(EngineEvent::TextDelta(delta));
                }
                StreamEvent::ToolCalls(calls) => tool_calls = calls,
                StreamEvent::Done(chunk_usage) => usage = chunk_usage,
                StreamEvent::Error(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }

        if let Some(error) = failure {
            if !text.trim().is_empty() {
                commit_assistant(&req, &text, Vec::new());
                let _ = events.send(EngineEvent::AssistantCommitted);
            }
            let _ = events.send(EngineEvent::Error(error));
            return Ok(());
        }

        if req.cancel.load(Ordering::Relaxed) {
            if !text.trim().is_empty() {
                commit_assistant(&req, &text, Vec::new());
                let _ = events.send(EngineEvent::AssistantCommitted);
            }
            let _ = events.send(EngineEvent::Notice("已取消本轮生成".into()));
            break;
        }

        commit_assistant(&req, &text, tool_calls.clone());
        {
            let mut session = lock_session(&req.session);
            session.add_usage(usage.clone());
        }
        let _ = events.send(EngineEvent::Usage(usage));
        let _ = events.send(EngineEvent::AssistantCommitted);

        if tool_calls.is_empty() {
            break;
        }

        for call in tool_calls {
            if req.cancel.load(Ordering::Relaxed) {
                break;
            }
            execute_tool_call(
                &req,
                &call,
                &mut permission_engine,
                events,
                permissions,
                &cwd,
                &session_id,
            )
            .await;
        }
    }

    // ---- Stop 钩子（一轮结束） ----
    let stop_hook = req
        .hooks
        .run(&HookPayload::new(HookEvent::Stop, &session_id, &cwd).with_reason("本轮结束"));
    for message in stop_hook.messages {
        let _ = events.send(EngineEvent::Notice(format!("[hook] {message}")));
    }
    Ok(())
}

fn commit_assistant(req: &TurnRequest, text: &str, tool_calls: Vec<ToolCall>) {
    let mut message = Message::assistant(text);
    if !tool_calls.is_empty() {
        message.tool_calls = Some(tool_calls);
    }
    {
        let mut session = lock_session(&req.session);
        session.push(message.clone());
        if let Some(store) = &req.transcript {
            let _ = store.append_message(&session, &message, None);
        }
    }
}

async fn execute_tool_call(
    req: &TurnRequest,
    call: &ToolCall,
    permission_engine: &mut PermissionEngine,
    events: &UnboundedSender<EngineEvent>,
    permissions: &mut UnboundedReceiver<(String, PermissionReply)>,
    cwd: &PathBuf,
    session_id: &str,
) {
    let name = call.function.name.clone();
    let input: Value = match serde_json::from_str::<Value>(&call.function.arguments) {
        Ok(value @ Value::Object(_)) => value,
        Ok(_) => json!({}),
        Err(error) => {
            let output = ToolOutput::error(format!("工具参数不是合法 JSON：{error}"));
            commit_tool_output(req, call, &output, events);
            return;
        }
    };

    if !req.registry.contains(&name) {
        let output = ToolOutput::error(format!("未知工具：{name}"));
        commit_tool_output(req, call, &output, events);
        return;
    }
    if !crate::tools::is_tool_allowed(&name, req.allowed_tools.as_deref()) {
        let output = ToolOutput::error(format!("工具 {name} 不在当前智能体的工具白名单中"));
        commit_tool_output(req, call, &output, events);
        return;
    }

    let summary = req.registry.summary(&name, &input);
    let kind = req.registry.kind(&name);

    // ---- PreToolUse 钩子 ----
    let pre_hook = req.hooks.run(
        &HookPayload::new(HookEvent::PreToolUse, session_id, cwd).with_tool(name.clone(), &input),
    );
    for message in &pre_hook.messages {
        let _ = events.send(EngineEvent::Notice(format!("[hook] {message}")));
    }
    if pre_hook.blocked {
        let output = ToolOutput::error(format!(
            "工具被钩子拦截：{}",
            pre_hook.reason.unwrap_or_else(|| "未提供原因".into())
        ));
        commit_tool_output(req, call, &output, events);
        return;
    }

    // ---- 权限 ----
    let evaluation = permission_engine.evaluate(&name, kind, &input);
    match evaluation.decision {
        Decision::Allow => {}
        Decision::Deny => {
            let output = ToolOutput::error(format!("权限拒绝：{}", evaluation.reason));
            commit_tool_output(req, call, &output, events);
            return;
        }
        Decision::Ask => {
            if !req.interactive {
                if !req.auto_allow {
                    let output = ToolOutput::error(
                        "需要确认，但当前是非交互模式，已跳过（可用 allow 规则或 --permission-mode 放行）",
                    );
                    commit_tool_output(req, call, &output, events);
                    return;
                }
            } else {
                let rule_hint = suggest_rule(&name, &input);
                let request = PermissionRequest {
                    call_id: call.id.clone(),
                    tool: name.clone(),
                    summary: summary.clone(),
                    detail: req.registry.detail(&name, &input),
                    reason: evaluation.reason.clone(),
                    rule_hint: rule_hint.clone(),
                };
                let _ = events.send(EngineEvent::PermissionNeeded(request));
                let reply = wait_for_permission(permissions, &req.cancel, &call.id).await;
                match reply {
                    Some(PermissionReply::Allow { remember }) => {
                        if remember {
                            permission_engine.add_allow_rule(rule_hint.clone());
                            if let Some(paths) = &req.paths {
                                let _ = persist_allow_rule(paths, &rule_hint);
                            }
                        }
                        let _ = events.send(EngineEvent::PermissionResolved {
                            call_id: call.id.clone(),
                            allowed: true,
                        });
                    }
                    Some(PermissionReply::Deny { reason }) => {
                        let _ = events.send(EngineEvent::PermissionResolved {
                            call_id: call.id.clone(),
                            allowed: false,
                        });
                        let output = ToolOutput::error(format!(
                            "用户拒绝了本次工具调用{}",
                            reason
                                .filter(|reason| !reason.trim().is_empty())
                                .map(|reason| format!("：{reason}"))
                                .unwrap_or_default()
                        ));
                        commit_tool_output(req, call, &output, events);
                        return;
                    }
                    None => {
                        let _ = events.send(EngineEvent::PermissionResolved {
                            call_id: call.id.clone(),
                            allowed: false,
                        });
                        let output = ToolOutput::error("确认等待被取消，工具未执行");
                        commit_tool_output(req, call, &output, events);
                        return;
                    }
                }
            }
        }
    }

    // ---- 执行 ----
    let _ = events.send(EngineEvent::ToolStarted {
        call_id: call.id.clone(),
        name: name.clone(),
        summary: summary.clone(),
        input: input.clone(),
    });

    let output = if name.eq_ignore_ascii_case("Task") {
        match run_subagent(req, &input, events).await {
            Ok(output) => output,
            Err(error) => error.to_result(),
        }
    } else {
        let registry = req.registry.clone();
        let context = req.tool_context(cwd);
        let tool_name = name.clone();
        let tool_input = input.clone();
        match tokio::task::spawn_blocking(move || {
            registry.execute(&tool_name, &tool_input, &context)
        })
        .await
        {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => error.to_result(),
            Err(join_error) => ToolOutput::error(format!("工具执行失败：{join_error}")),
        }
    };

    // ---- PostToolUse 钩子 ----
    let post_hook = req.hooks.run(
        &HookPayload::new(HookEvent::PostToolUse, session_id, cwd)
            .with_tool(name.clone(), &input)
            .with_tool_output(output.content.clone()),
    );
    for message in &post_hook.messages {
        let _ = events.send(EngineEvent::Notice(format!("[hook] {message}")));
    }
    let mut output = output;
    if post_hook.blocked {
        output.content.push_str(&format!(
            "\n[钩子] {}",
            post_hook.reason.unwrap_or_else(|| "被拦截".into())
        ));
    }

    if name.eq_ignore_ascii_case("TodoWrite") {
        let todos = req
            .todos
            .lock()
            .map(|todos| todos.clone())
            .unwrap_or_default();
        let _ = events.send(EngineEvent::TodosUpdated(todos));
    }

    commit_tool_output(req, call, &output, events);
}

fn commit_tool_output(
    req: &TurnRequest,
    call: &ToolCall,
    output: &ToolOutput,
    events: &UnboundedSender<EngineEvent>,
) {
    let mut message = Message::tool(&call.id, &output.content);
    message.name = Some(call.function.name.clone());
    let stored_display = output.display.clone().or({
        if output.is_error {
            Some(ToolDisplay::Error)
        } else {
            None
        }
    });
    {
        let mut session = lock_session(&req.session);
        if let Some(display) = &stored_display {
            session.tool_meta.insert(call.id.clone(), display.clone());
        }
        session.push(message.clone());
        if let Some(store) = &req.transcript {
            let _ = store.append_message(&session, &message, stored_display.as_ref());
        }
    }
    let _ = events.send(EngineEvent::ToolFinished {
        call_id: call.id.clone(),
        name: message.name.clone().unwrap_or_default(),
        summary: call.function.name.clone(),
        is_error: output.is_error,
        content: output.content.clone(),
    });
}

async fn wait_for_permission(
    receiver: &mut UnboundedReceiver<(String, PermissionReply)>,
    cancel: &Arc<AtomicBool>,
    call_id: &str,
) -> Option<PermissionReply> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        match tokio::time::timeout(Duration::from_millis(100), receiver.recv()).await {
            Ok(Some((id, reply))) => {
                if id == call_id {
                    return Some(reply);
                }
            }
            Ok(None) => return None,
            Err(_) => {}
        }
    }
}

/// 执行 Task 工具：派生子智能体。
async fn run_subagent(
    req: &TurnRequest,
    input: &Value,
    events: &UnboundedSender<EngineEvent>,
) -> Result<ToolOutput, crate::tools::ToolError> {
    use crate::tools::{optional_str, required_str, ToolError};

    if req.depth >= 2 {
        return Err(ToolError::Failed("子智能体嵌套超过 2 层，已拒绝".into()));
    }
    let prompt_text = required_str(input, "prompt")?;
    let subagent_type =
        optional_str(input, "subagent_type").unwrap_or_else(|| agents::DEFAULT_AGENT.to_string());
    let Some(agent) = agents::find(&req.agents, &subagent_type) else {
        let available: Vec<String> = req
            .agents
            .iter()
            .map(|agent| format!("{}（{}）", agent.name, agent.title()))
            .collect();
        return Err(ToolError::InvalidInput(format!(
            "未知子智能体：{subagent_type}。可用：{}",
            available.join("、")
        )));
    };

    let cwd = req.cwd();
    let tool_names = req.registry.filtered_names(agent.tools());
    let system_prompt = prompt::build(
        agent,
        &PromptContext {
            cwd: &cwd,
            memory_section: req.memory_section.as_deref(),
            tool_names: &tool_names,
            session_summary: None,
            model: req.api.model(),
            is_subagent: true,
        },
    );

    let mut child_session = Session::new(&cwd, req.api.model(), agent.name.clone());
    child_session.push_user(prompt_text.clone());
    let child_session = Arc::new(Mutex::new(child_session));

    let (child_events_tx, mut child_events_rx) = tokio::sync::mpsc::unbounded_channel();
    let (permission_tx, permission_rx) = tokio::sync::mpsc::unbounded_channel();
    drop(permission_tx);

    let child_request = TurnRequest {
        api: req.api.clone(),
        registry: req.registry.clone(),
        system_prompt,
        session: child_session.clone(),
        agents: req.agents.clone(),
        permissions: req.permissions.clone(),
        hooks: req.hooks.clone(),
        transcript: None,
        max_turns: req.max_turns.min(20),
        interactive: false,
        auto_allow: true,
        memory_section: req.memory_section.clone(),
        todos: req.todos.clone(),
        cancel: req.cancel.clone(),
        allowed_tools: agent.tools().map(|tools| tools.to_vec()),
        paths: req.paths.clone(),
        additional_dirs: req.additional_dirs.clone(),
        depth: req.depth + 1,
    };

    let handle = tokio::spawn(run_turn(child_request, child_events_tx, permission_rx));
    while let Some(event) = child_events_rx.recv().await {
        match event {
            EngineEvent::ToolStarted { summary, .. } => {
                let _ = events.send(EngineEvent::Notice(format!("↳ {summary}")));
            }
            EngineEvent::Error(error) => {
                let _ = events.send(EngineEvent::Notice(format!("子智能体出错：{error}")));
            }
            EngineEvent::Notice(message) => {
                let _ = events.send(EngineEvent::Notice(format!("  {message}")));
            }
            _ => {}
        }
    }
    let _ = handle.await;

    let subagent_stop = req.hooks.run(
        &HookPayload::new(HookEvent::SubagentStop, req.session_id(), &cwd)
            .with_reason(agent.name.clone()),
    );
    for message in subagent_stop.messages {
        let _ = events.send(EngineEvent::Notice(format!("[hook] {message}")));
    }

    let (text, usage) = {
        let child = lock_session(&child_session);
        (
            child
                .last_assistant_text()
                .map(str::to_string)
                .unwrap_or_else(|| "(子智能体没有输出)".into()),
            child.usage.clone(),
        )
    };

    // 子智能体的用量计入主会话。
    {
        let mut session = lock_session(&req.session);
        session.add_usage(usage);
    }

    Ok(ToolOutput::ok(format!(
        "子智能体「{}」已完成。\n\n{}",
        agent.title(),
        crate::tools::truncate_middle(&text, 30_000)
    )))
}

/// 把「始终允许」规则写入 `.nezha/settings.local.json`。
pub fn persist_allow_rule(paths: &ConfigPaths, rule: &str) -> Result<PathBuf, String> {
    update_local(paths, |settings| {
        settings.permissions.allow.push(rule.to_string());
        let mut seen = std::collections::BTreeSet::new();
        settings
            .permissions
            .allow
            .retain(|item| seen.insert(item.clone()));
    })
}

/// 判断某个钩子匹配器是否作用于工具（供界面展示）。
pub fn hook_applies(matcher: Option<&str>, tool: &str) -> bool {
    matcher_matches(matcher, Some(tool))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents;
    use crate::api::client::ApiConfig;
    use crate::hooks::HookRunner;
    use crate::permissions::PermissionMode;
    use crate::session::Session;

    fn request() -> TurnRequest {
        let session = Arc::new(Mutex::new(Session::new("/tmp", "m", "general-purpose")));
        TurnRequest::new(
            ApiClient::new(ApiConfig::new("http://127.0.0.1:1", "k", "m")),
            Arc::new(ToolRegistry::builtin()),
            "system",
            session,
            Arc::new(agents::builtin()),
            PermissionEngine::new(vec![], vec![], vec![], PermissionMode::Default),
            Arc::new(HookRunner::disabled()),
        )
    }

    #[test]
    fn turn_request_defaults_are_interactive() {
        let request = request();
        assert!(request.interactive);
        assert!(!request.auto_allow);
        assert_eq!(request.max_turns, crate::config::DEFAULT_MAX_TURNS);
        assert!(request.paths.is_none());
    }

    #[test]
    fn cwd_and_session_id_come_from_session() {
        let request = request();
        assert_eq!(request.cwd(), PathBuf::from("/tmp"));
        assert_eq!(request.session_id().len(), 36);
    }

    #[test]
    fn tool_context_inherits_cancel_and_todos() {
        let request = request();
        let context = request.tool_context(&PathBuf::from("/tmp"));
        assert_eq!(context.session_id, request.session_id());
        assert!(context.additional_dirs.is_empty());
        assert!(!context.cancel.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn persist_allow_rule_writes_local_settings() {
        let dir = std::env::temp_dir().join(format!("nezha-engine-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let written = persist_allow_rule(&paths, "Bash(nmap:*)").unwrap();
        assert!(written.exists());
        let text = std::fs::read_to_string(&written).unwrap();
        assert!(text.contains("Bash(nmap:*)"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn persist_allow_rule_deduplicates() {
        let dir = std::env::temp_dir().join(format!("nezha-engine-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        persist_allow_rule(&paths, "Read").unwrap();
        persist_allow_rule(&paths, "Read").unwrap();
        let text = std::fs::read_to_string(paths.local_settings_path()).unwrap();
        assert_eq!(text.matches("\"Read\"").count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
