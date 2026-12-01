//! 应用状态与交互逻辑 —— 事件驱动（非 Elm，单一可变 App）。
//!
//! `App` 持有会话、工具、权限、钩子与界面状态；按键处理、命令执行与
//! 引擎事件都在这里收敛。渲染层（[`crate::ui::render`]）只读 `App`。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use regex::Regex;
use tokio::sync::mpsc::UnboundedSender;

use crate::agents::{self, AgentDefinition};
use crate::api::client::{ApiClient, ApiConfig};
use crate::api::types::{Message, Pricing, Usage};
use crate::commands::{self, SlashCommand};
use crate::config::memory::{self, MemoryFile};
use crate::config::{Config, Settings};
use crate::hooks::{HookEvent, HookPayload, HookRunner};
use crate::models;
use crate::permissions::{Decision, PermissionEngine, PermissionMode};
use crate::process;
use crate::query::{self, EngineEvent, PermissionReply, PermissionRequest, TurnRequest};
use crate::session::{Session, SessionSummary, TranscriptStore};
use crate::tools::{TodoItem, ToolRegistry};
use crate::ui::completion::{self, Completion};
use crate::ui::input;
use crate::ui::theme::{self, Theme};

/// 默认定价（人民币 / 百万 token）。
pub const DEFAULT_PRICING: Pricing = Pricing {
    prompt_price_per_m: 2.0,
    completion_price_per_m: 8.0,
};

/// 启动选项。
#[derive(Debug, Clone, Default)]
pub struct AppOptions {
    pub no_mouse: bool,
    pub verbose: bool,
    /// CLI `--agent` 覆盖配置。
    pub agent: Option<String>,
}

/// 启动时如何处理历史会话。
#[derive(Debug, Clone)]
pub enum ResumeMode {
    /// 新会话。
    New,
    /// 继续当前项目最近的会话。
    Continue,
    /// 恢复指定 ID。
    Session(String),
}

/// 后台任务 → 界面的事件。
#[derive(Debug)]
pub enum UiEvent {
    Engine(EngineEvent),
    Compacted(Result<(String, Usage), String>),
    /// `/recap` 的异步摘要结果。
    Recap(Result<String, String>),
    Notice(String),
    BashDone {
        command: String,
        output: String,
        ok: bool,
    },
}

/// 输入框状态。
#[derive(Debug, Clone, Default)]
pub struct InputState {
    pub buffer: String,
    pub cursor: usize,
    pub history: Vec<String>,
    pub history_index: usize,
    pub draft: String,
}

impl InputState {
    pub fn clear(&mut self) {
        self.buffer.clear();
        self.cursor = 0;
        self.history_index = self.history.len();
    }

    pub fn push_history(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        if self.history.last() != Some(&text) {
            self.history.push(text);
            if self.history.len() > 100 {
                self.history.remove(0);
            }
        }
        self.history_index = self.history.len();
        self.draft.clear();
    }

    pub fn history_prev(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        if self.history_index == self.history.len() {
            self.draft = self.buffer.clone();
        }
        if self.history_index > 0 {
            self.history_index -= 1;
        }
        self.buffer = self.history[self.history_index].clone();
        self.cursor = self.buffer.len();
        true
    }

    pub fn history_next(&mut self) -> bool {
        if self.history_index >= self.history.len() {
            return false;
        }
        self.history_index += 1;
        self.buffer = if self.history_index == self.history.len() {
            self.draft.clone()
        } else {
            self.history[self.history_index].clone()
        };
        self.cursor = self.buffer.len();
        true
    }
}

/// 状态栏消息等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// 短暂的状态提示。
#[derive(Debug, Clone)]
pub struct Status {
    pub message: String,
    pub level: StatusLevel,
    /// 剩余 tick 数（100ms 一个）。
    pub ttl: u16,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            message: String::new(),
            level: StatusLevel::Info,
            ttl: 0,
        }
    }
}

impl Status {
    pub fn set(&mut self, level: StatusLevel, message: impl Into<String>) {
        self.message = message.into();
        self.level = level;
        self.ttl = match level {
            StatusLevel::Info => 40,
            StatusLevel::Success => 40,
            StatusLevel::Warning => 70,
            StatusLevel::Error => 120,
        };
    }

    pub fn tick(&mut self) {
        if self.ttl > 0 {
            self.ttl -= 1;
            if self.ttl == 0 {
                self.message.clear();
            }
        }
    }

    pub fn is_active(&self) -> bool {
        !self.message.is_empty()
    }
}

/// 流式输出状态。
#[derive(Debug, Default)]
pub struct Streaming {
    pub active: bool,
    pub started: Option<Instant>,
    pub text: String,
    pub cancel: Option<Arc<AtomicBool>>,
    pub current_tool: Option<String>,
}

/// 引擎句柄（保留权限回复通道）。
pub struct EngineHandle {
    pub permission_tx: UnboundedSender<(String, PermissionReply)>,
}

/// 选择菜单的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Model,
    Theme,
    Agent,
    Mode,
}

impl PickerKind {
    pub fn command(self) -> &'static str {
        match self {
            PickerKind::Model => "model",
            PickerKind::Theme => "theme",
            PickerKind::Agent => "agent",
            PickerKind::Mode => "mode",
        }
    }
}

/// 选择菜单的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerItem {
    pub label: String,
    pub detail: String,
    /// `None` 表示「自定义…」，选中后回到输入框让用户填写。
    pub value: Option<String>,
}

/// 弹窗。
#[derive(Debug, Clone)]
pub enum Dialog {
    Permission {
        request: PermissionRequest,
        selected: usize,
    },
    Help {
        scroll: usize,
    },
    Resume {
        sessions: Vec<SessionSummary>,
        selected: usize,
    },
    Picker {
        kind: PickerKind,
        selected: usize,
    },
}

impl Dialog {
    pub fn is_permission(&self) -> bool {
        matches!(self, Dialog::Permission { .. })
    }
}

/// 应用状态。
pub struct App {
    pub config: Config,
    pub settings: Settings,
    pub registry: Arc<ToolRegistry>,
    pub agents: Arc<Vec<AgentDefinition>>,
    pub commands: Vec<SlashCommand>,
    pub agent: AgentDefinition,
    pub session: Arc<Mutex<Session>>,
    pub transcript: Arc<TranscriptStore>,
    pub transcript_path: Option<PathBuf>,
    pub api: ApiClient,
    pub permissions: PermissionEngine,
    pub hooks: Arc<HookRunner>,
    pub memory: Vec<MemoryFile>,
    pub memory_section: Option<String>,
    pub todos: Arc<Mutex<Vec<TodoItem>>>,
    pub input: InputState,
    pub completion: Option<Completion>,
    pub streaming: Streaming,
    pub status: Status,
    pub dialog: Option<Dialog>,
    pub theme: Theme,
    pub theme_name: String,
    pub scroll: usize,
    pub max_scroll: usize,
    pub auto_scroll: bool,
    pub should_quit: bool,
    pub mouse_capture: bool,
    pub verbose: bool,
    pub tick: u64,
    pub engine: Option<EngineHandle>,
    /// 单次 turn 的命令级工具限制（自定义命令的 `allowed-tools`）。
    pub turn_allowed_tools: Option<Vec<String>>,
    pub started_at: Instant,
    pub last_usage: Usage,
}

impl App {
    /// 构建应用（加载配置、会话、记忆与钩子）。
    pub fn new(config: Config, resume: ResumeMode, options: AppOptions) -> Self {
        let settings = config.settings.clone();
        settings.apply_env();
        let paths = config.paths.clone();
        let cwd = paths.cwd.clone();

        let agents = Arc::new(agents::load(&paths));
        let command_list = commands::load(&paths);

        let store = Arc::new(TranscriptStore::for_paths(&paths));
        let mut warnings = config.warnings.clone();

        // ---- 会话 ----
        let mut loaded_session: Option<Session> = match &resume {
            ResumeMode::New => None,
            ResumeMode::Continue => store
                .latest()
                .and_then(|summary| store.load(&summary.path).ok()),
            ResumeMode::Session(id) => match store.load_id(id) {
                Ok(session) => Some(session),
                Err(error) => {
                    warnings.push(format!("恢复会话失败：{error}"));
                    None
                }
            },
        };

        let agent_name = options
            .agent
            .clone()
            .or_else(|| settings.agent())
            .or_else(|| {
                loaded_session
                    .as_ref()
                    .map(|session| session.agent.clone())
                    .filter(|name| !name.is_empty())
            })
            .unwrap_or_else(|| agents::DEFAULT_AGENT.to_string());
        let agent = agents::find(&agents, &agent_name)
            .cloned()
            .or_else(|| agents.first().cloned())
            .expect("至少有一个内置智能体");

        let model = settings.model();
        let session = loaded_session
            .take()
            .unwrap_or_else(|| Session::new(&cwd, &model, agent.name.clone()));

        // 恢复会话时以会话记录的模型 / 智能体为准。
        let agent = agents::find(&agents, &session.agent)
            .cloned()
            .unwrap_or(agent);
        let session_id = session.id.clone();
        let session = Arc::new(Mutex::new(session));

        // 别名（如 `flash`）先规范化为目录中的模型 ID，再创建转录文件。
        let initial_model = lock(&session).model.clone();
        let resolved = models::resolve(
            &initial_model,
            &settings,
            &config.api_base(),
            &config.api_key(),
        );
        {
            let mut session = lock(&session);
            session.model = resolved.id.clone();
        }

        if lock(&session).messages.is_empty() {
            if let Err(error) = store.create(&lock(&session)) {
                warnings.push(error);
            }
        }
        let transcript_path = Some(store.path_for(&session_id));

        let api = ApiClient::new(ApiConfig::new(
            resolved.base_url,
            resolved.api_key,
            resolved.id,
        ));
        let permissions = settings.permission_engine();
        let hooks = Arc::new(
            HookRunner::new(settings.hooks.clone(), cwd.clone(), session_id.clone())
                .with_transcript_path(transcript_path.clone()),
        );
        let memory_files = memory::load(&paths);
        let memory_section = memory::build_section(&memory_files, &cwd);

        let theme_name = settings.theme();
        let theme = theme::get(&theme_name);

        let mut app = Self {
            config,
            settings,
            registry: Arc::new(ToolRegistry::builtin()),
            agents,
            commands: command_list,
            agent,
            session,
            transcript: store,
            transcript_path,
            api,
            permissions,
            hooks,
            memory: memory_files,
            memory_section,
            todos: Arc::new(Mutex::new(Vec::new())),
            input: InputState::default(),
            completion: None,
            streaming: Streaming::default(),
            status: Status::default(),
            dialog: None,
            theme,
            theme_name,
            scroll: 0,
            max_scroll: 0,
            auto_scroll: true,
            should_quit: false,
            mouse_capture: !options.no_mouse,
            verbose: options.verbose,
            tick: 0,
            engine: None,
            turn_allowed_tools: None,
            started_at: Instant::now(),
            last_usage: Usage::default(),
        };

        // SessionStart 钩子
        let hook_outcome = app.hooks.run(
            &HookPayload::new(HookEvent::SessionStart, session_id, &cwd).with_reason("会话开始"),
        );
        for message in hook_outcome.messages {
            app.push_system(format!("[hook] {message}"));
        }

        for warning in warnings {
            app.push_system(format!("配置警告：{warning}"));
        }
        if !app.api.has_key() {
            let current_model = app.session_snapshot().model;
            if models::is_opencode(&current_model) {
                app.push_system(
                    "OpenCode 模型未配置密钥：免费模型可能仍可用（有额度限制）；常见 429/401 时设置 OPENCODE_API_KEY，或改用 OpenCode Go / 官方 DeepSeek 模型。",
                );
                app.status.set(StatusLevel::Warning, "OpenCode 未配置 Key");
            } else {
                app.push_system(
                    "未配置 API 密钥：请在 .env 或环境变量中设置 DEEPSEEK_TOKEN。可用 /doctor 自检。",
                );
                app.status.set(StatusLevel::Error, "缺少 DEEPSEEK_TOKEN");
            }
        } else if app.session_snapshot().messages.len() > 1 {
            app.status.set(
                StatusLevel::Info,
                format!("已恢复会话 {}", short_id(&app.session_snapshot().id)),
            );
        }

        app
    }

