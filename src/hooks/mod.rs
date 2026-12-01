//! 生命周期钩子 —— 对齐 Claude Code 的 hooks 机制。
//!
//! 在 `settings.json` 中配置：
//!
//! ```json
//! {
//!   "hooks": {
//!     "PreToolUse": [
//!       { "matcher": "Bash", "hooks": [{ "type": "command", "command": "./scripts/guard.sh" }] }
//!     ]
//!   }
//! }
//! ```
//!
//! 钩子进程从 **stdin** 读取 JSON 负载，通过退出码与 stdout 表达结果：
//!
//! - 退出码 `0`：继续；stdout 若为 JSON 可携带 `{"decision":"block","reason":"..."}`
//!   或 `{"systemMessage":"..."}`。
//! - 退出码 `2`：阻断当前操作（PreToolUse 下工具不会执行），
//!   stderr 作为给模型/用户的原因。
//! - 其它非零退出码：记录警告，不阻断。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use crate::config::settings::{HookCommand, HookMatcher};
use crate::process;

/// 钩子事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HookEvent {
    /// 工具执行前（可阻断）。
    PreToolUse,
    /// 工具执行后。
    PostToolUse,
    /// 用户提交输入后。
    UserPromptSubmit,
    /// 会话开始。
    SessionStart,
    /// 会话结束。
    SessionEnd,
    /// 模型完成一轮回复。
    Stop,
    /// 子智能体结束。
    SubagentStop,
    /// 压缩上下文之前。
    PreCompact,
    /// 通知事件。
    Notification,
}

impl HookEvent {
    pub const ALL: [HookEvent; 9] = [
        HookEvent::PreToolUse,
        HookEvent::PostToolUse,
        HookEvent::UserPromptSubmit,
        HookEvent::SessionStart,
        HookEvent::SessionEnd,
        HookEvent::Stop,
        HookEvent::SubagentStop,
        HookEvent::PreCompact,
        HookEvent::Notification,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            HookEvent::PreToolUse => "PreToolUse",
            HookEvent::PostToolUse => "PostToolUse",
            HookEvent::UserPromptSubmit => "UserPromptSubmit",
            HookEvent::SessionStart => "SessionStart",
            HookEvent::SessionEnd => "SessionEnd",
            HookEvent::Stop => "Stop",
            HookEvent::SubagentStop => "SubagentStop",
            HookEvent::PreCompact => "PreCompact",
            HookEvent::Notification => "Notification",
        }
    }

    /// 宽松解析：忽略大小写与 `-`/`_` 差异。
    pub fn parse(value: &str) -> Option<Self> {
        let normalized: String = value
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .map(|ch| ch.to_ascii_lowercase())
            .collect();
        HookEvent::ALL.into_iter().find(|event| {
            let candidate: String = event
                .as_str()
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric())
                .map(|ch| ch.to_ascii_lowercase())
                .collect();
            candidate == normalized
        })
    }
}

/// 传给钩子进程的负载。
#[derive(Debug, Clone)]
pub struct HookPayload {
    pub event: HookEvent,
    pub session_id: String,
    pub cwd: PathBuf,
    pub transcript_path: Option<PathBuf>,
    pub tool_name: Option<String>,
    pub tool_input: Option<Value>,
    pub tool_output: Option<String>,
    pub user_prompt: Option<String>,
    pub reason: Option<String>,
}

impl HookPayload {
    pub fn new(event: HookEvent, session_id: impl Into<String>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            event,
            session_id: session_id.into(),
            cwd: cwd.into(),
            transcript_path: None,
            tool_name: None,
            tool_input: None,
            tool_output: None,
            user_prompt: None,
            reason: None,
        }
    }

    pub fn with_tool(mut self, name: impl Into<String>, input: &Value) -> Self {
        self.tool_name = Some(name.into());
        self.tool_input = Some(input.clone());
        self
    }

    pub fn with_tool_output(mut self, output: impl Into<String>) -> Self {
        self.tool_output = Some(output.into());
        self
    }

    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.user_prompt = Some(prompt.into());
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    /// Claude Code 兼容的 JSON 负载。
    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "session_id": self.session_id,
            "cwd": self.cwd,
            "hook_event_name": self.event.as_str(),
        });
        if let Some(path) = &self.transcript_path {
            value["transcript_path"] = json!(path);
        }
        if let Some(name) = &self.tool_name {
            value["tool_name"] = json!(name);
        }
        if let Some(input) = &self.tool_input {
            value["tool_input"] = input.clone();
        }
        if let Some(output) = &self.tool_output {
            value["tool_response"] = json!(output);
        }
        if let Some(prompt) = &self.user_prompt {
            value["prompt"] = json!(prompt);
        }
        if let Some(reason) = &self.reason {
            value["reason"] = json!(reason);
        }
        value
    }
}

