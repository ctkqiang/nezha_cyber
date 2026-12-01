//! 引擎集成测试 —— 用本地 mock HTTP 服务驱动完整「模型 → 工具 → 模型」循环。
//!
//! 覆盖：
//! - 工具调用往返（Read 读取真实文件）
//! - PreToolUse 钩子拦截
//! - deny 权限规则
//! - 非交互模式下 ask 自动拒绝
//! - 交互模式下界面授权后执行

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod common;

use common::{sse_text, sse_tool_call, MockServer};
use nezha_cyber::agents;
use nezha_cyber::api::client::{ApiClient, ApiConfig};
use nezha_cyber::config::settings::{HookCommand, HookMatcher};
use nezha_cyber::hooks::HookRunner;
use nezha_cyber::permissions::{PermissionEngine, PermissionMode};
use nezha_cyber::query::{run_turn, EngineEvent, PermissionReply, TurnRequest};
use nezha_cyber::session::Session;
use nezha_cyber::tools::ToolRegistry;

// ---------------------------------------------------------------------------
// 测试环境
// ---------------------------------------------------------------------------

struct Harness {
    dir: std::path::PathBuf,
    session: Arc<Mutex<Session>>,
    request: TurnRequest,
}

fn harness(
    base_url: &str,
    permissions: PermissionEngine,
    hooks: Arc<HookRunner>,
    interactive: bool,
) -> Harness {
    let dir = std::env::temp_dir().join(format!("nezha-engine-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "文件内容：secret-token-abc\n").unwrap();

    let mut session = Session::new(&dir, "mock-model", agents::DEFAULT_AGENT);
    session.push_user("读取 a.txt 并总结");

    let session = Arc::new(Mutex::new(session));
    let mut request = TurnRequest::new(
        ApiClient::new(ApiConfig::new(base_url, "test-key", "mock-model")),
        Arc::new(ToolRegistry::builtin()),
        "你是测试智能体。",
        session.clone(),
        Arc::new(agents::builtin()),
        permissions,
        hooks,
    );
    request.interactive = interactive;
    request.auto_allow = false;
    request.cancel = Arc::new(AtomicBool::new(false));
    request.additional_dirs = Vec::new();
    Harness {
        dir,
        session,
        request,
    }
}

async fn drive(request: TurnRequest, auto_reply: Option<PermissionReply>) -> Vec<EngineEvent> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (permission_tx, permission_rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = tokio::spawn(run_turn(request, tx, permission_rx));
    let mut events = Vec::new();
    let mut replied = false;
    loop {
        let event = match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await {
            Ok(Some(event)) => event,
            Ok(None) => break,
            Err(_) => panic!("engine did not finish in time"),
        };
        if let EngineEvent::PermissionNeeded(request) = &event {
            if let Some(reply) = auto_reply.clone() {
                if !replied {
                    replied = true;
                    let _ = permission_tx.send((request.call_id.clone(), reply));
                }
            }
        }
        let finished = matches!(event, EngineEvent::TurnFinished);
        events.push(event);
        if finished {
            break;
        }
    }
    let _ = handle.await;
    events
}

fn read_permissions() -> PermissionEngine {
    PermissionEngine::new(
        vec!["Read".to_string()],
        vec![],
        vec![],
        PermissionMode::Default,
    )
}

fn disabled_hooks() -> Arc<HookRunner> {
    Arc::new(HookRunner::disabled())
}

fn blocking_hooks() -> Arc<HookRunner> {
    let mut matchers = BTreeMap::new();
    matchers.insert(
        "PreToolUse".to_string(),
        vec![HookMatcher {
            matcher: Some("Bash".into()),
            hooks: vec![HookCommand {
                kind: Some("command".into()),
                command: "echo 危险命令已拦截 >&2; exit 2".into(),
                timeout: Some(5),
            }],
        }],
    );
    Arc::new(HookRunner::new(
        matchers,
        std::env::temp_dir(),
        "test-session",
    ))
}

fn tool_messages(session: &Arc<Mutex<Session>>) -> Vec<String> {
    session
        .lock()
        .unwrap()
        .messages
        .iter()
        .filter(|message| message.role == nezha_cyber::api::types::Role::Tool)
        .map(|message| message.content.clone())
        .collect()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[tokio::test]
async fn tool_loop_reads_file_and_returns_result() {
    let server = MockServer::start(vec![
        sse_tool_call("call_1", "Read", r#"{"file_path":"a.txt"}"#),
        sse_text("文件里包含 secret-token-abc"),
    ]);
    let harness_ = harness(
        &server.base_url(),
        read_permissions(),
        disabled_hooks(),
        false,
    );
    let events = drive(harness_.request, None).await;

    assert!(events
        .iter()
        .any(|event| matches!(event, EngineEvent::ToolFinished { .. })));
    let session = harness_.session.lock().unwrap();
    let tool_results: Vec<&str> = session
        .messages
        .iter()
        .filter(|message| message.role == nezha_cyber::api::types::Role::Tool)
        .map(|message| message.content.as_str())
        .collect();
    assert!(
        tool_results
            .iter()
            .any(|content| content.contains("secret-token-abc")),
        "tool result should contain file content: {tool_results:?}"
    );
    assert_eq!(
        session.last_assistant_text(),
        Some("文件里包含 secret-token-abc")
    );

    // 第二次请求应当带上工具结果与 assistant 的 tool_calls
    let requests = server.requests();
    assert_eq!(requests.len(), 2, "expected two model calls");
    assert!(requests[1].contains("secret-token-abc"));
    assert!(requests[1].contains("\"role\":\"tool\""));
    let _ = std::fs::remove_dir_all(harness_.dir);
}

#[tokio::test]
async fn pre_tool_use_hook_blocks_execution() {
    let server = MockServer::start(vec![
        sse_tool_call(
            "call_1",
            "Bash",
            r#"{"command":"touch hook-should-not-run"}"#,
        ),
        sse_text("已停止"),
    ]);
    let harness_ = harness(
        &server.base_url(),
        read_permissions(),
        blocking_hooks(),
        false,
    );
    let dir = harness_.dir.clone();
    let _ = drive(harness_.request, None).await;

    assert!(
        !dir.join("hook-should-not-run").exists(),
        "hook 应当阻止命令执行"
    );
    let results = tool_messages(&harness_.session);
    assert!(
        results.iter().any(|content| content.contains("钩子拦截")),
        "expected hook block message: {results:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn deny_rule_blocks_tool_execution() {
    let server = MockServer::start(vec![
        sse_tool_call(
            "call_1",
            "Bash",
            r#"{"command":"touch denied-should-not-run"}"#,
        ),
        sse_text("已停止"),
    ]);
    let permissions = PermissionEngine::new(
        vec![],
        vec![],
        vec!["Bash".to_string()],
        PermissionMode::Default,
    );
    let harness_ = harness(&server.base_url(), permissions, disabled_hooks(), false);
    let dir = harness_.dir.clone();
    let _ = drive(harness_.request, None).await;

    assert!(!dir.join("denied-should-not-run").exists());
    let results = tool_messages(&harness_.session);
    assert!(
        results.iter().any(|content| content.contains("权限拒绝")),
        "expected permission denial: {results:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn non_interactive_ask_is_skipped() {
    let server = MockServer::start(vec![
        sse_tool_call(
            "call_1",
            "Write",
            r#"{"file_path":"out.txt","content":"should not exist"}"#,
        ),
        sse_text("无法写入"),
    ]);
    let permissions = PermissionEngine::new(vec![], vec![], vec![], PermissionMode::Default);
    let harness_ = harness(&server.base_url(), permissions, disabled_hooks(), false);
    let dir = harness_.dir.clone();
    let events = drive(harness_.request, None).await;

    assert!(!dir.join("out.txt").exists(), "非交互模式不应执行 Write");
    assert!(!events
        .iter()
        .any(|event| matches!(event, EngineEvent::PermissionNeeded(_))));
    let results = tool_messages(&harness_.session);
    assert!(
        results.iter().any(|content| content.contains("非交互模式")),
        "expected non-interactive notice: {results:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn interactive_permission_allows_tool() {
    let server = MockServer::start(vec![
        sse_tool_call(
            "call_1",
            "Write",
            r#"{"file_path":"out.txt","content":"allowed"}"#,
        ),
        sse_text("已写入"),
    ]);
    let permissions = PermissionEngine::new(vec![], vec![], vec![], PermissionMode::Default);
    let harness_ = harness(&server.base_url(), permissions, disabled_hooks(), true);
    let dir = harness_.dir.clone();
    let events = drive(
        harness_.request,
        Some(PermissionReply::Allow { remember: false }),
    )
    .await;

    assert!(events
        .iter()
        .any(|event| matches!(event, EngineEvent::PermissionNeeded(_))));
    assert_eq!(
        std::fs::read_to_string(dir.join("out.txt")).unwrap_or_default(),
        "allowed"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn subagent_task_returns_result() {
    // 第一轮：主智能体请求 Task；子智能体第一轮：Read；子智能体第二轮：总结；
    // 主智能体第二轮：引用子智能体结论结束。
    let server = MockServer::start(vec![
        sse_tool_call(
            "call_1",
            "Task",
            r#"{"description":"读取文件","prompt":"读取 a.txt 并给出内容","subagent_type":"general-purpose"}"#,
        ),
        sse_tool_call("call_2", "Read", r#"{"file_path":"a.txt"}"#),
        sse_text("子智能体：文件里是 secret-token-abc"),
        sse_text("主智能体：子智能体已确认内容"),
    ]);
    // 子智能体默认使用 general-purpose（允许全部工具），Read 已在 allow 列表。
    let harness_ = harness(
        &server.base_url(),
        read_permissions(),
        disabled_hooks(),
        false,
    );
    let dir = harness_.dir.clone();
    let events = drive(harness_.request, None).await;
    assert_eq!(server.requests().len(), 4);
    let results = tool_messages(&harness_.session);
    assert!(
        results
            .iter()
            .any(|content| content.contains("子智能体「哪吒」已完成")),
        "expected subagent result: {results:?}"
    );
    assert!(events
        .iter()
        .any(|event| matches!(event, EngineEvent::Notice(_))));
    let _ = std::fs::remove_dir_all(dir);
}
