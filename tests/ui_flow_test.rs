//! 界面交互测试 —— 用真实的按键序列驱动 App，并离屏渲染断言。
//!
//! 不启动网络：只覆盖本地命令、补全、弹窗、权限询问与状态切换。

mod common;

use common::{sse_text, sse_tool_call, MockServer};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nezha_cyber::config::settings::{HookCommand, HookMatcher};
use nezha_cyber::config::{Config, ConfigPaths, Settings};
use nezha_cyber::permissions::PermissionMode;
use nezha_cyber::query::{EngineEvent, PermissionRequest};
use nezha_cyber::ui::{render_screen, App, AppOptions, ResumeMode, UiEvent};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

struct TestApp {
    app: App,
    dir: std::path::PathBuf,
    tx: UnboundedSender<UiEvent>,
    rx: tokio::sync::mpsc::UnboundedReceiver<UiEvent>,
}

fn test_app() -> TestApp {
    let dir = std::env::temp_dir().join(format!("nezha-ui-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = ConfigPaths::with_cwd(&dir);
    paths.home = dir.join("home");
    // 权限相关测试沿用保守模式（无护栏默认是 bypass）
    let mut config = Config::load_from(paths);
    config.settings.guardrails = Some(true);
    let mut app = App::new(config, ResumeMode::New, AppOptions::default());
    app.status = Default::default();
    app.session_lock().messages.clear();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    TestApp { app, dir, tx, rx }
}

/// 无护栏默认配置（设置文件为空）。
fn test_app_permissive() -> TestApp {
    let dir = std::env::temp_dir().join(format!("nezha-ui-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = ConfigPaths::with_cwd(&dir);
    paths.home = dir.join("home");
    let config = Config::load_from(paths);
    let mut app = App::new(config, ResumeMode::New, AppOptions::default());
    app.status = Default::default();
    app.session_lock().messages.clear();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    TestApp { app, dir, tx, rx }
}

/// 带 UserPromptSubmit 阻止钩子的 App。
fn test_app_with_blocking_hook() -> TestApp {
    let dir = std::env::temp_dir().join(format!("nezha-ui-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = ConfigPaths::with_cwd(&dir);
    paths.home = dir.join("home");
    let mut hooks = std::collections::BTreeMap::new();
    hooks.insert(
        "UserPromptSubmit".to_string(),
        vec![HookMatcher {
            matcher: None,
            hooks: vec![HookCommand {
                kind: Some("command".into()),
                command: "echo 不允许的输入 >&2; exit 2".into(),
                timeout: Some(5),
            }],
        }],
    );
    let settings = Settings {
        hooks,
        guardrails: Some(true),
        ..Settings::default()
    };
    let config = Config {
        paths,
        settings,
        sources: Vec::new(),
        warnings: Vec::new(),
    };
    let mut app = App::new(config, ResumeMode::New, AppOptions::default());
    app.status = Default::default();
    app.session_lock().messages.clear();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    TestApp { app, dir, tx, rx }
}

/// 指向本地 mock 服务的 App。
fn test_app_with_api(base_url: &str) -> TestApp {
    let dir = std::env::temp_dir().join(format!("nezha-ui-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = ConfigPaths::with_cwd(&dir);
    paths.home = dir.join("home");
    let settings = Settings {
        api_base: Some(base_url.to_string()),
        api_key: Some("sk-test-token".into()),
        model: Some("mock-model".into()),
        guardrails: Some(true),
        ..Settings::default()
    };
    let config = Config {
        paths,
        settings,
        sources: Vec::new(),
        warnings: Vec::new(),
    };
    let mut app = App::new(config, ResumeMode::New, AppOptions::default());
    app.status = Default::default();
    app.session_lock().messages.clear();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    TestApp { app, dir, tx, rx }
}

impl TestApp {
    fn key(&mut self, code: KeyCode) {
        self.key_with(code, KeyModifiers::NONE);
    }

    fn key_with(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.app
            .handle_key(KeyEvent::new(code, modifiers), &self.tx);
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.key(KeyCode::Char(ch));
        }
    }

    fn screen(&mut self) -> String {
        let buffer = render_screen(&mut self.app, 100, 32);
        let mut out = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                out.push_str(symbol);
                let width = unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                x += width;
            }
            out.push('\n');
        }
        out
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn default_config_is_no_guardrails_bypass() {
    let harness = test_app_permissive();
    assert!(!harness.app.settings.guardrails());
    assert_eq!(
        harness.app.permissions.mode(),
        nezha_cyber::permissions::PermissionMode::BypassPermissions
    );
    let dirs = harness.app.settings.tool_directories();
    assert!(dirs.iter().any(|dir| dir == &std::path::PathBuf::from("/")));
}

#[tokio::test]
async fn welcome_screen_has_header_and_input() {
    let mut harness = test_app();
    let screen = harness.screen();
    assert!(screen.contains("欢迎使用哪吒！"));
    assert!(screen.contains("/help 查看帮助"));
    assert!(screen.contains("? 查看快捷键"));
}

#[tokio::test]
async fn typing_slash_opens_command_menu() {
    let mut harness = test_app();
    harness.type_text("/comp");
    let screen = harness.screen();
    assert!(screen.contains("/compact"), "screen:\n{screen}");
    assert!(screen.contains("压缩上下文"));
}

#[tokio::test]
async fn tab_completes_command() {
    let mut harness = test_app();
    harness.type_text("/cle");
    harness.key(KeyCode::Tab);
    assert_eq!(harness.app.input.buffer.trim(), "/clear");
}

#[tokio::test]
async fn slash_help_opens_and_closes_dialog() {
    let mut harness = test_app();
    harness.type_text("/help");
    harness.key(KeyCode::Enter);
    assert!(matches!(
        harness.app.dialog,
        Some(nezha_cyber::ui::Dialog::Help { .. })
    ));
    let screen = harness.screen();
    assert!(screen.contains("哪吒帮助"));
    assert!(screen.contains("/compact"));
    // 快捷键在命令列表之后，向下滚动直到出现
    for _ in 0..4 {
        if harness.screen().contains("Shift+Tab") {
            break;
        }
        harness.key(KeyCode::PageDown);
    }
    assert!(harness.screen().contains("Shift+Tab"));
    harness.key(KeyCode::Esc);
    assert!(harness.app.dialog.is_none());
}

#[tokio::test]
async fn shift_tab_cycles_permission_mode() {
    let mut harness = test_app();
    harness.key(KeyCode::BackTab);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::AcceptEdits);
    harness.key(KeyCode::BackTab);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::Plan);
    harness.key(KeyCode::BackTab);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::Default);
}

#[tokio::test]
async fn accept_edits_badge_is_visible_in_footer() {
    let mut harness = test_app();
    harness.key(KeyCode::BackTab);
    let screen = harness.screen();
    assert!(screen.contains("自动接受编辑"));
}

#[tokio::test]
async fn permission_dialog_responds_to_keys() {
    let mut harness = test_app();
    harness
        .app
        .on_ui_event(UiEvent::Engine(EngineEvent::PermissionNeeded(
            PermissionRequest {
                call_id: "call_1".into(),
                tool: "Bash".into(),
                summary: "Bash(nmap -sV example.com)".into(),
                detail: Some("nmap -sV example.com".into()),
                reason: "Bash 需要确认".into(),
                rule_hint: "Bash(nmap -sV:*)".into(),
            },
        )));
    let screen = harness.screen();
    assert!(screen.contains("需要确认"));
    assert!(screen.contains("允许本次调用"));
    // 选择「始终允许」：弹窗关闭并写入内存规则
    harness.key(KeyCode::Char('2'));
    assert!(harness.app.dialog.is_none());
    assert!(harness
        .app
        .permissions
        .allow_rules()
        .iter()
        .any(|rule| rule == "Bash(nmap -sV:*)"));
}

#[tokio::test]
async fn paste_inserts_multiline_text() {
    let mut harness = test_app();
    harness.app.paste("第一行\n第二行");
    assert_eq!(harness.app.input.buffer, "第一行\n第二行");
    assert_eq!(harness.app.input.cursor, "第一行\n第二行".len());
}

#[tokio::test]
async fn model_command_switches_model() {
    let mut harness = test_app();
    harness.type_text("/model deepseek-chat");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.session_lock().model, "deepseek-chat");
}

#[tokio::test]
async fn mode_command_switches_permission_mode() {
    let mut harness = test_app();
    harness.type_text("/mode plan");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::Plan);
    harness.type_text("/mode nope");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::Plan);
}

#[tokio::test]
async fn mode_command_without_args_opens_picker() {
    let mut harness = test_app();
    harness.type_text("/mode");
    harness.key(KeyCode::Enter);
    assert!(matches!(
        harness.app.dialog,
        Some(nezha_cyber::ui::Dialog::Picker {
            kind: nezha_cyber::ui::PickerKind::Mode,
            ..
        })
    ));
    assert!(harness.screen().contains("选择权限模式"));
}

#[tokio::test]
async fn mode_picker_selects_mode() {
    let mut harness = test_app();
    harness.type_text("/mode");
    harness.key(KeyCode::Enter);
    harness.key(KeyCode::Down);
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::AcceptEdits);
    assert!(harness.app.dialog.is_none());
}