/// 钩子执行汇总。
#[derive(Debug, Clone, Default)]
pub struct HookOutcome {
    /// 是否阻断（PreToolUse 下工具不再执行）。
    pub blocked: bool,
    /// 阻断原因。
    pub reason: Option<String>,
    /// 需要展示给用户的附加信息。
    pub messages: Vec<String>,
    /// 实际执行的钩子数量。
    pub ran: usize,
}

impl HookOutcome {
    pub fn allow() -> Self {
        Self::default()
    }

    pub fn is_noop(&self) -> bool {
        self.ran == 0
    }
}

/// 钩子执行器。
#[derive(Debug, Clone, Default)]
pub struct HookRunner {
    matchers: BTreeMap<String, Vec<HookMatcher>>,
    cwd: PathBuf,
    session_id: String,
    transcript_path: Option<PathBuf>,
    /// 全局关闭（`--no-hooks` 或测试）。
    pub disabled: bool,
}

impl HookRunner {
    pub fn new(
        matchers: BTreeMap<String, Vec<HookMatcher>>,
        cwd: impl Into<PathBuf>,
        session_id: impl Into<String>,
    ) -> Self {
        Self {
            matchers,
            cwd: cwd.into(),
            session_id: session_id.into(),
            transcript_path: None,
            disabled: false,
        }
    }

    /// 空执行器（没有配置钩子）。
    pub fn disabled() -> Self {
        Self {
            disabled: true,
            ..Self::default()
        }
    }

    pub fn with_transcript_path(mut self, path: Option<PathBuf>) -> Self {
        self.transcript_path = path;
        self
    }

    pub fn has_any(&self) -> bool {
        !self.disabled && self.matchers.values().any(|list| !list.is_empty())
    }

    pub fn has_event(&self, event: HookEvent) -> bool {
        !self.disabled
            && self
                .matchers
                .get(event.as_str())
                .map(|list| !list.is_empty())
                .unwrap_or(false)
    }

    /// 执行某个事件的全部匹配钩子。
    pub fn run(&self, payload: &HookPayload) -> HookOutcome {
        if self.disabled {
            return HookOutcome::allow();
        }
        let commands = self.matching_commands(payload.event, payload.tool_name.as_deref());
        if commands.is_empty() {
            return HookOutcome::allow();
        }

        let mut payload = payload.clone();
        payload.transcript_path = self.transcript_path.clone();
        if payload.cwd.as_os_str().is_empty() {
            payload.cwd = self.cwd.clone();
        }
        if payload.session_id.is_empty() {
            payload.session_id = self.session_id.clone();
        }
        let input = payload.to_json().to_string();

        let mut outcome = HookOutcome::default();
        for command in commands {
            outcome.ran += 1;
            if command.command.trim().is_empty() {
                continue;
            }
            let timeout = Duration::from_secs(command.timeout.unwrap_or(60).clamp(1, 600));
            let result =
                process::run_shell(&command.command, &self.cwd, Some(&input), timeout, None);
            let result = match result {
                Ok(result) => result,
                Err(error) => {
                    outcome
                        .messages
                        .push(format!("钩子执行失败（{}）：{error}", command.command));
                    continue;
                }
            };

            let stdout = result.stdout.trim().to_string();
            let stderr = result.stderr.trim().to_string();
            if let Some(message) = interpret_json_stdout(&stdout) {
                match message {
                    HookMessage::Block(reason) => {
                        if !outcome.blocked {
                            outcome.blocked = true;
                            outcome.reason = Some(reason);
                        }
                        continue;
                    }
                    HookMessage::Message(text) => outcome.messages.push(text),
                }
            } else if !stdout.is_empty() {
                outcome
                    .messages
                    .push(crate::text::truncate_width(&stdout, 500));
            }

            match result.status {
                Some(2) => {
                    if !outcome.blocked {
                        outcome.blocked = true;
                        outcome.reason = Some(if stderr.is_empty() {
                            format!("钩子 {} 返回退出码 2", command.command)
                        } else {
                            stderr
                        });
                    }
                }
                Some(code) if code != 0 => {
                    outcome.messages.push(format!(
                        "钩子 {} 返回退出码 {code}{}",
                        command.command,
                        if stderr.is_empty() {
                            String::new()
                        } else {
                            format!("：{stderr}")
                        }
                    ));
                }
                None if result.timed_out => outcome.messages.push(format!(
                    "钩子 {} 超时（{}s）",
                    command.command,
                    timeout.as_secs()
                )),
                _ => {}
            }
        }
        outcome
    }

