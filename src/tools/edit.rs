//! `Edit` —— 精确字符串替换（Claude Code 的 Edit 语义）。

use serde_json::{json, Value};

use crate::tools::diff;
use crate::tools::read::display_path;
use crate::tools::{required_str, Tool, ToolContext, ToolDisplay, ToolError, ToolKind, ToolOutput};

pub struct EditTool;

impl Tool for EditTool {
    fn name(&self) -> &'static str {
        "Edit"
    }

    fn description(&self) -> &'static str {
        "在文件中做精确字符串替换：old_string 必须在文件中唯一出现（除非 replace_all=true）。修改前应先 Read 该文件。old_string 必须包含足够的上下文以保证唯一，且不能为空。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "要修改的文件路径"
                },
                "old_string": {
                    "type": "string",
                    "description": "要被替换的原始文本，必须唯一匹配"
                },
                "new_string": {
                    "type": "string",
                    "description": "替换后的文本，必须与 old_string 不同"
                },
                "replace_all": {
                    "type": "boolean",
                    "description": "是否替换所有匹配（默认 false，要求唯一匹配）"
                }
            },
            "required": ["file_path", "old_string", "new_string"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }

    fn summary(&self, input: &Value) -> String {
        format!(
            "Edit({})",
            input
                .get("file_path")
                .and_then(|value| value.as_str())
                .unwrap_or("?")
        )
    }

    fn detail(&self, input: &Value) -> Option<String> {
        let old = input.get("old_string")?.as_str()?;
        let new = input.get("new_string")?.as_str()?;
        let preview = diff::unified(old, new, 3);
        if preview.is_empty() {
            None
        } else {
            Some(preview)
        }
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let requested = required_str(input, "file_path")?;
        let old_string = required_str(input, "old_string")?;
        let new_string = required_str(input, "new_string")?;
        let replace_all = input
            .get("replace_all")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);

        if old_string.is_empty() {
            return Err(ToolError::InvalidInput("old_string 不能为空".into()));
        }
        if old_string == new_string {
            return Err(ToolError::InvalidInput(
                "old_string 与 new_string 相同，无需修改".into(),
            ));
        }

        let path = ctx.resolve_path(&requested)?;
        if !path.is_file() {
            return Err(ToolError::Failed(format!(
                "文件不存在：{}",
                display_path(&path, &ctx.cwd)
            )));
        }
        let before = std::fs::read_to_string(&path)
            .map_err(|error| ToolError::Failed(format!("读取失败：{error}")))?;

        let occurrences = before.matches(&old_string).count();
        if occurrences == 0 {
            return Err(ToolError::Failed(format!(
                "在 {} 中找不到 old_string。请先用 Read 确认原文（注意缩进与空白）。",
                display_path(&path, &ctx.cwd)
            )));
        }
        if occurrences > 1 && !replace_all {
            return Err(ToolError::Failed(format!(
                "old_string 在 {} 中出现了 {occurrences} 次。请补充上下文使其唯一，或设置 replace_all=true。",
                display_path(&path, &ctx.cwd)
            )));
        }

        let after = if replace_all {
            before.replace(&old_string, &new_string)
        } else {
            before.replacen(&old_string, &new_string, 1)
        };
        std::fs::write(&path, &after)
            .map_err(|error| ToolError::Failed(format!("写入失败：{error}")))?;

        let unified = diff::unified(&before, &after, 3);
        let summary = diff::summary(&before, &after);
        let replacements = if replace_all { occurrences } else { 1 };
        let content = format!(
            "已修改 {}（{summary}，替换 {replacements} 处）",
            display_path(&path, &ctx.cwd)
        );
        let mut output = ToolOutput::ok(content);
        if !unified.is_empty() {
            output = output.with_display(ToolDisplay::Diff(unified));
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ctx() -> (ToolContext, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-edit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        EditTool.execute(&input, ctx)
    }

    #[test]
    fn replaces_unique_string() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "let x = 1;\n").unwrap();
        let out = run(
            &ctx,
            json!({"file_path": "a.txt", "old_string": "let x = 1;", "new_string": "let x = 2;"}),
        )
        .unwrap();
        assert!(!out.is_error);
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "let x = 2;\n"
        );
        assert!(out.display.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ambiguous_match_is_rejected() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "x\nx\n").unwrap();
        let error = run(
            &ctx,
            json!({"file_path": "a.txt", "old_string": "x", "new_string": "y"}),
        )
        .unwrap_err();
        assert!(error.to_string().contains("2 次"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn replace_all_replaces_every_occurrence() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "x\nx\n").unwrap();
        run(
            &ctx,
            json!({"file_path": "a.txt", "old_string": "x", "new_string": "y", "replace_all": true}),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "y\ny\n"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_old_string_is_error() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "abc\n").unwrap();
        let error = run(
            &ctx,
            json!({"file_path": "a.txt", "old_string": "zzz", "new_string": "y"}),
        )
        .unwrap_err();
        assert!(error.to_string().contains("找不到"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_file_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(
            &ctx,
            json!({"file_path": "nope.txt", "old_string": "a", "new_string": "b"})
        )
        .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_old_string_is_rejected() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "abc\n").unwrap();
        assert!(matches!(
            run(
                &ctx,
                json!({"file_path": "a.txt", "old_string": "", "new_string": "y"})
            )
            .unwrap_err(),
            ToolError::InvalidInput(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identical_strings_are_rejected() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "abc\n").unwrap();
        assert!(run(
            &ctx,
            json!({"file_path": "a.txt", "old_string": "a", "new_string": "a"})
        )
        .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn preserves_trailing_newline() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "a\nb\n").unwrap();
        run(
            &ctx,
            json!({"file_path": "a.txt", "old_string": "b", "new_string": "c"}),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "a\nc\n"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detail_returns_diff_preview() {
        let tool = EditTool;
        let detail = tool
            .detail(&json!({"old_string": "a", "new_string": "b"}))
            .unwrap();
        assert!(detail.contains("+b"));
    }
}