    fn session_guard(&self) -> MutexGuard<'_, Session> {
        lock(&self.session)
    }

    /// 渲染层使用的只读会话锁。
    pub fn session_lock(&self) -> MutexGuard<'_, Session> {
        lock(&self.session)
    }

    /// 克隆当前会话（渲染/只读场景）。
    pub fn session_snapshot(&self) -> Session {
        self.session_guard().clone()
    }

    pub fn cwd(&self) -> &Path {
        &self.config.paths.cwd
    }

    /// 构建系统提示词（每次 turn 重新生成，记忆与压缩摘要都可能变化）。
    pub fn build_prompt(&self) -> String {
        let session = self.session_guard();
        let tool_names = self
            .registry
            .filtered_names(self.effective_tools().as_deref());
        let context = query::prompt::PromptContext {
            cwd: self.cwd(),
            memory_section: self.memory_section.as_deref(),
            tool_names: &tool_names,
            session_summary: session.summary.as_deref(),
            model: &session.model,
            is_subagent: false,
        };
        query::prompt::build(&self.agent, &context)
    }

    /// 当前 turn 允许的工具（agent 白名单 ∩ 命令白名单）。
    pub fn effective_tools(&self) -> Option<Vec<String>> {
        match (&self.agent.tools, &self.turn_allowed_tools) {
            (None, None) => None,
            (Some(tools), None) => Some(tools.clone()),
            (None, Some(tools)) => Some(tools.clone()),
            (Some(agent_tools), Some(command_tools)) => Some(
                agent_tools
                    .iter()
                    .filter(|tool| {
                        command_tools
                            .iter()
                            .any(|allowed| allowed.eq_ignore_ascii_case(tool))
                    })
                    .cloned()
                    .collect(),
            ),
        }
    }

    /// 当前模型的定价。
    pub fn pricing(&self) -> Pricing {
        let model = self.session_guard().model.clone();
        models::pricing(&model)
    }

    /// 成本估算。
    pub fn cost(&self) -> f64 {
        let pricing = self.pricing();
        self.session_guard().usage.cost(&pricing)
    }

    // ------------------------------------------------------------------
    // 输入与提交
    // ------------------------------------------------------------------

    /// 提交输入框内容。
    pub fn submit_input(&mut self, ui_tx: &UnboundedSender<UiEvent>) {
        let raw = self.input.buffer.clone();
        self.submit(raw, ui_tx);
    }

    /// 提交一段文本：命令 / shell / 记忆 / 普通消息。
    pub fn submit(&mut self, raw: String, ui_tx: &UnboundedSender<UiEvent>) {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.input.push_history(trimmed.clone());
        self.input.clear();
        self.completion = None;

        if trimmed.starts_with('/') {
            self.run_command(&trimmed, ui_tx);
            return;
        }
        if let Some(command) = trimmed.strip_prefix('!') {
            self.run_bash_snippet(command.trim(), ui_tx);
            return;
        }
        if let Some(note) = trimmed.strip_prefix('#') {
            self.remember(note.trim());
            return;
        }
        if self.streaming.active {
            self.status
                .set(StatusLevel::Warning, "正在生成回复 · 按 Esc 取消");
            return;
        }

        let (expanded, attachments) = self.expand_attachments(&trimmed);
        if !self.check_user_prompt_hook(&expanded) {
            return;
        }
        let display = if attachments.is_empty() {
            None
        } else {
            Some(trimmed.clone())
        };
        self.enqueue_user_message(expanded, display, ui_tx);
        if !attachments.is_empty() {
            self.status.set(
                StatusLevel::Info,
                format!("已附加 {} 个文件", attachments.len()),
            );
        }
    }

    fn enqueue_user_message(
        &mut self,
        text: String,
        display: Option<String>,
        ui_tx: &UnboundedSender<UiEvent>,
    ) {
        let mut message = Message::user(&text);
        message.name = display;
        {
            let mut session = self.session_guard();
            session.push(message.clone());
            let _ = self.transcript.append_message(&session, &message, None);
        }
        self.auto_scroll = true;
        self.scroll = 0;
        self.start_turn(ui_tx);
    }

    fn start_turn(&mut self, ui_tx: &UnboundedSender<UiEvent>) {
        let session = self.session.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let prompt = self.build_prompt();

        let mut request = TurnRequest::new(
            self.api.clone(),
            self.registry.clone(),
            prompt,
            session,
            self.agents.clone(),
            self.permissions.clone(),
            self.hooks.clone(),
        );
        request.max_turns = self.settings.max_turns();
        request.transcript = Some(self.transcript.clone());
        request.memory_section = self.memory_section.clone();
        request.todos = self.todos.clone();
        request.cancel = cancel.clone();
        request.allowed_tools = self.effective_tools();
        request.paths = Some(self.config.paths.clone());
        request.additional_dirs = self.settings.tool_directories();
        request.interactive = true;

        let (permission_tx, permission_rx) = tokio::sync::mpsc::unbounded_channel();
        self.engine = Some(EngineHandle { permission_tx });
        self.streaming = Streaming {
            active: true,
            started: Some(Instant::now()),
            text: String::new(),
            cancel: Some(cancel),
            current_tool: None,
        };
        self.last_usage = Usage::default();
        self.dialog = None;

        let (engine_tx, mut engine_rx) = tokio::sync::mpsc::unbounded_channel();
        let forward = ui_tx.clone();
        tokio::spawn(async move {
            while let Some(event) = engine_rx.recv().await {
                if forward.send(UiEvent::Engine(event)).is_err() {
                    break;
                }
            }
        });
        tokio::spawn(query::run_turn(request, engine_tx, permission_rx));
    }

    /// 取消当前生成。
    pub fn cancel_turn(&mut self) {
        if let Some(cancel) = &self.streaming.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        if self.streaming.active {
            self.status.set(StatusLevel::Warning, "已取消生成");
        }
        if let Some(Dialog::Permission { request, .. }) = self.dialog.clone() {
            if let Some(engine) = &self.engine {
                let _ = engine
                    .permission_tx
                    .send((request.call_id, PermissionReply::Deny { reason: None }));
            }
            self.dialog = None;
        }
    }

    // ------------------------------------------------------------------
    // 后台事件
    // ------------------------------------------------------------------

    pub fn on_ui_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::Engine(event) => self.on_engine_event(event),
            UiEvent::Compacted(Ok((summary, usage))) => {
                let preview = crate::text::truncate_width(&summary, 120);
                {
                    let mut session = self.session_guard();
                    session.add_usage(usage);
                    session.apply_compaction(summary.clone());
                    let _ = self.transcript.append_summary(&session, &summary);
                    let _ = self.transcript.save(&session);
                }
                self.push_system(format!("上下文已压缩：{preview}"));
                self.status.set(StatusLevel::Success, "压缩完成");
            }
            UiEvent::Compacted(Err(error)) => {
                self.push_system(format!("压缩失败：{error}"));
                self.status.set(StatusLevel::Error, "压缩失败");
            }
            UiEvent::Recap(Ok(summary)) => {
                self.push_system(format!("会话摘要：{summary}"));
                self.status.set(StatusLevel::Success, "摘要已生成");
            }
            UiEvent::Recap(Err(error)) => {
                self.status
                    .set(StatusLevel::Error, format!("摘要失败：{error}"));
            }
            UiEvent::Notice(message) => self.push_system(message),
            UiEvent::BashDone {
                command,
                output,
                ok,
            } => {
                let text = if output.trim().is_empty() {
                    "(无输出)".to_string()
                } else {
                    crate::tools::truncate_middle(output.trim_end(), 20_000)
                };
                let mut content = format!("运行命令 `{command}`：\n\n```\n{text}\n```\n");
                if !ok {
                    content.push_str("\n（命令执行失败）");
                }
                let mut message = Message::user(content);
                message.name = Some(format!("! {command}"));
                {
                    let mut session = self.session_guard();
                    session.push(message.clone());
                    let _ = self.transcript.append_message(&session, &message, None);
                }
                self.auto_scroll = true;
                self.status.set(
                    if ok {
                        StatusLevel::Success
                    } else {
                        StatusLevel::Warning
                    },
                    if ok {
                        "命令执行完成"
                    } else {
                        "命令执行失败"
                    },
                );
            }
        }
    }

    fn on_engine_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::TurnStarted => {
                self.streaming.active = true;
                if self.streaming.started.is_none() {
                    self.streaming.started = Some(Instant::now());
                }
            }
            EngineEvent::TextDelta(delta) => {
                self.streaming.text.push_str(&delta);
                self.auto_scroll = true;
            }
            EngineEvent::AssistantCommitted => {
                self.streaming.text.clear();
            }
            EngineEvent::ToolStarted { summary, .. } => {
                self.streaming.current_tool = Some(summary);
                self.streaming.started = Some(Instant::now());
            }
            EngineEvent::PermissionNeeded(request) => {
                self.status.set(
                    StatusLevel::Warning,
                    "等待确认 · 1 允许 / 2 始终允许 / 3 拒绝",
                );
                self.dialog = Some(Dialog::Permission {
                    request,
                    selected: 0,
                });
            }
            EngineEvent::PermissionResolved { .. } => {
                if self
                    .dialog
                    .as_ref()
                    .map(Dialog::is_permission)
                    .unwrap_or(false)
                {
                    self.dialog = None;
                }
            }
            EngineEvent::ToolFinished { .. } => {
                self.streaming.current_tool = None;
                self.streaming.started = Some(Instant::now());
            }
            EngineEvent::TodosUpdated(_) => {}
            EngineEvent::Notice(message) => self.push_system(message),
            EngineEvent::Usage(usage) => {
                self.last_usage = usage;
            }
            EngineEvent::Error(error) => {
                self.streaming.active = false;
                self.streaming.current_tool = None;
                self.push_system(format!("错误：{error}"));
                self.status.set(StatusLevel::Error, "请求失败");
                let model = self.session_guard().model.clone();
                if models::is_opencode(&model)
                    && (error.contains("429") || error.contains("Free") || error.contains("401"))
                {
                    self.push_system(
                        "OpenCode 免费模型提示：设置 OPENCODE_API_KEY 后重试；仍失败可改用 OpenCode Go 或官方 DeepSeek 模型。",
                    );
                }
            }
            EngineEvent::TurnFinished => {
                self.streaming.active = false;
                self.streaming.text.clear();
                self.streaming.current_tool = None;
                self.streaming.cancel = None;
                self.streaming.started = None;
                self.engine = None;
                self.turn_allowed_tools = None;
                self.auto_scroll = true;
                self.save_session();
                let total = self.session_guard().usage.total_tokens;
                self.status
                    .set(StatusLevel::Success, format!("完成 · {total} 词元"));
            }
        }
    }

    /// 状态列消息写入会话（只保存在本地转录，不发送给模型）。
    pub fn push_system(&mut self, text: impl Into<String>) {
        let message = Message::system(text);
        {
            let mut session = self.session_guard();
            session.push(message.clone());
            let _ = self.transcript.append_message(&session, &message, None);
        }
        self.auto_scroll = true;
    }

    /// 定时器：状态提示倒计时与 spinner。
    pub fn tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.status.tick();
    }

    /// 关闭前取消生成、保存并触发 SessionEnd 钩子。
    pub fn shutdown(&mut self) {
        if let Some(cancel) = &self.streaming.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        let session_id = self.session_guard().id.clone();
        self.hooks.run(
            &HookPayload::new(HookEvent::SessionEnd, session_id, self.cwd())
                .with_reason("会话结束"),
        );
        self.save_session();
    }

    fn save_session(&self) {
        let session = self.session_guard();
        let _ = self.transcript.save(&session);
    }

    // ------------------------------------------------------------------
    // 键盘
    // ------------------------------------------------------------------

    /// 处理按键，返回是否需要重绘。
    pub fn handle_key(&mut self, key: KeyEvent, ui_tx: &UnboundedSender<UiEvent>) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        // Ctrl+C：取消生成 / 清空输入 / 退出
        if control && matches!(key.code, KeyCode::Char('c')) {
            if self.streaming.active {
                self.cancel_turn();
            } else if !self.input.buffer.is_empty() {
                self.input.clear();
                self.completion = None;
            } else {
                self.should_quit = true;
            }
            return true;
        }
        if control && matches!(key.code, KeyCode::Char('d')) {
            self.should_quit = true;
            return true;
        }
        // Ctrl+L：清屏（等价 /clear）
        if control && matches!(key.code, KeyCode::Char('l')) {
            self.clear_session();
            return true;
        }

        if self.dialog.is_some() {
            return self.handle_dialog_key(key);
        }

        // Shift+Tab 切换权限模式
        if key.code == KeyCode::BackTab {
            let mode = self.permissions.cycle_mode();
            self.status
                .set(StatusLevel::Info, format!("权限模式：{}", mode.label()));
            return true;
        }

        if key.code == KeyCode::Esc {
            if self.completion.is_some() {
                self.completion = None;
            } else if self.streaming.active {
                self.cancel_turn();
            } else if !self.input.buffer.is_empty() {
                self.input.clear();
                self.completion = None;
            }
            return true;
        }

        // Enter：提交或补全
        if key.code == KeyCode::Enter && !shift && !alt {
            if let Some(completion) = self.completion.clone() {
                if completion.kind == completion::CompletionKind::File {
                    completion::apply(&mut self.input.buffer, &mut self.input.cursor, &completion);
                    self.refresh_completion();
                    return true;
                }
                let typed = self
                    .input
                    .buffer
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches('/')
                    .to_string();
                let exact = commands::find(&self.commands, &typed)
                    .map(|command| commands::canonical_name(&typed) == command.name)
                    .unwrap_or(false);
                if !exact {
                    completion::apply(&mut self.input.buffer, &mut self.input.cursor, &completion);
                    self.refresh_completion();
                    return true;
                }
            }
            self.submit_input(ui_tx);
            return true;
        }
        if (key.code == KeyCode::Enter && (shift || alt))
            || (control && matches!(key.code, KeyCode::Char('j')))
        {
            input::insert_newline(&mut self.input.buffer, &mut self.input.cursor);
            self.after_input_change();
            return true;
        }

        if key.code == KeyCode::Tab {
            if let Some(completion) = self.completion.clone() {
                completion::apply(&mut self.input.buffer, &mut self.input.cursor, &completion);
            }
            self.refresh_completion();
            return true;
        }

        if key.code == KeyCode::Up {
            if let Some(completion) = &mut self.completion {
                completion.move_selection(-1);
            } else if self.input.buffer.is_empty() && self.input.history_prev() {
                self.refresh_completion();
            } else {
                self.scroll_up(1);
            }
            return true;
        }
        if key.code == KeyCode::Down {
            if let Some(completion) = &mut self.completion {
                completion.move_selection(1);
            } else if self.input.history_index < self.input.history.len()
                && self.input.history_next()
            {
                self.refresh_completion();
            } else {
                self.scroll_down(1);
            }
            return true;
        }
        if key.code == KeyCode::PageUp {
            if let Some(completion) = &mut self.completion {
                for _ in 0..10 {
                    completion.move_selection(-1);
                }
            } else {
                self.scroll_up(10);
            }
            return true;
        }
        if key.code == KeyCode::PageDown {
            if let Some(completion) = &mut self.completion {
                for _ in 0..10 {
                    completion.move_selection(1);
                }
            } else {
                self.scroll_down(10);
            }
            return true;
        }
        if key.code == KeyCode::Home {
            if alt {
                self.auto_scroll = false;
                self.scroll = 0;
            } else {
                input::line_start(&self.input.buffer, &mut self.input.cursor);
            }
            return true;
        }
        if key.code == KeyCode::End {
            if alt {
                self.auto_scroll = true;
            } else {
                input::line_end(&self.input.buffer, &mut self.input.cursor);
            }
            return true;
        }

        if key.code == KeyCode::Char('?') && self.input.buffer.is_empty() && !control {
            self.dialog = Some(Dialog::Help { scroll: 0 });
            return true;
        }

        match key.code {
            KeyCode::Char(ch) if !control => {
                input::insert_char(&mut self.input.buffer, &mut self.input.cursor, ch);
                self.after_input_change();
                true
            }
            KeyCode::Backspace => {
                if alt || control {
                    input::delete_word_backward(&mut self.input.buffer, &mut self.input.cursor);
                } else {
                    input::backspace(&mut self.input.buffer, &mut self.input.cursor);
                }
                self.after_input_change();
                true
            }
            KeyCode::Delete => {
                input::delete_forward(&mut self.input.buffer, &mut self.input.cursor);
                self.after_input_change();
                true
            }
            KeyCode::Left => {
                if alt || control {
                    input::move_word_left(&self.input.buffer, &mut self.input.cursor);
                } else {
                    input::move_left(&self.input.buffer, &mut self.input.cursor);
                }
                true
            }
            KeyCode::Right => {
                if alt || control {
                    input::move_word_right(&self.input.buffer, &mut self.input.cursor);
                } else {
                    input::move_right(&self.input.buffer, &mut self.input.cursor);
                }
                true
            }
            KeyCode::Char('a') if control => {
                input::line_start(&self.input.buffer, &mut self.input.cursor);
                true
            }
            KeyCode::Char('e') if control => {
                input::line_end(&self.input.buffer, &mut self.input.cursor);
                true
            }
            KeyCode::Char('u') if control => {
                self.input.clear();
                self.completion = None;
                true
            }
            _ => false,
        }
    }

    fn after_input_change(&mut self) {
        self.input.history_index = self.input.history.len();
        self.refresh_completion();
    }

    fn refresh_completion(&mut self) {
        self.completion = completion::detect(
            &self.input.buffer,
            self.input.cursor,
            &self.commands,
            self.cwd(),
        );
    }

    fn scroll_up(&mut self, amount: usize) {
        if self.auto_scroll {
            self.auto_scroll = false;
            self.scroll = self.max_scroll.saturating_sub(amount);
        } else {
            self.scroll = self.scroll.saturating_sub(amount);
        }
    }

    fn scroll_down(&mut self, amount: usize) {
        if self.auto_scroll {
            return;
        }
        if self.scroll + amount >= self.max_scroll {
            self.auto_scroll = true;
            self.scroll = 0;
        } else {
            self.scroll += amount;
        }
    }

    fn handle_dialog_key(&mut self, key: KeyEvent) -> bool {
        match self.dialog.clone() {
            Some(Dialog::Permission { selected, .. }) => {
                let reply = match key.code {
                    KeyCode::Char('1') | KeyCode::Char('y') | KeyCode::Char('Y') => {
                        Some(PermissionReply::Allow { remember: false })
                    }
                    KeyCode::Char('2') | KeyCode::Char('a') | KeyCode::Char('A') => {
                        Some(PermissionReply::Allow { remember: true })
                    }
                    KeyCode::Char('3') | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        Some(PermissionReply::Deny { reason: None })
                    }
                    KeyCode::Enter => Some(match selected {
                        0 => PermissionReply::Allow { remember: false },
                        1 => PermissionReply::Allow { remember: true },
                        _ => PermissionReply::Deny { reason: None },
                    }),
                    KeyCode::Up => {
                        if let Some(Dialog::Permission { selected, .. }) = &mut self.dialog {
                            *selected = selected.saturating_sub(1);
                        }
                        None
                    }
                    KeyCode::Down => {
                        if let Some(Dialog::Permission { selected, .. }) = &mut self.dialog {
                            *selected = (*selected + 1).min(2);
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(reply) = reply {
                    self.reply_permission(reply);
                }
            }
            Some(Dialog::Help { scroll }) => match key.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Enter => {
                    self.dialog = None;
                }
                KeyCode::Up => {
                    self.dialog = Some(Dialog::Help {
                        scroll: scroll.saturating_sub(1),
                    });
                }
                KeyCode::Down => {
                    self.dialog = Some(Dialog::Help { scroll: scroll + 1 });
                }
                KeyCode::PageUp => {
                    self.dialog = Some(Dialog::Help {
                        scroll: scroll.saturating_sub(10),
                    });
                }
                KeyCode::PageDown => {
                    self.dialog = Some(Dialog::Help {
                        scroll: scroll + 10,
                    });
                }
                _ => {}
            },
            Some(Dialog::Resume { sessions, selected }) => match key.code {
                KeyCode::Esc => self.dialog = None,
                KeyCode::Up => {
                    self.dialog = Some(Dialog::Resume {
                        sessions,
                        selected: selected.saturating_sub(1),
                    });
                }
                KeyCode::Down => {
                    let next = if selected + 1 < sessions.len() {
                        selected + 1
                    } else {
                        selected
                    };
                    self.dialog = Some(Dialog::Resume {
                        sessions,
                        selected: next,
                    });
                }
                KeyCode::Enter => {
                    if let Some(summary) = sessions.get(selected) {
                        let path = summary.path.clone();
                        self.dialog = None;
                        self.load_session_from(&path);
                    }
                }
                _ => {}
            },
            Some(Dialog::Picker { kind, selected }) => {
                let count = self.picker_items(kind).len();
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.dialog = None,
                    KeyCode::Up => {
                        self.dialog = Some(Dialog::Picker {
                            kind,
                            selected: selected.saturating_sub(1),
                        });
                    }
                    KeyCode::Down => {
                        self.dialog = Some(Dialog::Picker {
                            kind,
                            selected: if selected + 1 < count {
                                selected + 1
                            } else {
                                selected
                            },
                        });
                    }
                    KeyCode::PageUp => {
                        self.dialog = Some(Dialog::Picker {
                            kind,
                            selected: selected.saturating_sub(5),
                        });
                    }
                    KeyCode::PageDown => {
                        self.dialog = Some(Dialog::Picker {
                            kind,
                            selected: (selected + 5).min(count.saturating_sub(1)),
                        });
                    }
                    KeyCode::Enter => self.apply_picker(kind, selected),
                    _ => {}
                }
            }
            None => return false,
        }
        true
    }

    fn reply_permission(&mut self, reply: PermissionReply) {
        let Some(Dialog::Permission { request, .. }) = self.dialog.clone() else {
            return;
        };
        if let Some(engine) = &self.engine {
            let _ = engine
                .permission_tx
                .send((request.call_id.clone(), reply.clone()));
        }
        if let PermissionReply::Allow { remember: true } = reply {
            self.permissions.add_allow_rule(request.rule_hint.clone());
        }
        self.dialog = None;
        self.status.set(
            StatusLevel::Info,
            match reply {
                PermissionReply::Allow { remember: true } => {
                    format!("已允许并记住规则：{}", request.rule_hint)
                }
                PermissionReply::Allow { .. } => "已允许本次调用".to_string(),
                PermissionReply::Deny { .. } => "已拒绝本次调用".to_string(),
            },
        );
    }

    /// 触发 UserPromptSubmit 钩子；返回 false 表示应阻止本次输入。
    fn check_user_prompt_hook(&mut self, prompt: &str) -> bool {
        let session_id = self.session_guard().id.clone();
        let payload = HookPayload::new(HookEvent::UserPromptSubmit, session_id, self.cwd())
            .with_prompt(prompt);
        let outcome = self.hooks.run(&payload);
        for message in outcome.messages {
            self.push_system(format!("[hook] {message}"));
        }
        if outcome.blocked {
            self.push_system(format!(
                "[hook] 已阻止本次输入：{}",
                outcome.reason.unwrap_or_else(|| "未提供原因".into())
            ));
            self.status.set(StatusLevel::Warning, "输入被钩子阻止");
            return false;
        }
        true
    }

    // ------------------------------------------------------------------
    // 斜杠命令
    // ------------------------------------------------------------------

    fn run_command(&mut self, raw: &str, ui_tx: &UnboundedSender<UiEvent>) {
        let without = raw.trim().trim_start_matches('/');
        let (name, args) = match without.split_once(char::is_whitespace) {
            Some((name, args)) => (name, args.trim()),
            None => (without, ""),
        };
        let Some(command) = commands::find(&self.commands, name).cloned() else {
            self.push_system(format!("未知命令：/{name} · 输入 /help 查看全部命令"));
            return;
        };
        if !command.is_builtin() {
            self.run_custom_command(&command, args, ui_tx);
            return;
        }
        // 会话被引擎持有时，禁止替换/清空，避免流式结果写入错误会话。
        if self.streaming.active && matches!(command.name.as_str(), "clear" | "resume") {
            self.status.set(
                StatusLevel::Warning,
                "生成中无法清空或切换会话 · 按 Esc 取消后再试",
            );
            return;
        }
        match command.name.as_str() {
            // ---- Claude Code 兼容命令 ----
            "help" => self.dialog = Some(Dialog::Help { scroll: 0 }),
            "clear" => self.clear_session(),
            "compact" => self.start_compact(ui_tx),
            "model" => self.cmd_model(args),
            "theme" => self.cmd_theme(args),
            "agents" => self.cmd_agents(),
            "permissions" => self.cmd_permissions(),
            "memory" => self.cmd_memory(),
            "init" => self.cmd_init(),
            "resume" => self.cmd_resume(args),
            "export" => self.cmd_export(args),
            "status" => self.cmd_status(),
            "usage" => self.cmd_usage(ui_tx),
            "config" => self.cmd_config(args),
            "hooks" => self.cmd_hooks(),
            "doctor" => self.cmd_doctor(),
            "exit" => self.should_quit = true,
            "add-dir" => self.cmd_add_dir(args),
            "bug" => self.cmd_bug(args),
            "context" => self.cmd_context(),
            "diff" => self.cmd_diff(),
            "plan" => self.cmd_plan(args, ui_tx),
            "recap" => self.cmd_recap(ui_tx),
            "release-notes" => self.cmd_release_notes(),
            "rename" => self.cmd_rename(args),
            "review" => self.cmd_review(false, ui_tx),
            "security-review" => self.cmd_review(true, ui_tx),
            "statusline" => self.cmd_statusline(),
            "tasks" => self.cmd_tasks(),
            "terminal-setup" => self.cmd_terminal_setup(),
            "todos" => self.cmd_todos(),
            // ---- Nezha 扩展（隐藏） ----
            "agent" => self.cmd_agent(args),
            "mode" => self.cmd_mode(args),
            "tools" => self.cmd_tools(),
            other => self.push_system(format!("命令 /{other} 尚未实现")),
        }
    }

    fn run_custom_command(
        &mut self,
        command: &SlashCommand,
        args: &str,
        ui_tx: &UnboundedSender<UiEvent>,
    ) {
        let cwd = self.cwd().to_path_buf();
        match commands::expand(command, args, &cwd) {
            Ok(body) => {
                if !self.check_user_prompt_hook(&body) {
                    return;
                }
                self.turn_allowed_tools = command.allowed_tools.clone();
                let display = Some(format!("/{} {}", command.name, args).trim().to_string());
                self.enqueue_user_message(body, display, ui_tx);
            }
            Err(error) => self.push_system(format!("命令 /{} 展开失败：{error}", command.name)),
        }
    }

    fn require_idle(&mut self, action: &str) -> bool {
        if self.streaming.active {
            self.status.set(
                StatusLevel::Warning,
                format!("生成中无法{action} · 按 Esc 取消后再试"),
            );
            false
        } else {
            true
        }
    }

    fn cmd_add_dir(&mut self, args: &str) {
        let raw = args.trim();
        if raw.is_empty() {
            let dirs = self.settings.permissions.additional_directories.clone();
            let mut text = String::from("额外工作目录：");
            if dirs.is_empty() {
                text.push_str("\n  （无）");
            } else {
                for dir in dirs {
                    text.push_str(&format!("\n  - {dir}"));
                }
            }
            text.push_str("\n\n用法：/add-dir <路径>");
            self.push_system(text);
            return;
        }
        let candidate = PathBuf::from(raw);
        let absolute = if candidate.is_absolute() {
            candidate
        } else {
            self.cwd().join(&candidate)
        };
        let Ok(canonical) = absolute.canonicalize() else {
            self.status.set(
                StatusLevel::Error,
                format!("路径不存在：{}", absolute.display()),
            );
            return;
        };
        if !canonical.is_dir() {
            self.status.set(
                StatusLevel::Error,
                format!("不是目录：{}", canonical.display()),
            );
            return;
        }
        let display = canonical.display().to_string();
        if self
            .settings
            .permissions
            .additional_directories
            .iter()
            .any(|dir| dir == &display)
        {
            self.status
                .set(StatusLevel::Info, format!("目录已在列表中：{display}"));
            return;
        }
        self.settings
            .permissions
            .additional_directories
            .push(display.clone());
        let paths = self.config.paths.clone();
        let rule = display.clone();
        let persisted = crate::config::update_local(&paths, move |settings| {
            if !settings
                .permissions
                .additional_directories
                .iter()
                .any(|dir| dir == &rule)
            {
                settings
                    .permissions
                    .additional_directories
                    .push(rule.clone());
            }
        });
        match persisted {
            Ok(path) => self.push_system(format!(
                "已添加工作目录：{display}\n已写入 {}",
                path.display()
            )),
            Err(error) => self.push_system(format!(
                "已添加工作目录：{display}（但写入本地配置失败：{error}）"
            )),
        }
        self.status.set(StatusLevel::Success, "目录已添加");
    }

    fn cmd_bug(&mut self, args: &str) {
        let platform = crate::platform::Platform::detect();
        let mut text = format!(
            "反馈问题\n\n仓库：https://github.com/ctkqiang/nezha_cyber/issues\n版本：{} · {}\n\n请附上：复现步骤、预期/实际结果、`nezha doctor` 输出。\nnezha 不会自动上传任何会话内容。",
            crate::VERSION,
            platform.label()
        );
        if !args.trim().is_empty() {
            text.push_str(&format!("\n\n你的描述：{}", args.trim()));
        }
        self.push_system(text);
    }

    fn cmd_context(&mut self) {
        let prompt = self.build_prompt();
        let memory_tokens: usize = self
            .memory
            .iter()
            .map(|file| estimate_tokens(&file.content))
            .sum();
        let (message_tokens, message_count) = {
            let session = self.session_guard();
            let mut text = String::new();
            for message in &session.messages {
                text.push_str(&message.content);
                if let Some(calls) = &message.tool_calls {
                    for call in calls {
                        text.push_str(&call.function.arguments);
                    }
                }
            }
            (estimate_tokens(&text), session.messages.len())
        };
        let tool_tokens: usize = self
            .registry
            .definitions(self.effective_tools().as_deref())
            .iter()
            .map(|tool| {
                estimate_tokens(&tool.function.name)
                    + estimate_tokens(&tool.function.description)
                    + estimate_tokens(&tool.function.parameters.to_string())
            })
            .sum();
        let system_tokens = estimate_tokens(&prompt).saturating_sub(memory_tokens);
        let total = system_tokens + memory_tokens + message_tokens + tool_tokens;
        let limit = std::env::var("NEZHA_CONTEXT_LIMIT")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(128_000)
            .max(1);
        let ratio = (total as f64 / limit as f64).min(1.0);
        let filled = (ratio * 24.0).round() as usize;
        let bar = format!("{}{}", "█".repeat(filled), "░".repeat(24 - filled));
        let text = format!(
            "上下文估算：~{} 词元 / 上限 {}（{:.1}%）\n{}\n\n  系统提示词  ~{}\n  记忆        ~{}\n  消息（{} 条） ~{}\n  工具定义    ~{}\n\n提示：/compact 压缩上下文；/clear 开始新会话；可用 NEZHA_CONTEXT_LIMIT 调整上限。",
            total,
            crate::ui::render::format_tokens(limit as u64),
            ratio * 100.0,
            bar,
            system_tokens,
            memory_tokens,
            message_count,
            message_tokens,
            tool_tokens
        );
        self.push_system(text);
    }

    fn collect_diff(&self) -> Result<String, String> {
        let cwd = self.cwd().to_path_buf();
        let status = process::run_shell(
            "git status --short",
            &cwd,
            None,
            Duration::from_secs(5),
            None,
        )?;
        if status.status != Some(0) {
            return Err("当前目录不是 git 仓库，或 git 不可用".into());
        }
        let diff = process::run_shell(
            "git diff HEAD --no-ext-diff",
            &cwd,
            None,
            Duration::from_secs(10),
            None,
        )?;
        let mut text = String::new();
        if !status.stdout.trim().is_empty() {
            text.push_str("改动文件：\n");
            text.push_str(status.stdout.trim_end());
            text.push('\n');
        }
        if !diff.stdout.trim().is_empty() {
            text.push('\n');
            text.push_str(diff.stdout.trim_end());
        }
        Ok(crate::tools::truncate_middle(&text, 40_000))
    }

    fn cmd_diff(&mut self) {
        match self.collect_diff() {
            Ok(text) if text.trim().is_empty() => self.push_system("工作区没有改动。"),
            Ok(text) => self.push_system(format!("/diff\n{text}")),
            Err(error) => self.push_system(error),
        }
    }

    fn cmd_plan(&mut self, args: &str, ui_tx: &UnboundedSender<UiEvent>) {
        let task = args.trim().to_string();
        if !task.is_empty() && !self.require_idle("开始任务") {
            return;
        }
        self.permissions.set_mode(PermissionMode::Plan);
        if task.is_empty() {
            self.push_system(
                "已进入 plan 模式：只读工具可用，写文件 / 执行命令会被拒绝。\n退出：/mode default（或 Shift+Tab 切回）。",
            );
            self.status.set(StatusLevel::Info, "plan 模式");
            return;
        }
        if !self.check_user_prompt_hook(&task) {
            return;
        }
        let display = format!("/plan {task}");
        self.enqueue_user_message(task, Some(display), ui_tx);
    }

    fn cmd_recap(&mut self, ui_tx: &UnboundedSender<UiEvent>) {
        if !self.require_idle("生成摘要") {
            return;
        }
        if !self.api.has_key() {
            self.status.set(StatusLevel::Error, "未配置 API 密钥");
            return;
        }
        let snapshot = self.session_snapshot();
        if snapshot.messages.is_empty() {
            self.push_system("当前会话没有内容可摘要。");
            return;
        }
        let api = self.api.clone();
        let ui = ui_tx.clone();
        self.status.set(StatusLevel::Info, "正在生成会话摘要…");
        tokio::spawn(async move {
            let result = crate::query::recap_session(&api, &snapshot).await;
            let _ = ui.send(UiEvent::Recap(result));
        });
    }

    fn cmd_release_notes(&mut self) {
        let mut text = format!("nezha {}\n\n", crate::VERSION);
        let changelog = self.cwd().join("CHANGELOG.md");
        match std::fs::read_to_string(&changelog) {
            Ok(content) => {
                let notes: Vec<&str> = content.lines().take(80).collect();
                text.push_str(&notes.join("\n"));
            }
            Err(_) => {
                text.push_str(
                    "更新日志：https://github.com/ctkqiang/nezha_cyber/blob/main/CHANGELOG.md",
                );
            }
        }
        self.push_system(text);
    }

    fn cmd_rename(&mut self, args: &str) {
        let name = args.trim();
        if name.is_empty() {
            let current = self.session_guard().display_title();
            self.push_system(format!("当前会话：{current}\n用法：/rename <名称>"));
            return;
        }
        let name = crate::text::truncate_width(name, 60);
        {
            let mut session = self.session_guard();
            session.title = Some(name.clone());
        }
        self.save_session();
        self.status
            .set(StatusLevel::Success, format!("会话已重命名为 {name}"));
    }

    fn cmd_review(&mut self, security: bool, ui_tx: &UnboundedSender<UiEvent>) {
        if !self.require_idle("审查改动") {
            return;
        }
        let diff = match self.collect_diff() {
            Ok(diff) => diff,
            Err(error) => {
                self.push_system(error);
                return;
            }
        };
        if diff.trim().is_empty() {
            self.push_system("工作区没有可审查的改动。");
            return;
        }
        let prompt = if security {
            format!(
                "请对以下 git 改动做安全审查。只报告已确认的问题，重点关注注入、鉴权/越权、敏感信息泄露、SSRF、反序列化、命令执行、路径穿越。每条给出 文件:行号、证据（代码/请求）、影响与修复建议；没有证据的猜测放到「待验证」。\n\n<diff>\n{diff}\n</diff>"
            )
        } else {
            format!(
                "请审查以下 git 改动，只报告正确性问题（边界条件、错误处理、并发、资源释放、兼容性、测试缺口）。每条给出 文件:行号、问题、证据与修复建议。\n\n<diff>\n{diff}\n</diff>"
            )
        };
        if !self.check_user_prompt_hook(&prompt) {
            return;
        }
        self.turn_allowed_tools = Some(
            ["Read", "Grep", "Glob", "LS"]
                .into_iter()
                .map(str::to_string)
                .collect(),
        );
        let display = if security {
            "/security-review"
        } else {
            "/review"
        };
        self.enqueue_user_message(prompt, Some(display.to_string()), ui_tx);
    }

    fn cmd_statusline(&mut self) {
        let (model, tokens, cost) = {
            let session = self.session_guard();
            let pricing = models::pricing(&session.model);
            (
                session.model.clone(),
                session.usage.total_tokens,
                session.usage.cost(&pricing),
            )
        };
        let badge = self.permissions.mode().badge();
        let badge = if badge.is_empty() {
            "默认模式"
        } else {
            badge
        };
        self.push_system(format!(
            "状态栏（内置，暂不支持自定义脚本）：\n  ? 查看快捷键 · {} · {model} · {tokens} 词元 · ¥{cost:.4}\n\n窄屏会自动隐藏词元与费用；/theme 可换配色。",
            badge
        ));
    }

    fn cmd_tasks(&mut self) {
        let mut text = String::from("当前任务：");
        if self.streaming.active {
            text.push_str("\n  进行中 · ");
            text.push_str(&self.activity_text().unwrap_or_default());
        } else {
            text.push_str("\n  空闲");
        }
        let waiting = self
            .dialog
            .as_ref()
            .map(Dialog::is_permission)
            .unwrap_or(false);
        text.push_str(&format!(
            "\n  等待确认：{}",
            if waiting {
                "是（对话框已打开）"
            } else {
                "无"
            }
        ));
        text.push_str("\n  后台子智能体：Task 子智能体在当前回合内同步执行，无独立后台任务");
        let todo_count = self.todos.lock().map(|todos| todos.len()).unwrap_or(0);
        text.push_str(&format!("\n  任务清单：{todo_count} 项（/todos 查看）"));
        self.push_system(text);
    }

    fn cmd_terminal_setup(&mut self) {
        self.push_system(
            "终端配置建议：\n\
             - 换行：Shift+Enter / Alt+Enter / Ctrl+J（iTerm2、VS Code 可在快捷键设置里绑定）\n\
             - 鼠标：F2 切换捕获；Termux 默认关闭，用 --mouse 强制开启\n\
             - Termux：使用额外按键栏发送 Esc/Ctrl/Alt；横屏 + 等宽中文字体\n\
             - 配色：/theme；权限模式：Shift+Tab 或 /mode\n\
             - 字体：选择包含中文与 ⏺ ⎿ 字形的等宽字体（如 Sarasa Mono）",
        );
    }

    fn cmd_todos(&mut self) {
        let todos = self
            .todos
            .lock()
            .map(|todos| todos.clone())
            .unwrap_or_default();
        if todos.is_empty() {
            self.push_system("任务清单为空（模型通过 TodoWrite 工具写入）。");
            return;
        }
        let mut text = String::from("任务清单：");
        for todo in &todos {
            text.push_str(&format!(
                "\n  {} {}  [{}]",
                todo.status.symbol(),
                todo.display(),
                todo.status.label()
            ));
        }
        self.push_system(text);
    }

    fn open_picker(&mut self, kind: PickerKind) {
        let items = self.picker_items(kind);
        let selected = items
            .iter()
            .position(|item| item.detail.starts_with("（当前"))
            .unwrap_or(0);
        self.completion = None;
        self.dialog = Some(Dialog::Picker { kind, selected });
    }

    pub fn picker_title(&self, kind: PickerKind) -> &'static str {
        match kind {
            PickerKind::Model => "选择模型",
            PickerKind::Theme => "选择主题",
            PickerKind::Agent => "选择主智能体",
            PickerKind::Mode => "选择权限模式",
        }
    }

    pub fn picker_items(&self, kind: PickerKind) -> Vec<PickerItem> {
        match kind {
            PickerKind::Model => {
                let current = self.session_guard().model.clone();
                let mut items: Vec<PickerItem> = models::CATALOG
                    .iter()
                    .map(|preset| {
                        let mut detail = format!("{} · {}", preset.provider.label(), preset.id);
                        if preset.free {
                            detail.push_str(" · 免费");
                        }
                        if preset.legacy {
                            detail.push_str(" · 旧版");
                        }
                        if preset.id == current {
                            detail = format!("（当前）{detail}");
                        }
                        PickerItem {
                            label: preset.label.to_string(),
                            detail,
                            value: Some(preset.id.to_string()),
                        }
                    })
                    .collect();
                if !current.trim().is_empty() && models::find(&current).is_none() {
                    items.insert(
                        0,
                        PickerItem {
                            label: current.clone(),
                            detail: "（当前，自定义）使用配置端点".to_string(),
                            value: Some(current),
                        },
                    );
                }
                items.push(PickerItem {
                    label: "自定义…".to_string(),
                    detail: "输入任意模型名（使用配置端点）".to_string(),
                    value: None,
                });
                items
            }
            PickerKind::Theme => {
                let items: Vec<PickerItem> = theme::THEME_NAMES
                    .iter()
                    .map(|name| PickerItem {
                        label: (*name).to_string(),
                        detail: if *name == self.theme_name {
                            "（当前）".to_string()
                        } else {
                            "内置主题".to_string()
                        },
                        value: Some((*name).to_string()),
                    })
                    .collect();
                items
            }
            PickerKind::Agent => self
                .agents
                .iter()
                .map(|agent| PickerItem {
                    label: format!("{} ({})", agent.title(), agent.name),
                    detail: if agent.name == self.agent.name {
                        format!("（当前）{}", agent.description)
                    } else {
                        agent.description.clone()
                    },
                    value: Some(agent.name.clone()),
                })
                .collect(),
            PickerKind::Mode => PermissionMode::ALL
                .iter()
                .map(|mode| PickerItem {
                    label: mode.label().to_string(),
                    detail: if *mode == self.permissions.mode() {
                        format!("（当前）{}", mode.as_str())
                    } else {
                        format!("配置值：{}", mode.as_str())
                    },
                    value: Some(mode.as_str().to_string()),
                })
                .collect(),
        }
    }

    fn apply_picker(&mut self, kind: PickerKind, index: usize) {
        let items = self.picker_items(kind);
        let Some(item) = items.get(index).cloned() else {
            self.dialog = None;
            return;
        };
        self.dialog = None;
        match item.value {
            Some(value) => match kind {
                PickerKind::Model => self.set_model(&value),
                PickerKind::Theme => self.set_theme(&value),
                PickerKind::Agent => self.set_agent(&value),
                PickerKind::Mode => match PermissionMode::parse(&value) {
                    Some(mode) => self.set_mode(mode),
                    None => self
                        .status
                        .set(StatusLevel::Error, format!("未知权限模式：{value}")),
                },
            },
            None => {
                let prefix = format!("/{} ", kind.command());
                self.input.buffer = prefix.clone();
                self.input.cursor = prefix.len();
                self.completion = None;
                self.status.set(
                    StatusLevel::Info,
                    format!("输入自定义{}后按 Enter", kind.command()),
                );
            }
        }
    }

    fn set_model(&mut self, model: &str) {
        let model = model.trim();
        if model.is_empty() || model.contains('[') || model.contains(']') {
            self.status.set(
                StatusLevel::Error,
                "无效模型名（不要使用占位符，用 /model 选择或输入真实名称）",
            );
            return;
        }
        let resolved = models::resolve(
            model,
            &self.settings,
            &self.config.api_base(),
            &self.config.api_key(),
        );
        let id = resolved.id.clone();
        let base_url = resolved.base_url.clone();
        let api_key = resolved.api_key.clone();
        let missing = resolved.missing_key;
        let provider = resolved.provider;
        {
            let mut session = self.session_guard();
            session.model = id.clone();
        }
        self.api = ApiClient::new(ApiConfig::new(base_url, api_key, id.clone()));
        let label = models::display_name(&id);
        self.status
            .set(StatusLevel::Success, format!("模型已切换为 {label}"));
        if provider == models::Provider::OpenCode && missing {
            self.push_system(
                "OpenCode 免费模型未配置密钥：可能受免费额度限制。设置 OPENCODE_API_KEY，或改用 OpenCode Go / 官方 DeepSeek 模型。",
            );
        }
    }

    fn set_theme(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.open_picker(PickerKind::Theme);
            return;
        }
        if !theme::THEME_NAMES
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
        {
            self.status
                .set(StatusLevel::Error, format!("未知主题：{name}"));
            return;
        }
        let name = theme::THEME_NAMES
            .iter()
            .find(|known| known.eq_ignore_ascii_case(name))
            .copied()
            .unwrap_or("claude");
        self.theme = theme::get(name);
        self.theme_name = name.to_string();
        self.status
            .set(StatusLevel::Success, format!("主题已切换为 {name}"));
    }

    fn set_agent(&mut self, name: &str) {
        let Some(agent) = agents::find(&self.agents, name).cloned() else {
            self.status
                .set(StatusLevel::Error, format!("未知智能体：{name}"));
            return;
        };
        {
            let mut session = self.session_guard();
            session.agent = agent.name.clone();
        }
        self.agent = agent;
        self.push_system(format!(
            "已切换到智能体：{}（{}）",
            self.agent.title(),
            self.agent.name
        ));
    }

    fn set_mode(&mut self, mode: PermissionMode) {
        if mode == PermissionMode::BypassPermissions && !self.permissions.bypass_allowed {
            self.status.set(
                StatusLevel::Error,
                "配置已禁用 bypassPermissions（disableBypassPermissionsMode）",
            );
            return;
        }
        self.permissions.set_mode(mode);
        self.status
            .set(StatusLevel::Success, format!("权限模式：{}", mode.label()));
    }

    fn cmd_model(&mut self, args: &str) {
        let value = args.trim();
        if value.is_empty() {
            self.open_picker(PickerKind::Model);
        } else {
            let model = value.split_whitespace().next().unwrap_or(value);
            self.set_model(model);
        }
    }

    fn cmd_theme(&mut self, args: &str) {
        let value = args.trim();
        if value.is_empty() {
            self.open_picker(PickerKind::Theme);
        } else {
            let name = value.split_whitespace().next().unwrap_or(value);
            self.set_theme(name);
        }
    }

    fn cmd_agent(&mut self, args: &str) {
        let value = args.trim();
        if value.is_empty() {
            self.open_picker(PickerKind::Agent);
        } else {
            self.set_agent(value);
        }
    }

    fn cmd_agents(&mut self) {
        let mut text = String::from("子智能体（通过 Task 工具派生）：");
        for agent in self.agents.iter() {
            text.push_str(&format!(
                "\n\n  {} ({})\n    {}\n    来源：{} · 工具：{}",
                agent.title(),
                agent.name,
                agent.description,
                agent.source.label(),
                match &agent.tools {
                    Some(tools) => tools.join(", "),
                    None => "全部".into(),
                }
            ));
        }
        text.push_str("\n\n用 /agent <名称> 切换当前主智能体。");
        self.push_system(text);
    }

    fn cmd_permissions(&mut self) {
        let mode = self.permissions.mode();
        let mut text = format!("权限模式：{}（Shift+Tab 切换）", mode.label());
        for (label, rules) in [
            ("允许规则", self.permissions.allow_rules()),
            ("询问规则", self.permissions.ask_rules()),
            ("拒绝规则", self.permissions.deny_rules()),
        ] {
            text.push_str(&format!("\n\n{label}:"));
            if rules.is_empty() {
                text.push_str("\n  （无）");
            } else {
                for rule in rules {
                    text.push_str(&format!("\n  - {rule}"));
                }
            }
        }
        text.push_str(&format!(
            "\n\n本地规则文件：{}",
            self.config.paths.local_settings_path().display()
        ));
        self.push_system(text);
    }

    fn cmd_mode(&mut self, args: &str) {
        let value = args.trim();
        if value.is_empty() {
            self.open_picker(PickerKind::Mode);
            return;
        }
        let value = value.split_whitespace().next().unwrap_or(value);
        match PermissionMode::parse(value) {
            Some(mode) => self.set_mode(mode),
            None => self
                .status
                .set(StatusLevel::Error, format!("未知权限模式：{value}")),
        }
    }

    fn cmd_tools(&mut self) {
        let mut text = String::from("内置工具：");
        for (name, description, kind) in self.registry.describe() {
            text.push_str(&format!(
                "\n\n  {name}  [{}]\n    {}",
                kind.label(),
                description
            ));
        }
        self.push_system(text);
    }

    fn cmd_memory(&mut self) {
        if self.memory.is_empty() {
            self.push_system("尚未找到 NEZHA.md。运行 /init 生成项目记忆，或用 #内容 快速追加。");
            return;
        }
        let mut text = String::from("已加载的记忆文件：");
        for file in &self.memory {
            text.push_str(&format!(
                "\n\n## {}\n{}",
                file.display_path(self.cwd()),
                crate::text::truncate_width(file.content.trim(), 600)
            ));
        }
        self.push_system(text);
    }

    fn cmd_init(&mut self) {
        match memory::init_project_memory(&self.config.paths) {
            Ok((path, created)) => {
                self.memory = memory::load(&self.config.paths);
                self.memory_section = memory::build_section(&self.memory, self.cwd());
                if created {
                    self.push_system(format!(
                        "已生成 {}，可直接编辑补充项目约定。",
                        path.display()
                    ));
                    self.status.set(StatusLevel::Success, "NEZHA.md 已生成");
                } else {
                    self.push_system(format!("{} 已存在，未覆盖。", path.display()));
                }
            }
            Err(error) => self.status.set(StatusLevel::Error, error),
        }
    }

    fn cmd_resume(&mut self, args: &str) {
        if args.is_empty() {
            let sessions = self.transcript.list(30);
            if sessions.is_empty() {
                self.push_system("当前项目还没有历史会话。");
                return;
            }
            self.dialog = Some(Dialog::Resume {
                sessions,
                selected: 0,
            });
            return;
        }
        let id = args.split_whitespace().next().unwrap_or(args);
        let path = self.transcript.path_for(id);
        self.load_session_from(&path);
    }

    fn load_session_from(&mut self, path: &Path) {
        match self.transcript.load(path) {
            Ok(loaded) => {
                let session_id = loaded.id.clone();
                let agent_name = loaded.agent.clone();
                let model = loaded.model.clone();
                {
                    let mut session = self.session_guard();
                    *session = loaded;
                }
                if let Some(agent) = agents::find(&self.agents, &agent_name).cloned() {
                    self.agent = agent;
                }
                self.api.set_model(model);
                self.transcript_path = Some(self.transcript.path_for(&session_id));
                self.hooks = Arc::new(
                    HookRunner::new(
                        self.settings.hooks.clone(),
                        self.cwd().to_path_buf(),
                        session_id.clone(),
                    )
                    .with_transcript_path(self.transcript_path.clone()),
                );
                self.auto_scroll = true;
                self.scroll = 0;
                self.dialog = None;
                let (count, preview) = {
                    let session = self.session_guard();
                    (
                        session.messages.len(),
                        session
                            .messages
                            .iter()
                            .find(|message| message.role == crate::api::types::Role::User)
                            .map(|message| crate::text::truncate_width(&message.content, 60))
                            .unwrap_or_default(),
                    )
                };
                self.push_system(format!(
                    "已恢复会话 {} · {count} 条消息{}",
                    short_id(&session_id),
                    if preview.is_empty() {
                        String::new()
                    } else {
                        format!("：{preview}")
                    }
                ));
                self.status.set(StatusLevel::Success, "会话已恢复");
            }
            Err(error) => self.status.set(StatusLevel::Error, error),
        }
    }

    fn cmd_export(&mut self, args: &str) {
        let path = if args.is_empty() {
            self.cwd().join(format!(
                "nezha-session-{}.md",
                short_id(&self.session_guard().id)
            ))
        } else {
            let raw = args.split_whitespace().next().unwrap_or(args);
            let candidate = PathBuf::from(raw);
            if candidate.is_absolute() {
                candidate
            } else {
                self.cwd().join(candidate)
            }
        };
        let markdown = self.export_markdown();
        match std::fs::write(&path, markdown) {
            Ok(()) => {
                self.push_system(format!("已导出会话到 {}", path.display()));
                self.status.set(StatusLevel::Success, "导出完成");
            }
            Err(error) => self
                .status
                .set(StatusLevel::Error, format!("导出失败：{error}")),
        }
    }

    fn export_markdown(&self) -> String {
        let session = self.session_guard();
        let mut out = format!(
            "# 哪吒会话 {}\n\n- 模型：{}\n- 智能体：{}\n- 目录：{}\n- 创建：{}\n- 消息：{}\n- 词元：{}\n\n",
            session.id,
            session.model,
            session.agent,
            session.cwd.display(),
            session.created_at.to_rfc3339(),
            session.messages.len(),
            session.usage.total_tokens
        );
        if let Some(summary) = &session.summary {
            out.push_str(&format!("## 压缩摘要\n\n{summary}\n\n"));
        }
        for message in &session.messages {
            match message.role {
                crate::api::types::Role::User => {
                    out.push_str(&format!("## 用户\n\n{}\n\n", message.content));
                }
                crate::api::types::Role::Assistant => {
                    if !message.content.trim().is_empty() {
                        out.push_str(&format!("## 助手\n\n{}\n\n", message.content));
                    }
                    if let Some(calls) = &message.tool_calls {
                        for call in calls {
                            out.push_str(&format!(
                                "### 工具调用 {}\n\n```json\n{}\n```\n\n",
                                call.function.name, call.function.arguments
                            ));
                        }
                    }
                }
                crate::api::types::Role::Tool => {
                    out.push_str(&format!(
                        "### 工具结果\n\n```\n{}\n```\n\n",
                        message.content
                    ));
                }
                crate::api::types::Role::System => {}
            }
        }
        out
    }

    fn cmd_status(&mut self) {
        let session = self.session_guard();
        let platform = crate::platform::Platform::detect();
        let provider = models::provider(&session.model);
        let pricing = models::pricing(&session.model);
        let text = format!(
            "会话：{}\n平台：{}\n目录：{}\n模型：{}（{}）\n智能体：{}（{}）\n权限模式：{}\n消息数：{}\n词元：输入 {} / 输出 {} / 总计 {}\n费用：¥{:.4}\n转录：{}\n记忆：{} 个文件",
            session.id,
            platform.label(),
            session.cwd.display(),
            session.model,
            provider.label(),
            self.agent.title(),
            self.agent.name,
            self.permissions.mode().label(),
            session.messages.len(),
            session.usage.prompt_tokens,
            session.usage.completion_tokens,
            session.usage.total_tokens,
            session.usage.cost(&pricing),
            self.transcript_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "(未创建)".into()),
            self.memory.len()
        );
        drop(session);
        let text = format!(
            "版本：{} · {}\n接口：{}（密钥 {}）\n{}",
            crate::VERSION,
            platform.label(),
            self.api.config().base_url,
            mask_key(&self.api.config().api_key),
            text
        );
        self.push_system(text);
    }

    fn cmd_usage(&mut self, ui_tx: &UnboundedSender<UiEvent>) {
        let (usage, elapsed, model) = {
            let session = self.session_guard();
            (
                session.usage.clone(),
                self.started_at.elapsed(),
                session.model.clone(),
            )
        };
        let pricing = models::pricing(&model);
        let provider = models::provider(&model);
        let seconds = elapsed.as_secs();
        let text = format!(
            "会话用量：\n  输入词元：{}\n  输出词元：{}\n  总计词元：{}\n预估费用：¥{:.4}（输入 ¥{}/百万词元，输出 ¥{}/百万词元）\n时长：{} 分 {} 秒\n模型：{}（{}）",
            usage.prompt_tokens,
            usage.completion_tokens,
            usage.total_tokens,
            usage.cost(&pricing),
            pricing.prompt_price_per_m,
            pricing.completion_price_per_m,
            seconds / 60,
            seconds % 60,
            model,
            provider.label()
        );
        self.push_system(text);
        if provider != models::Provider::DeepSeek {
            self.push_system(
                "当前模型由 OpenCode 提供，没有账户余额接口；免费额度用尽时会出现 429。",
            );
            return;
        }
        if !self.api.has_key() {
            self.push_system("未配置 API 密钥，跳过账户余额查询。");
            return;
        }
        let api = self.api.clone();
        let ui = ui_tx.clone();
        tokio::spawn(async move {
            let message = match api.check_balance().await {
                Ok(info) => {
                    let total: f64 = info
                        .balance_infos
                        .iter()
                        .filter_map(|balance| balance.total_balance.parse::<f64>().ok())
                        .sum();
                    if info.is_available {
                        format!("账户余额：¥{total:.2}")
                    } else {
                        "账户不可用或余额不足".to_string()
                    }
                }
                Err(error) => format!("余额查询失败：{error}"),
            };
            let _ = ui.send(UiEvent::Notice(message));
        });
        self.status.set(StatusLevel::Info, "正在查询账户余额…");
    }

    fn cmd_config(&mut self, args: &str) {
        let args = args.trim();
        if args.is_empty() {
            self.show_config();
            return;
        }
        for pair in args.split_whitespace() {
            let Some((key, value)) = pair.split_once('=') else {
                self.status.set(
                    StatusLevel::Error,
                    format!("配置格式错误：{pair}（应为 key=value）"),
                );
                continue;
            };
            match key {
                "model" => self.cmd_model(value),
                "theme" => self.cmd_theme(value),
                "agent" => self.cmd_agent(value),
                "maxTurns" | "max_turns" => match value.parse::<u32>() {
                    Ok(turns) => {
                        self.settings.max_turns = Some(turns.clamp(1, 200));
                        self.status.set(
                            StatusLevel::Success,
                            format!("maxTurns = {}", self.settings.max_turns()),
                        );
                    }
                    Err(_) => self.status.set(
                        StatusLevel::Error,
                        format!("maxTurns 需要数字，收到 {value}"),
                    ),
                },
                "permissionMode" | "permission_mode" => match PermissionMode::parse(value) {
                    Some(mode) => {
                        self.permissions.set_mode(mode);
                        self.status
                            .set(StatusLevel::Success, format!("权限模式：{}", mode.label()));
                    }
                    None => self
                        .status
                        .set(StatusLevel::Error, format!("未知权限模式：{value}")),
                },
                other => self
                    .status
                    .set(StatusLevel::Error, format!("未知配置键：{other}")),
            }
        }
    }

    fn show_config(&mut self) {
        let mut text = String::from("生效配置：");
        text.push_str(&format!("\n  模型 = {}", self.config.model()));
        text.push_str(&format!("\n  接口 = {}", self.config.api_base()));
        text.push_str(&format!("\n  密钥 = {}", mask_key(&self.config.api_key())));
        text.push_str(&format!("\n  主题 = {}", self.theme_name));
        text.push_str(&format!("\n  智能体 = {}", self.agent.name));
        text.push_str(&format!("\n  最大轮数 = {}", self.settings.max_turns()));
        text.push_str(&format!(
            "\n  权限模式 = {}（{}）",
            self.permissions.mode().label(),
            self.permissions.mode().as_str()
        ));
        text.push_str("\n\n配置文件：");
        if self.config.sources.is_empty() {
            text.push_str("\n  （未找到 settings.json，使用默认值）");
        } else {
            for source in &self.config.sources {
                text.push_str(&format!("\n  - {}", source.display()));
            }
        }
        text.push_str(&format!(
            "\n\n用户配置：{}\n项目配置：{}\n本地覆盖：{}",
            self.config.paths.user_settings_path().display(),
            self.config.paths.project_settings_path().display(),
            self.config.paths.local_settings_path().display()
        ));
        if !self.config.warnings.is_empty() {
            text.push_str("\n\n警告：");
            for warning in &self.config.warnings {
                text.push_str(&format!("\n  - {warning}"));
            }
        }
        self.push_system(text);
    }

    fn cmd_hooks(&mut self) {
        if self.settings.hooks.is_empty() {
            self.push_system(
                "没有配置钩子。可在 settings.json 的 hooks 字段添加 PreToolUse / PostToolUse 等事件。",
            );
            return;
        }
        let mut text = String::from("生命周期钩子：");
        for (event, matchers) in &self.settings.hooks {
            text.push_str(&format!("\n\n{event}:"));
            for matcher in matchers {
                let tool = matcher.matcher.clone().unwrap_or_else(|| "*".into());
                for hook in &matcher.hooks {
                    text.push_str(&format!("\n  [{tool}] {}", hook.command));
                }
            }
        }
        self.push_system(text);
    }

    fn cmd_doctor(&mut self) {
        let current_model = self.session_guard().model.clone();
        let provider = models::provider(&current_model);
        let key_ok = self.api.has_key();
        let key_label = match provider {
            models::Provider::DeepSeek => "API 密钥",
            models::Provider::OpenCode => "OpenCode 密钥（可选）",
        };
        let git = process::run(
            "git",
            &["--version"],
            self.cwd(),
            None,
            Duration::from_secs(3),
            None,
        )
        .map(|output| output.status == Some(0))
        .unwrap_or(false);
        let curl = process::run(
            "sh",
            &["-c", "command -v curl"],
            self.cwd(),
            None,
            Duration::from_secs(3),
            None,
        )
        .map(|output| output.status == Some(0))
        .unwrap_or(false);
        let nmap = process::run(
            "sh",
            &["-c", "command -v nmap"],
            self.cwd(),
            None,
            Duration::from_secs(3),
            None,
        )
        .map(|output| output.status == Some(0))
        .unwrap_or(false);
        let cwd_writable = std::fs::metadata(self.cwd()).is_ok();
        let checks = [
            (key_ok, key_label.to_string()),
            (!self.config.sources.is_empty(), "配置文件".to_string()),
            (git, "git".to_string()),
            (curl, "curl".to_string()),
            (nmap, "nmap（可选）".to_string()),
            (cwd_writable, "工作目录可访问".to_string()),
        ];
        let mut text = String::from("环境自检：");
        for (ok, label) in checks {
            text.push_str(&format!("\n  {} {label}", if ok { "✓" } else { "✗" }));
        }
        text.push_str(&format!(
            "\n\n端点：{}\n模型：{}（{}）\n转录目录：{}",
            self.api.config().base_url,
            current_model,
            provider.label(),
            self.transcript.dir().display()
        ));
        if !key_ok {
            match provider {
                models::Provider::DeepSeek => text.push_str(
                    "\n\n修复：export DEEPSEEK_TOKEN=sk-xxx 或在 .env 中设置。",
                ),
                models::Provider::OpenCode => text.push_str(
                    "\n\nOpenCode 免费模型可能无需 Key，但有额度限制；429 时设置 OPENCODE_API_KEY 或改用 OpenCode Go。",
                ),
            }
        }
        self.push_system(text);
    }

    fn clear_session(&mut self) {
        let model = self.session_guard().model.clone();
        let agent = self.agent.name.clone();
        let new_session = Session::new(self.cwd(), model, agent);
        let session_id = new_session.id.clone();
        {
            let mut session = self.session_guard();
            *session = new_session.clone();
        }
        let _ = self.transcript.create(&new_session);
        self.transcript_path = Some(self.transcript.path_for(&session_id));
        self.hooks = Arc::new(
            HookRunner::new(
                self.settings.hooks.clone(),
                self.cwd().to_path_buf(),
                session_id,
            )
            .with_transcript_path(self.transcript_path.clone()),
        );
        if let Ok(mut todos) = self.todos.lock() {
            todos.clear();
        }
        self.scroll = 0;
        self.auto_scroll = true;
        self.streaming = Streaming::default();
        self.dialog = None;
        self.status.set(StatusLevel::Success, "上下文已清空");
    }

    fn start_compact(&mut self, ui_tx: &UnboundedSender<UiEvent>) {
        if self.streaming.active {
            self.status.set(StatusLevel::Warning, "生成中无法压缩");
            return;
        }
        let snapshot = self.session_snapshot();
        if snapshot.messages.is_empty() {
            self.push_system("当前会话没有内容可压缩。");
            return;
        }
        let pre_compact = self.hooks.run(
            &HookPayload::new(HookEvent::PreCompact, &snapshot.id, self.cwd())
                .with_reason("手动压缩"),
        );
        for message in pre_compact.messages {
            self.push_system(format!("[hook] {message}"));
        }
        if pre_compact.blocked {
            self.push_system(format!(
                "[hook] 压缩被阻止：{}",
                pre_compact.reason.unwrap_or_else(|| "未提供原因".into())
            ));
            self.status.set(StatusLevel::Warning, "压缩被钩子阻止");
            return;
        }
        let api = self.api.clone();
        let ui = ui_tx.clone();
        self.status.set(StatusLevel::Info, "正在压缩上下文…");
        tokio::spawn(async move {
            let result = query::compact_session(&api, &snapshot).await;
            let _ = ui.send(UiEvent::Compacted(
                result.map_err(|error| error.to_string()),
            ));
        });
    }

    fn run_bash_snippet(&mut self, command: &str, ui_tx: &UnboundedSender<UiEvent>) {
        if command.is_empty() {
            return;
        }
        if self.streaming.active {
            self.status.set(StatusLevel::Warning, "生成中无法执行命令");
            return;
        }
        let command = command.to_string();
        let cwd = self.cwd().to_path_buf();
        let ui = ui_tx.clone();
        let display = command.clone();
        self.push_system(format!("$ {display}"));
        tokio::spawn(async move {
            let command_for_task = command.clone();
            let result = tokio::task::spawn_blocking(move || {
                process::run_shell(
                    &command_for_task,
                    &cwd,
                    None,
                    Duration::from_secs(120),
                    None,
                )
            })
            .await;
            let (output, ok) = match result {
                Ok(Ok(result)) => {
                    let mut text = result.stdout;
                    if !result.stderr.trim().is_empty() {
                        text.push_str("\n[stderr]\n");
                        text.push_str(&result.stderr);
                    }
                    let ok = !result.timed_out && result.status == Some(0);
                    (text, ok)
                }
                Ok(Err(error)) => (error, false),
                Err(error) => (format!("任务失败：{error}"), false),
            };
            let _ = ui.send(UiEvent::BashDone {
                command,
                output,
                ok,
            });
        });
    }

    fn remember(&mut self, note: &str) {
        if note.trim().is_empty() {
            self.status.set(StatusLevel::Warning, "记忆内容不能为空");
            return;
        }
        let path = self.config.paths.project_memory_path();
        match memory::append(&path, note) {
            Ok(()) => {
                self.memory = memory::load(&self.config.paths);
                self.memory_section = memory::build_section(&self.memory, self.cwd());
                self.push_system(format!("已写入 {}：{note}", path.display()));
                self.status.set(StatusLevel::Success, "已记住");
            }
            Err(error) => self
                .status
                .set(StatusLevel::Error, format!("写入记忆失败：{error}")),
        }
    }

    /// 把 `@file` 引用展开成 `<file>` 块。
    fn expand_attachments(&self, raw: &str) -> (String, Vec<String>) {
        let Ok(regex) = Regex::new(r"(^|\s)@([A-Za-z0-9_./~\-]+)") else {
            return (raw.to_string(), Vec::new());
        };
        let mut blocks = Vec::new();
        let mut files = Vec::new();
        for capture in regex.captures_iter(raw) {
            let path_text = capture.get(2).map(|item| item.as_str()).unwrap_or_default();
            let candidate = if let Some(rest) = path_text.strip_prefix("~/") {
                crate::config::paths::user_home().map(|home| home.join(rest))
            } else {
                Some(self.cwd().join(path_text))
            };
            let Some(candidate) = candidate else {
                continue;
            };
            if !candidate.is_file() {
                continue;
            }
            match read_attachment(&candidate) {
                Ok(content) => {
                    blocks.push(format!("<file path=\"{path_text}\">\n{content}\n</file>"));
                    files.push(path_text.to_string());
                }
                Err(error) => {
                    blocks.push(format!("<file path=\"{path_text}\" error=\"{error}\" />"))
                }
            }
        }
        if files.is_empty() {
            (raw.to_string(), files)
        } else {
            (
                format!(
                    "{raw}\n\n<attachments>\n{}\n</attachments>",
                    blocks.join("\n")
                ),
                files,
            )
        }
    }

    // ------------------------------------------------------------------
    // 渲染辅助
    // ------------------------------------------------------------------

    /// 输入框内容行（用于渲染与光标定位）。
    pub fn input_rows(&self, content_width: usize) -> input::InputLayout {
        input::layout(&self.input.buffer, self.input.cursor, content_width)
    }

    /// 当前 spinner 文本。
    pub fn activity_text(&self) -> Option<String> {
        if !self.streaming.active {
            return None;
        }
        let elapsed = self
            .streaming
            .started
            .map(|started| started.elapsed().as_secs())
            .unwrap_or(0);
        let verb = match &self.streaming.current_tool {
            Some(tool) => format!("正在运行 {tool}"),
            None => "思考中".to_string(),
        };
        Some(format!("{verb}…（{elapsed} 秒 · Esc 中断）"))
    }

    /// spinner 帧。
    pub fn spinner_frame(&self) -> &'static str {
        const FRAMES: [&str; 6] = ["·", "✢", "✳", "✶", "✻", "✽"];
        FRAMES[(self.tick as usize / 2) % FRAMES.len()]
    }

    /// 粘贴文本（保留换行）。
    pub fn paste(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        input::insert_str(&mut self.input.buffer, &mut self.input.cursor, &normalized);
        self.after_input_change();
    }

    /// 鼠标滚轮。
    pub fn scroll_wheel(&mut self, up: bool) {
        if up {
            self.scroll_up(3);
        } else {
            self.scroll_down(3);
        }
    }

    /// 是否需要持续重绘（spinner / 状态倒计时）。
    pub fn needs_animation(&self) -> bool {
        self.streaming.active || self.status.is_active()
    }

    /// 空输入时的占位提示。
    pub fn placeholder(&self) -> &'static str {
        const TIPS: [&str; 4] = [
            "试试「审计这个仓库的认证逻辑」",
            "试试「扫描 example.com 的暴露端口」",
            "试试「把这次的发现整理成报告」",
            "试试「解释这段反序列化代码的风险」",
        ];
        TIPS[(self.tick as usize / 80) % TIPS.len()]
    }
}