#[tokio::test]
async fn model_command_without_args_opens_picker_and_selects() {
    let mut harness = test_app();
    harness.type_text("/model");
    harness.key(KeyCode::Enter);
    assert!(matches!(
        harness.app.dialog,
        Some(nezha_cyber::ui::Dialog::Picker {
            kind: nezha_cyber::ui::PickerKind::Model,
            ..
        })
    ));
    harness.key(KeyCode::Down);
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.session_lock().model, "deepseek-flash");
    assert!(harness.app.dialog.is_none());
}

#[tokio::test]
async fn model_alias_flash_switches_model() {
    let mut harness = test_app();
    harness.type_text("/model flash");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.session_lock().model, "deepseek-flash");
}

#[tokio::test]
async fn opencode_free_model_switches_provider_and_endpoint() {
    let mut harness = test_app();
    let index = nezha_cyber::models::CATALOG
        .iter()
        .position(|preset| preset.id == "deepseek-v4.1-flash-free")
        .expect("free model in catalog");
    harness.type_text("/model");
    harness.key(KeyCode::Enter);
    for _ in 0..index {
        harness.key(KeyCode::Down);
    }
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.session_lock().model, "deepseek-v4.1-flash-free");
    assert_eq!(
        harness.app.api.config().base_url,
        nezha_cyber::models::OPENCODE_BASE_URL
    );
    assert_eq!(
        harness.app.api.config().api_key,
        nezha_cyber::models::OPENCODE_PUBLIC_KEY
    );
    assert!(harness.app.dialog.is_none());
}

