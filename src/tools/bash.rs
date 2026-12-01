//! `Bash` —— 执行 shell 命令。

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{json, Value};

use crate::process;
use crate::tools::{
    optional_str, optional_usize, required_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput,
};

/// 默认超时 120 秒。
const DEFAULT_TIMEOUT_MS: u64 = 120_000;
/// 最大超时 10 分钟。
const MAX_TIMEOUT_MS: u64 = 600_000;
/// 返回内容上限。
const MAX_OUTPUT_CHARS: usize = 30_000;

pub struct BashTool;

impl Tool for BashTool {
    fn name(&self) -> &'static str {
        "Bash"
    }

    fn description(&self) -> &'static str {
        "在工作目录中执行 shell 命令并返回 stdout/stderr。适合构建、测试、git、nmap、curl 等一切命令行操作。命令会按当前权限模式评估：bypass 直接执行，default/plan 下需要确认或被拒绝。默认超时 120 秒，可用 timeout（毫秒）调整，上限 600 秒。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "要执行的命令（经由 sh -c 执行）"
                },
                "description": {
                    "type": "string",
                    "description": "命令用途的 5-10 字说明，展示在界面上"
                },
                "timeout": {
                    "type": "integer",
                    "description": "超时时间（毫秒），默认 120000，最大 600000"
                }
            },
            "required": ["command"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Execute
    }

    fn summary(&self, input: &Value) -> String {
        if let Some(description) = optional_str(input, "description") {
            return format!("Bash({description})");
        }
        let command = input
            .get("command")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        format!("Bash({})", crate::text::truncate_width(command, 72))
    }

    fn detail(&self, input: &Value) -> Option<String> {
        input
            .get("command")
            .and_then(|value| value.as_str())
            .map(|command| command.to_string())
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let command = required_str(input, "command")?;
        if command.trim().is_empty() {
            return Err(ToolError::InvalidInput("command 不能为空".into()));
        }
        let timeout_ms = optional_usize(input, "timeout")
            .map(|value| value as u64)
            .unwrap_or(DEFAULT_TIMEOUT_MS)
            .clamp(10, MAX_TIMEOUT_MS);

        ctx.check_cancel()?;
        let result = process::run_shell(
            &command,
            &ctx.cwd,
            None,
            Duration::from_millis(timeout_ms),
            Some(&ctx.cancel),
        )
        .map_err(|error| {
            if ctx.cancel.load(Ordering::Relaxed) {
                ToolError::Cancelled
            } else {
                ToolError::Failed(error)
            }
        })?;

        let mut parts: Vec<String> = Vec::new();
        if !result.stdout.trim().is_empty() {
            parts.push(result.stdout.trim_end().to_string());
        }
        if !result.stderr.trim().is_empty() {
            parts.push(format!("[stderr]\n{}", result.stderr.trim_end()));
        }
        if result.timed_out {
            parts.push(format!("[超时] 命令在 {timeout_ms}ms 后仍未结束，已被终止"));
        } else if let Some(code) = result.status {
            if code != 0 {
                parts.push(format!("[exit code {code}]"));
            }
        }
        if parts.is_empty() {
            parts.push("(无输出)".into());
        }
        let mut content = parts.join("\n");
        if content.chars().count() > MAX_OUTPUT_CHARS {
            content = crate::tools::truncate_middle(&content, MAX_OUTPUT_CHARS);
        }

        let failed = result.timed_out || result.status.map(|code| code != 0).unwrap_or(false);
        Ok(ToolOutput {
            content,
            is_error: failed,
            display: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ctx() -> (ToolContext, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-bash-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        BashTool.execute(&input, ctx)
    }

    #[test]
    fn echoes_stdout() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"command": "echo hello"})).unwrap();
        assert!(!out.is_error);
        assert_eq!(out.content.trim(), "hello");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn runs_in_working_directory() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("marker.txt"), "x").unwrap();
        let out = run(&ctx, json!({"command": "ls"})).unwrap();
        assert!(out.content.contains("marker.txt"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn non_zero_exit_is_error_with_code() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"command": "exit 3"})).unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("exit code 3"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stderr_is_captured() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"command": "echo oops 1>&2"})).unwrap();
        assert!(out.content.contains("[stderr]"));
        assert!(out.content.contains("oops"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn timeout_kills_command() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"command": "sleep 5", "timeout": 100})).unwrap();
        assert!(out.is_error);
        assert!(out.content.contains("超时"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_output_is_reported() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"command": "true"})).unwrap();
        assert!(out.content.contains("无输出"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_command_is_rejected() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"command": "  "})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn summary_prefers_description() {
        let summary =
            BashTool.summary(&json!({"command": "nmap -sV x", "description": "端口扫描"}));
        assert_eq!(summary, "Bash(端口扫描)");
    }

    #[test]
    fn summary_truncates_long_command() {
        let summary = BashTool.summary(&json!({"command": "x".repeat(200)}));
        assert!(summary.chars().count() < 90);
    }

    #[test]
    fn cancel_stops_running_command() {
        let (ctx, dir) = temp_ctx();
        let cancel = ctx.cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            cancel.store(true, Ordering::Relaxed);
        });
        let error = run(&ctx, json!({"command": "sleep 5"})).unwrap_err();
        assert!(matches!(error, ToolError::Cancelled));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn output_is_truncated() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"command": "yes x | head -c 40000"})).unwrap();
        assert!(out.content.chars().count() < MAX_OUTPUT_CHARS + 200);
        let _ = std::fs::remove_dir_all(dir);
    }
}