fn lock(session: &Arc<Mutex<Session>>) -> MutexGuard<'_, Session> {
    session
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_attachment(path: &Path) -> Result<String, String> {
    let extension = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if extension == "pdf" {
        let text = pdf_extract::extract_text(path).map_err(|error| error.to_string())?;
        return Ok(crate::tools::truncate_middle(text.trim(), 40_000));
    }
    if matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "mp4"
    ) {
        return Err("二进制媒体文件不支持直接读取".into());
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        return Err("二进制文件".into());
    }
    let text = String::from_utf8_lossy(&bytes).to_string();
    Ok(crate::tools::truncate_middle(&text, 40_000))
}

/// 会话 ID 的短展示形式。
pub fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// 粗略估算 token 数：ASCII 约 4 字符/token，宽字符约 1.5 字符/token。
fn estimate_tokens(text: &str) -> usize {
    let mut ascii = 0usize;
    let mut wide = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii += 1;
        } else {
            wide += 1;
        }
    }
    ((ascii as f64 / 4.0) + (wide as f64 / 1.5)).ceil() as usize
}

fn mask_key(key: &str) -> String {
    let key = key.trim();
    if key.is_empty() {
        "(未设置)".into()
    } else if key.chars().count() <= 8 {
        "****".into()
    } else {
        let head: String = key.chars().take(6).collect();
        format!("{head}…（已隐藏）")
    }
}