#[tokio::test]
async fn free_model_cost_is_zero() {
    let harness = test_app();
    {
        let mut session = harness.app.session_lock();
        session.model = "deepseek-v4.1-flash-free".into();
        session.usage = nezha_cyber::api::types::Usage {
            prompt_tokens: 1_000_000,
            completion_tokens: 1_000_000,
            total_tokens: 2_000_000,
        };
    }
    assert_eq!(harness.app.cost(), 0.0);
}

#[tokio::test]
async fn theme_picker_selects_theme() {
    let mut harness = test_app();
    harness.type_text("/theme");
    harness.key(KeyCode::Enter);
    harness.key(KeyCode::Down);
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.theme_name, "claude-light");
}

#[tokio::test]
async fn agent_picker_switches_agent() {
    let mut harness = test_app();
    harness.type_text("/agent");
    harness.key(KeyCode::Enter);
    harness.key(KeyCode::Down);
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.agent.name, "redteam-lead");
}

#[tokio::test]
async fn custom_model_option_returns_to_input() {
    let mut harness = test_app();
    harness.type_text("/model");
    harness.key(KeyCode::Enter);
    // 滚到列表末尾的「自定义…」
    for _ in 0..4 {
        harness.key(KeyCode::PageDown);
    }
    harness.key(KeyCode::Enter);
    assert!(harness.app.dialog.is_none());
    assert_eq!(harness.app.input.buffer, "/model ");
    harness.type_text("my-custom-model");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.session_lock().model, "my-custom-model");
}

#[tokio::test]
async fn theme_command_switches_theme() {
    let mut harness = test_app();
    harness.type_text("/theme dracula");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.theme_name, "dracula");
}

#[tokio::test]
async fn init_command_writes_nezha_md() {
    let mut harness = test_app();
    harness.type_text("/init");
    harness.key(KeyCode::Enter);
    assert!(harness.dir.join("NEZHA.md").is_file());
    assert!(!harness.app.memory.is_empty());
}

#[tokio::test]
async fn memory_command_lists_files() {
    let mut harness = test_app();
    std::fs::write(harness.dir.join("NEZHA.md"), "# 项目约定\n- 先跑测试").unwrap();
    harness.type_text("/memory");
    harness.key(KeyCode::Enter);
    let screen = harness.screen();
    // 记忆注入后 /memory 应展示文件内容
    assert!(screen.contains("NEZHA.md") || screen.contains("先跑测试"));
}