    fn matching_commands(&self, event: HookEvent, tool: Option<&str>) -> Vec<&HookCommand> {
        let Some(matchers) = self.matchers.get(event.as_str()) else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        for matcher in matchers {
            if !matcher_matches(matcher.matcher.as_deref(), tool) {
                continue;
            }
            commands.extend(matcher.hooks.iter());
        }
        commands
    }
}

enum HookMessage {
    Block(String),
    Message(String),
}

fn interpret_json_stdout(stdout: &str) -> Option<HookMessage> {
    if !stdout.starts_with('{') {
        return None;
    }
    let value: Value = serde_json::from_str(stdout).ok()?;
    if let Some(decision) = value.get("decision").and_then(|value| value.as_str()) {
        if decision == "block" {
            let reason = value
                .get("reason")
                .and_then(|value| value.as_str())
                .unwrap_or("钩子阻止了该操作")
                .to_string();
            return Some(HookMessage::Block(reason));
        }
    }
    if let Some(decision) = value
        .get("hookSpecificOutput")
        .and_then(|output| output.get("permissionDecision"))
        .and_then(|value| value.as_str())
    {
        if decision == "deny" {
            let reason = value
                .get("hookSpecificOutput")
                .and_then(|output| output.get("permissionDecisionReason"))
                .and_then(|value| value.as_str())
                .unwrap_or("钩子拒绝了该工具调用")
                .to_string();
            return Some(HookMessage::Block(reason));
        }
    }
    if let Some(message) = value.get("systemMessage").and_then(|value| value.as_str()) {
        return Some(HookMessage::Message(message.to_string()));
    }
    None
}

