//! `Write` —— 写入或覆写文件。

use serde_json::{json, Value};

use crate::tools::diff;
use crate::tools::read::display_path;
use crate::tools::{required_str, Tool, ToolContext, ToolDisplay, ToolError, ToolKind, ToolOutput};

/// 单次写入的最大字节数。
const MAX_BYTES: usize = 10 * 1024 * 1024;

pub struct WriteTool;

impl Tool for WriteTool {
    fn name(&self) -> &'static str {
        "Write"
    }

    fn description(&self) -> &'static str {
        "把内容写入文件（不存在则创建，存在则整体覆写），自动创建父目录。修改已有文件时优先用 Edit 做局部替换，避免覆盖他人改动。单文件上限 10MB。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "目标文件路径"
                },
                "content": {
                    "type": "string",
                    "description": "完整文件内容"
                }
            },
            "required": ["file_path", "content"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }

    fn summary(&self, input: &Value) -> String {
        format!(
            "Write({})",
            input
                .get("file_path")
                .and_then(|value| value.as_str())
                .unwrap_or("?")
        )
    }

    fn detail(&self, input: &Value) -> Option<String> {
        let path = input.get("file_path")?.as_str()?;
        let content = input.get("content")?.as_str()?;
        let lines = content.lines().count();
        Some(format!("写入 {path}\n{lines} 行 · {} 字节", content.len()))
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let requested = required_str(input, "file_path")?;
        let content = required_str(input, "content")?;
        if content.len() > MAX_BYTES {
            return Err(ToolError::InvalidInput(format!(
                "内容过大（{} 字节），上限 {} 字节",
                content.len(),
                MAX_BYTES
            )));
        }

        let path = ctx.resolve_path(&requested)?;
        let existed = path.is_file();
        let before = if existed {
            std::fs::read_to_string(&path).ok()
        } else {
            None
        };

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| ToolError::Failed(format!("创建目录失败：{error}")))?;
        }
        std::fs::write(&path, &content)
            .map_err(|error| ToolError::Failed(format!("写入失败：{error}")))?;

        let lines = content.lines().count();
        let display_path = display_path(&path, &ctx.cwd);

        let (content_text, display) = match before {
            Some(before) if before != content => {
                let summary = diff::summary(&before, &content);
                (
                    format!("已更新 {display_path}（{summary}，共 {lines} 行）"),
                    {
                        let unified = diff::unified(&before, &content, 3);
                        if unified.is_empty() {
                            None
                        } else {
                            Some(ToolDisplay::Diff(unified))
                        }
                    },
                )
            }
            Some(_) => (format!("{display_path} 内容未变化（{lines} 行）"), None),
            None => (format!("已创建 {display_path}（{lines} 行）"), None),
        };

        let mut output = ToolOutput::ok(content_text);
        if let Some(display) = display {
            output = output.with_display(display);
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ctx() -> (ToolContext, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-write-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        WriteTool.execute(&input, ctx)
    }

    #[test]
    fn creates_new_file() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"file_path": "a.txt", "content": "hello\n"})).unwrap();
        assert!(out.content.contains("已创建"));
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "hello\n"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn creates_parent_directories() {
        let (ctx, dir) = temp_ctx();
        run(
            &ctx,
            json!({"file_path": "deep/nested/a.txt", "content": "x"}),
        )
        .unwrap();
        assert!(dir.join("deep/nested/a.txt").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn overwrite_reports_diff() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let out = run(&ctx, json!({"file_path": "a.txt", "content": "two\n"})).unwrap();
        assert!(out.content.contains("已更新"));
        assert!(matches!(out.display, Some(ToolDisplay::Diff(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identical_content_reports_unchanged() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "same\n").unwrap();
        let out = run(&ctx, json!({"file_path": "a.txt", "content": "same\n"})).unwrap();
        assert!(out.content.contains("未变化"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_content_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"file_path": "a.txt"})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn path_outside_cwd_is_denied() {
        let (ctx, dir) = temp_ctx();
        assert!(matches!(
            run(&ctx, json!({"file_path": "../x.txt", "content": "x"})).unwrap_err(),
            ToolError::Denied(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detail_shows_line_count() {
        let detail = WriteTool
            .detail(&json!({"file_path": "a.txt", "content": "a\nb"}))
            .unwrap();
        assert!(detail.contains("2 行"));
    }
}