#[tokio::test]
async fn clear_command_starts_new_session() {
    let mut harness = test_app();
    let before = harness.app.session_lock().id.clone();
    harness.type_text("/clear");
    harness.key(KeyCode::Enter);
    assert_ne!(harness.app.session_lock().id, before);
    assert!(harness.app.session_lock().messages.is_empty());
}

#[tokio::test]
async fn quit_command_sets_should_quit() {
    let mut harness = test_app();
    harness.type_text("/quit");
    harness.key(KeyCode::Enter);
    assert!(harness.app.should_quit);
}

#[tokio::test]
async fn exit_alias_quits() {
    let mut harness = test_app();
    harness.type_text("/exit");
    harness.key(KeyCode::Enter);
    assert!(harness.app.should_quit);
}

#[tokio::test]
async fn new_alias_starts_new_session() {
    let mut harness = test_app();
    let before = harness.app.session_lock().id.clone();
    harness.type_text("/new");
    harness.key(KeyCode::Enter);
    assert_ne!(harness.app.session_lock().id, before);
}

#[tokio::test]
async fn cost_alias_shows_usage() {
    let mut harness = test_app();
    harness.type_text("/cost");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("会话用量")));
}

#[tokio::test]
async fn todos_command_reports_empty_list() {
    let mut harness = test_app();
    harness.type_text("/todos");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("任务清单为空")));
}

#[tokio::test]
async fn rename_command_sets_session_title() {
    let mut harness = test_app();
    harness.type_text("/rename 我的会话");
    harness.key(KeyCode::Enter);
    assert_eq!(
        harness.app.session_lock().title.as_deref(),
        Some("我的会话")
    );
}

#[tokio::test]
async fn config_command_sets_values() {
    let mut harness = test_app();
    harness.type_text("/config theme=dracula maxTurns=7");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.theme_name, "dracula");
    assert_eq!(harness.app.settings.max_turns, Some(7));
}

#[tokio::test]
async fn plan_command_switches_to_plan_mode() {
    let mut harness = test_app();
    harness.type_text("/plan");
    harness.key(KeyCode::Enter);
    assert_eq!(harness.app.permissions.mode(), PermissionMode::Plan);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("plan 模式")));
}

#[tokio::test]
async fn hidden_mode_command_is_runnable_when_typed() {
    let mut harness = test_app();
    // 完整输入隐藏的 /mode 后按 Enter 应打开选择菜单，而不是被 /model 补全劫持
    harness.type_text("/mode");
    harness.key(KeyCode::Enter);
    assert!(matches!(
        harness.app.dialog,
        Some(nezha_cyber::ui::Dialog::Picker {
            kind: nezha_cyber::ui::PickerKind::Mode,
            ..
        })
    ));
}

#[tokio::test]
async fn add_dir_command_persists_path() {
    let mut harness = test_app();
    let extra = harness.dir.join("shared");
    std::fs::create_dir_all(&extra).unwrap();
    harness.type_text(&format!("/add-dir {}", extra.display()));
    harness.key(KeyCode::Enter);
    let canonical = extra.canonicalize().unwrap().display().to_string();
    assert!(harness
        .app
        .settings
        .permissions
        .additional_directories
        .iter()
        .any(|dir| dir == &canonical));
    let local = std::fs::read_to_string(harness.dir.join(".nezha/settings.local.json"))
        .expect("local settings written");
    assert!(local.contains(&canonical));
}

#[tokio::test]
async fn context_command_reports_estimate() {
    let mut harness = test_app();
    harness.type_text("/context");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("上下文估算")));
}

#[tokio::test]
async fn statusline_and_tasks_report_state() {
    let mut harness = test_app();
    harness.type_text("/statusline");
    harness.key(KeyCode::Enter);
    harness.type_text("/tasks");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("状态栏")));
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("当前任务")));
}

#[tokio::test]
async fn diff_and_review_handle_non_git_directory() {
    let mut harness = test_app();
    harness.type_text("/diff");
    harness.key(KeyCode::Enter);
    harness.type_text("/review");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    let errors = session
        .messages
        .iter()
        .filter(|message| message.content.contains("不是 git 仓库"))
        .count();
    assert!(errors >= 2, "expected git errors, got: {errors}");
    assert!(harness.app.engine.is_none());
}

