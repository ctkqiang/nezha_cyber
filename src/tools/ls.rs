//! `LS` —— 列出目录内容。

use std::path::Path;

use serde_json::{json, Value};

use crate::tools::read::display_path;
use crate::tools::{optional_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput};

/// 最多列出的条目数。
const MAX_ENTRIES: usize = 200;

pub struct LsTool;

impl Tool for LsTool {
    fn name(&self) -> &'static str {
        "LS"
    }

    fn description(&self) -> &'static str {
        "列出目录内容（目录在前，文件附大小），默认当前工作目录。用于了解项目结构；查找特定文件请用 Glob，检索内容请用 Grep。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "目录路径，默认工作目录"
                }
            },
            "required": []
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    fn summary(&self, input: &Value) -> String {
        match input.get("path").and_then(|value| value.as_str()) {
            Some(path) => format!("LS({path})"),
            None => "LS(.)".into(),
        }
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let path = match optional_str(input, "path") {
            Some(path) => ctx.resolve_path(&path)?,
            None => ctx.cwd.clone(),
        };
        if !path.exists() {
            return Err(ToolError::Failed(format!(
                "目录不存在：{}",
                display_path(&path, &ctx.cwd)
            )));
        }
        if !path.is_dir() {
            return Err(ToolError::Failed(format!(
                "{} 不是目录",
                display_path(&path, &ctx.cwd)
            )));
        }

        let mut entries: Vec<(bool, String, String)> = Vec::new();
        let read = std::fs::read_dir(&path)
            .map_err(|error| ToolError::Failed(format!("读取目录失败：{error}")))?;
        for entry in read.flatten() {
            ctx.check_cancel()?;
            let name = entry.file_name().to_string_lossy().to_string();
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|meta| meta.is_dir()).unwrap_or(false);
            let size = if is_dir {
                String::new()
            } else {
                meta.map(|meta| format_size(meta.len())).unwrap_or_default()
            };
            entries.push((is_dir, name, size));
        }

        if entries.is_empty() {
            return Ok(ToolOutput::ok(format!(
                "{} 是空目录",
                display_path(&path, &ctx.cwd)
            )));
        }

        entries.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.to_lowercase().cmp(&right.1.to_lowercase()))
        });
        let total = entries.len();
        entries.truncate(MAX_ENTRIES);

        let mut out = String::new();
        for (is_dir, name, size) in &entries {
            if *is_dir {
                out.push_str(&format!("{name}/\n"));
            } else if size.is_empty() {
                out.push_str(&format!("{name}\n"));
            } else {
                out.push_str(&format!("{name}  {size}\n"));
            }
        }
        if total > MAX_ENTRIES {
            out.push_str(&format!("\n（共 {total} 项，只显示前 {MAX_ENTRIES} 项）\n"));
        }
        Ok(ToolOutput::ok(out))
    }
}

/// 人类可读的文件大小。
fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes}B")
    } else {
        format!("{size:.1}{}", UNITS[unit])
    }
}

/// 目录是否位于沙箱内（供测试与调试使用）。
pub fn within_sandbox(path: &Path, ctx: &ToolContext) -> bool {
    ctx.resolve_path(&path.to_string_lossy()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_ctx() -> (ToolContext, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-ls-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("README.md"), "# title").unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        LsTool.execute(&input, ctx)
    }

    #[test]
    fn lists_directories_first() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({})).unwrap();
        let lines: Vec<&str> = out.content.lines().collect();
        assert_eq!(lines[0], "src/");
        assert!(lines.iter().any(|line| line.starts_with("README.md")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn lists_subdirectory() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"path": "src"})).unwrap();
        assert!(out.content.contains("main.rs"));
        assert!(!out.content.contains("README.md"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_directory_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"path": "nope"})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn file_path_is_error() {
        let (ctx, dir) = temp_ctx();
        let error = run(&ctx, json!({"path": "README.md"})).unwrap_err();
        assert!(error.to_string().contains("不是目录"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn format_size_is_human_readable() {
        assert_eq!(format_size(500), "500B");
        assert_eq!(format_size(2048), "2.0KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0MB");
    }

    #[test]
    fn empty_directory_message() {
        let dir = std::env::temp_dir().join(format!("nezha-ls-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolContext::new(&dir, "s");
        let out = LsTool.execute(&json!({}), &ctx).unwrap();
        assert!(out.content.contains("空目录"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
