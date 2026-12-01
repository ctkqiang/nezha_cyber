//! `Glob` —— 按文件名模式查找文件（按修改时间排序）。

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{json, Value};

use crate::tools::read::display_path;
use crate::tools::{
    optional_str, required_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput,
};

/// 最多返回的文件数。
const MAX_RESULTS: usize = 200;

pub struct GlobTool;

impl Tool for GlobTool {
    fn name(&self) -> &'static str {
        "Glob"
    }

    fn description(&self) -> &'static str {
        "按 glob 模式查找文件，例如 `**/*.rs`、`src/**/*.md`、`*_test.go`。结果按修改时间倒序（最近改动的在前），最多 200 条。用于按名字定位文件；按内容搜索请用 Grep。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "glob 模式，如 `**/*.rs` 或 `src/**/*.toml`"
                },
                "path": {
                    "type": "string",
                    "description": "搜索根目录，默认工作目录"
                }
            },
            "required": ["pattern"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    fn summary(&self, input: &Value) -> String {
        format!(
            "Glob({})",
            input
                .get("pattern")
                .and_then(|value| value.as_str())
                .unwrap_or("?")
        )
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let pattern = required_str(input, "pattern")?;
        let pattern = pattern.trim();
        if pattern.is_empty() {
            return Err(ToolError::InvalidInput("pattern 不能为空".into()));
        }

        let base = match optional_str(input, "path") {
            Some(path) => ctx.resolve_path(&path)?,
            None => ctx.cwd.clone(),
        };
        if !base.exists() {
            return Err(ToolError::Failed(format!("路径不存在：{}", base.display())));
        }

        let full_pattern = if Path::new(pattern).is_absolute() {
            pattern.to_string()
        } else {
            base.join(pattern).to_string_lossy().to_string()
        };

        let mut matches: Vec<(PathBuf, SystemTime)> = Vec::new();
        let entries = glob::glob(&full_pattern)
            .map_err(|error| ToolError::InvalidInput(format!("glob 模式无效：{error}")))?;

        for entry in entries.flatten() {
            ctx.check_cancel()?;
            let is_noise = entry.components().any(|component| {
                matches!(
                    component.as_os_str().to_str(),
                    Some(".git")
                        | Some("target")
                        | Some("node_modules")
                        | Some(".venv")
                        | Some("__pycache__")
                )
            });
            if is_noise || !entry.is_file() {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            matches.push((entry, modified));
            if matches.len() >= MAX_RESULTS * 4 {
                break;
            }
        }

        if matches.is_empty() {
            return Ok(ToolOutput::ok(format!("没有找到匹配 {pattern} 的文件")));
        }

        matches.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        matches.truncate(MAX_RESULTS);
        let mut out = String::new();
        for (path, _) in &matches {
            out.push_str(&display_path(path, &ctx.cwd));
            out.push('\n');
        }
        if matches.len() == MAX_RESULTS {
            out.push_str(&format!("\n（已截断，只显示前 {MAX_RESULTS} 条）\n"));
        }
        Ok(ToolOutput::ok(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ctx() -> (ToolContext, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-glob-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        std::fs::write(dir.join("README.md"), "# x").unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        GlobTool.execute(&input, ctx)
    }

    #[test]
    fn finds_rust_files() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "**/*.rs"})).unwrap();
        assert!(out.content.contains("src/main.rs"));
        assert!(out.content.contains("src/lib.rs"));
        assert!(!out.content.contains("README.md"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn supports_subdirectory_root() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "*.rs", "path": "src"})).unwrap();
        assert!(out.content.contains("src/main.rs"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn no_match_is_not_error() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "**/*.xyz"})).unwrap();
        assert!(!out.is_error);
        assert!(out.content.contains("没有找到"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_pattern_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(matches!(
            run(&ctx, json!({"pattern": "["})).unwrap_err(),
            ToolError::InvalidInput(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ignores_git_and_target_directories() {
        let (ctx, dir) = temp_ctx();
        std::fs::create_dir_all(dir.join(".git/objects")).unwrap();
        std::fs::write(dir.join(".git/objects/x.rs"), "").unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target/y.rs"), "").unwrap();
        let out = run(&ctx, json!({"pattern": "**/*.rs"})).unwrap();
        assert!(!out.content.contains(".git"));
        assert!(!out.content.contains("target"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_base_path_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"pattern": "*", "path": "nope"})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_pattern_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"pattern": " "})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