/// 判断证据等级（供 `/doctor` 之类展示使用）。
pub fn decision_label(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "允许",
        Decision::Ask => "询问",
        Decision::Deny => "拒绝",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{Message, Role};
    use crate::config::paths::ConfigPaths;

    fn test_app() -> App {
        let dir = std::env::temp_dir().join(format!("nezha-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let config = Config::load_from(paths);
        App::new(config, ResumeMode::New, AppOptions::default())
    }

    #[test]
    fn new_app_starts_with_empty_session() {
        let app = test_app();
        let session = app.session_snapshot();
        assert!(session
            .messages
            .iter()
            .all(|message| message.role == crate::api::types::Role::System));
        assert_eq!(app.agent.name, agents::DEFAULT_AGENT);
        assert!(!app.should_quit);
        assert!(app.transcript_path.is_some());
    }

    #[test]
    fn new_app_without_key_reports_error() {
        // 环境中若已设置 token，则跳过该断言（CI 可能配置了 key）。
        if std::env::var("DEEPSEEK_TOKEN").is_ok() {
            return;
        }
        let app = test_app();
        assert!(app.status.level == StatusLevel::Error);
        assert!(app
            .session_snapshot()
            .messages
            .iter()
            .any(|message| message.content.contains("API 密钥")));
    }

    #[test]
    fn push_system_adds_local_message() {
        let mut app = test_app();
        app.push_system("hello");
        let session = app.session_snapshot();
        assert!(session
            .messages
            .iter()
            .any(|message| message.role == Role::System && message.content == "hello"));
    }

    #[test]
    fn system_messages_are_not_sent_to_model() {
        let mut app = test_app();
        app.push_system("仅本地");
        let session = app.session_snapshot();
        assert!(session.api_messages().is_empty());
    }

    #[test]
    fn expand_attachments_reads_files() {
        let app = test_app();
        let file = app.cwd().join("note.txt");
        std::fs::write(&file, "file-body").unwrap();
        let (expanded, files) = app.expand_attachments("看 @note.txt");
        assert_eq!(files, vec!["note.txt".to_string()]);
        assert!(expanded.contains("<attachments>"));
        assert!(expanded.contains("file-body"));
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn expand_attachments_ignores_missing_files() {
        let app = test_app();
        let (expanded, files) = app.expand_attachments("看 @nope.txt");
        assert!(files.is_empty());
        assert_eq!(expanded, "看 @nope.txt");
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn effective_tools_intersects_agent_and_command() {
        let mut app = test_app();
        app.agent.tools = Some(vec!["Read".into(), "Bash".into()]);
        app.turn_allowed_tools = Some(vec!["Bash".into()]);
        assert_eq!(app.effective_tools(), Some(vec!["Bash".to_string()]));
        app.turn_allowed_tools = None;
        assert_eq!(
            app.effective_tools(),
            Some(vec!["Read".to_string(), "Bash".to_string()])
        );
        app.agent.tools = None;
        assert_eq!(app.effective_tools(), None);
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn mask_key_hides_secret() {
        assert_eq!(mask_key(""), "(未设置)");
        assert_eq!(mask_key("short"), "****");
        assert!(mask_key("sk-1234567890abcdef").contains("已隐藏"));
    }

    #[test]
    fn clear_session_creates_new_id() {
        let mut app = test_app();
        let before = app.session_snapshot().id;
        app.clear_session();
        assert_ne!(app.session_snapshot().id, before);
        assert_eq!(app.session_snapshot().messages.len(), 0);
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn cost_uses_pricing() {
        let app = test_app();
        {
            let mut session = app.session_guard();
            session.usage = Usage {
                prompt_tokens: 1_000_000,
                completion_tokens: 0,
                total_tokens: 1_000_000,
            };
        }
        assert!((app.cost() - 2.0).abs() < f64::EPSILON);
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn activity_text_only_while_streaming() {
        let mut app = test_app();
        assert!(app.activity_text().is_none());
        app.streaming.active = true;
        app.streaming.started = Some(Instant::now());
        assert!(app.activity_text().unwrap().contains("思考中"));
        app.streaming.current_tool = Some("Bash(ls)".into());
        assert!(app.activity_text().unwrap().contains("正在运行"));
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn placeholder_cycles() {
        let mut app = test_app();
        let first = app.placeholder();
        app.tick = 80;
        assert_ne!(app.placeholder(), first);
        let _ = std::fs::remove_dir_all(app.cwd());
    }

    #[test]
    fn export_markdown_contains_messages() {
        let app = test_app();
        {
            let mut session = app.session_guard();
            session.push(Message::user("你好"));
            session.push(Message::assistant("在"));
        }
        let markdown = app.export_markdown();
        assert!(markdown.contains("# 哪吒会话"));
        assert!(markdown.contains("## 用户"));
        assert!(markdown.contains("## 助手"));
        let _ = std::fs::remove_dir_all(app.cwd());
    }
}