/// 匹配器语义：空 / `*` 匹配全部，`|` 分隔多个工具名，忽略大小写。
pub fn matcher_matches(matcher: Option<&str>, tool: Option<&str>) -> bool {
    let Some(matcher) = matcher else {
        return true;
    };
    let matcher = matcher.trim();
    if matcher.is_empty() || matcher == "*" {
        return true;
    }
    let Some(tool) = tool else {
        // 非工具事件：只有通配匹配器生效。
        return false;
    };
    matcher
        .split('|')
        .map(str::trim)
        .any(|item| item.eq_ignore_ascii_case(tool) || item == "*")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(tool: &str, command: &str) -> HookMatcher {
        HookMatcher {
            matcher: Some(tool.into()),
            hooks: vec![HookCommand {
                kind: Some("command".into()),
                command: command.into(),
                timeout: Some(10),
            }],
        }
    }

    fn runner(matchers: Vec<(&str, HookMatcher)>, cwd: &std::path::Path) -> HookRunner {
        let mut map = BTreeMap::new();
        for (event, matcher) in matchers {
            map.entry(event.to_string())
                .or_insert_with(Vec::new)
                .push(matcher);
        }
        HookRunner::new(map, cwd, "session-1")
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nezha-hook-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn event_names_round_trip() {
        for event in HookEvent::ALL {
            assert_eq!(HookEvent::parse(event.as_str()), Some(event));
        }
        assert_eq!(
            HookEvent::parse("pre_tool_use"),
            Some(HookEvent::PreToolUse)
        );
        assert_eq!(
            HookEvent::parse("PRE-TOOL-USE"),
            Some(HookEvent::PreToolUse)
        );
        assert_eq!(HookEvent::parse("nope"), None);
    }

    #[test]
    fn matcher_semantics() {
        assert!(matcher_matches(None, Some("Bash")));
        assert!(matcher_matches(Some(""), Some("Bash")));
        assert!(matcher_matches(Some("*"), Some("Bash")));
        assert!(matcher_matches(Some("Bash|Read"), Some("Read")));
        assert!(matcher_matches(Some("bash"), Some("Bash")));
        assert!(!matcher_matches(Some("Write"), Some("Bash")));
        assert!(!matcher_matches(Some("Bash"), None));
    }

    #[test]
    fn payload_json_uses_claude_code_field_names() {
        let payload = HookPayload::new(HookEvent::PreToolUse, "s1", "/work")
            .with_tool("Bash", &json!({"command": "ls"}));
        let value = payload.to_json();
        assert_eq!(value["hook_event_name"], "PreToolUse");
        assert_eq!(value["tool_name"], "Bash");
        assert_eq!(value["tool_input"]["command"], "ls");
        assert_eq!(value["session_id"], "s1");
    }

    #[test]
    fn hook_receives_payload_on_stdin() {
        let dir = temp_dir();
        // 用 cat 把 stdin 原样写到 stdout，验证负载可读。
        let runner = runner(vec![("PreToolUse", matcher("Bash", "cat"))], &dir);
        let payload = HookPayload::new(HookEvent::PreToolUse, "s1", &dir)
            .with_tool("Bash", &json!({"command": "ls -la"}));
        let outcome = runner.run(&payload);
        assert!(!outcome.blocked);
        assert_eq!(outcome.ran, 1);
        assert!(outcome
            .messages
            .iter()
            .any(|message| message.contains("ls -la")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exit_code_two_blocks_with_stderr() {
        let dir = temp_dir();
        let runner = runner(
            vec![("PreToolUse", matcher("Bash", "echo 危险命令 >&2; exit 2"))],
            &dir,
        );
        let payload = HookPayload::new(HookEvent::PreToolUse, "s1", &dir)
            .with_tool("Bash", &json!({"command": "rm -rf /"}));
        let outcome = runner.run(&payload);
        assert!(outcome.blocked);
        assert_eq!(outcome.reason.as_deref(), Some("危险命令"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn json_decision_blocks() {
        let dir = temp_dir();
        let runner = runner(
            vec![(
                "PreToolUse",
                matcher("*", "printf '{\"decision\":\"block\",\"reason\":\"no\"}'"),
            )],
            &dir,
        );
        let payload = HookPayload::new(HookEvent::PreToolUse, "s1", &dir)
            .with_tool("Write", &json!({"file_path": "x"}));
        let outcome = runner.run(&payload);
        assert!(outcome.blocked);
        assert_eq!(outcome.reason.as_deref(), Some("no"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn system_message_is_surfaced() {
        let dir = temp_dir();
        let runner = runner(
            vec![(
                "PostToolUse",
                matcher("Bash", "printf '{\"systemMessage\":\"扫描完成\"}'"),
            )],
            &dir,
        );
        let payload = HookPayload::new(HookEvent::PostToolUse, "s1", &dir)
            .with_tool("Bash", &json!({"command": "true"}));
        let outcome = runner.run(&payload);
        assert!(outcome.messages.iter().any(|message| message == "扫描完成"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn non_matching_tool_skips_hook() {
        let dir = temp_dir();
        let runner = runner(
            vec![("PreToolUse", matcher("Bash", "echo should-not-run; exit 2"))],
            &dir,
        );
        let payload = HookPayload::new(HookEvent::PreToolUse, "s1", &dir)
            .with_tool("Read", &json!({"file_path": "x"}));
        let outcome = runner.run(&payload);
        assert!(!outcome.blocked);
        assert_eq!(outcome.ran, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_event_has_no_hooks() {
        let dir = temp_dir();
        let runner = runner(vec![("PreToolUse", matcher("Bash", "true"))], &dir);
        assert!(runner.has_event(HookEvent::PreToolUse));
        assert!(!runner.has_event(HookEvent::Stop));
        let payload = HookPayload::new(HookEvent::Stop, "s1", &dir);
        assert_eq!(runner.run(&payload).ran, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn disabled_runner_does_nothing() {
        let dir = temp_dir();
        let mut runner = runner(vec![("PreToolUse", matcher("Bash", "exit 2"))], &dir);
        runner.disabled = true;
        let payload =
            HookPayload::new(HookEvent::PreToolUse, "s1", &dir).with_tool("Bash", &json!({}));
        let outcome = runner.run(&payload);
        assert!(!outcome.blocked);
        assert_eq!(outcome.ran, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn non_zero_exit_is_warning_not_block() {
        let dir = temp_dir();
        let runner = runner(vec![("PostToolUse", matcher("*", "exit 3"))], &dir);
        let payload =
            HookPayload::new(HookEvent::PostToolUse, "s1", &dir).with_tool("Bash", &json!({}));
        let outcome = runner.run(&payload);
        assert!(!outcome.blocked);
        assert!(outcome
            .messages
            .iter()
            .any(|message| message.contains("退出码 3")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