#[tokio::test]
async fn release_notes_command_mentions_version() {
    let mut harness = test_app();
    harness.type_text("/release-notes");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains(env!("CARGO_PKG_VERSION"))));
}

#[tokio::test]
async fn export_writes_markdown() {
    let mut harness = test_app();
    {
        let mut session = harness.app.session_lock();
        session.push(nezha_cyber::api::types::Message::user("你好"));
        session.push(nezha_cyber::api::types::Message::assistant("在"));
    }
    harness.type_text("/export out.md");
    harness.key(KeyCode::Enter);
    let exported = harness.dir.join("out.md");
    assert!(exported.is_file(), "export file missing");
    let content = std::fs::read_to_string(exported).unwrap();
    assert!(content.contains("## 用户"));
    assert!(content.contains("## 助手"));
}

#[tokio::test]
async fn escape_clears_input() {
    let mut harness = test_app();
    harness.type_text("扫描 example.com");
    harness.key(KeyCode::Esc);
    assert!(harness.app.input.buffer.is_empty());
}

#[tokio::test]
async fn ctrl_c_quits_when_idle_and_empty() {
    let mut harness = test_app();
    harness.key_with(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(harness.app.should_quit);
}

#[tokio::test]
async fn opencode_error_is_reported_once() {
    let mut harness = test_app();
    harness.app.session_lock().model = "big-pickle".into();
    harness.app.on_ui_event(UiEvent::Engine(EngineEvent::Error(
        "OpenCode 免费模型额度暂时用尽（429）：无需注册或密钥，请稍后重试。".into(),
    )));
    let session = harness.app.session_snapshot();
    let count = session
        .messages
        .iter()
        .filter(|message| message.content.contains("OpenCode 免费模型"))
        .count();
    assert_eq!(count, 1, "OpenCode 错误不应重复追加提示");
}

#[tokio::test]
async fn unknown_command_reports_error() {
    let mut harness = test_app();
    harness.type_text("/nope");
    harness.key(KeyCode::Enter);
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("未知命令")));
}

#[tokio::test]
async fn user_prompt_submit_hook_can_block_input() {
    let mut harness = test_app_with_blocking_hook();
    harness.app.submit("帮我扫一下".to_string(), &harness.tx);
    let session = harness.app.session_snapshot();
    assert!(
        !session
            .messages
            .iter()
            .any(|message| message.content.contains("帮我扫一下")),
        "blocked prompt must not reach the model"
    );
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("已阻止本次输入")));
    assert!(harness.app.engine.is_none());
}

#[tokio::test]
async fn interactive_permission_round_trip_executes_tool() {
    let server = MockServer::start(vec![
        sse_tool_call(
            "call_1",
            "Write",
            r#"{"file_path":"out.txt","content":"hello from engine"}"#,
        ),
        sse_text("已写入 out.txt"),
    ]);
    let mut harness = test_app_with_api(&server.base_url());
    harness.app.submit("写一个文件".to_string(), &harness.tx);

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut asked = false;
    let mut finished = false;
    while Instant::now() < deadline {
        while let Ok(event) = harness.rx.try_recv() {
            harness.app.on_ui_event(event);
        }
        if !asked
            && matches!(
                harness.app.dialog,
                Some(nezha_cyber::ui::Dialog::Permission { .. })
            )
        {
            asked = true;
            assert!(harness.screen().contains("需要确认"));
            harness.key(KeyCode::Char('1'));
        }
        finished = harness.app.engine.is_none() && !harness.app.streaming.active;
        if finished && asked {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert!(asked, "engine never requested permission");
    assert!(finished, "turn did not finish");
    assert_eq!(
        std::fs::read_to_string(harness.dir.join("out.txt")).unwrap_or_default(),
        "hello from engine"
    );
    let session = harness.app.session_snapshot();
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.contains("已写入 out.txt")));
    // 会话已落盘
    let transcripts = std::fs::read_dir(harness.dir.join("home/projects"))
        .map(|dir| dir.count())
        .unwrap_or(0);
    assert!(transcripts > 0, "transcript directory should exist");
}

#[tokio::test]
async fn scroll_keys_toggle_follow_mode() {
    let mut harness = test_app();
    harness.key(KeyCode::PageUp);
    assert!(!harness.app.auto_scroll);
    harness.key(KeyCode::PageDown);
    assert!(harness.app.auto_scroll);
}
