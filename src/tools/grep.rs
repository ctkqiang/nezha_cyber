//! `Grep` —— 按内容检索文件（基于 ripgrep 的正则语义）。

use std::path::{Path, PathBuf};

use regex::RegexBuilder;
use serde_json::{json, Value};

use crate::tools::read::display_path;
use crate::tools::{
    optional_str, required_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput,
};

/// 最多返回的匹配条数。
const MAX_MATCHES: usize = 250;
/// 最多扫描的文件数。
const MAX_FILES: usize = 2000;
/// 单个文件大小上限。
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// 展示时单行截断宽度。
const MAX_LINE_CHARS: usize = 300;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    "dist",
    "build",
    ".next",
    ".cache",
    ".idea",
    "vendor",
];

pub struct GrepTool;

impl Tool for GrepTool {
    fn name(&self) -> &'static str {
        "Grep"
    }

    fn description(&self) -> &'static str {
        "用正则搜索文件内容。默认返回命中的文件列表；output_mode=content 返回 `文件:行号: 内容`，=count 返回每个文件的命中数。可用 include 限定文件类型（如 `*.rs`），case_insensitive 忽略大小写。自动跳过 .git/target/node_modules 与二进制文件。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "正则表达式"
                },
                "path": {
                    "type": "string",
                    "description": "搜索目录或文件，默认工作目录"
                },
                "include": {
                    "type": "string",
                    "description": "文件 glob 过滤，如 `*.rs` 或 `*.{toml,json}`"
                },
                "output_mode": {
                    "type": "string",
                    "enum": ["files_with_matches", "content", "count"],
                    "description": "输出模式，默认 files_with_matches"
                },
                "case_insensitive": {
                    "type": "boolean",
                    "description": "忽略大小写，默认 false"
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
            "Grep({})",
            input
                .get("pattern")
                .and_then(|value| value.as_str())
                .unwrap_or("?")
        )
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let pattern = required_str(input, "pattern")?;
        if pattern.trim().is_empty() {
            return Err(ToolError::InvalidInput("pattern 不能为空".into()));
        }
        let case_insensitive = input
            .get("case_insensitive")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(case_insensitive)
            .build()
            .map_err(|error| ToolError::InvalidInput(format!("正则无效：{error}")))?;

        let base = match optional_str(input, "path") {
            Some(path) => ctx.resolve_path(&path)?,
            None => ctx.cwd.clone(),
        };
        if !base.exists() {
            return Err(ToolError::Failed(format!("路径不存在：{}", base.display())));
        }

        let include =
            optional_str(input, "include").and_then(|pattern| glob::Pattern::new(&pattern).ok());
        let mode =
            optional_str(input, "output_mode").unwrap_or_else(|| "files_with_matches".into());

        let mut files = Vec::new();
        if base.is_file() {
            files.push(base.clone());
        } else {
            collect_files(&base, include.as_ref(), &mut files, ctx)?;
        }

        let mut content_lines: Vec<String> = Vec::new();
        let mut file_hits: Vec<(String, usize)> = Vec::new();
        let mut total_matches = 0usize;
        let mut truncated = false;

        'files: for file in &files {
            ctx.check_cancel()?;
            let Some(text) = read_text(file) else {
                continue;
            };
            let mut count = 0usize;
            for (index, line) in text.lines().enumerate() {
                if !regex.is_match(line) {
                    continue;
                }
                count += 1;
                total_matches += 1;
                if mode == "content" {
                    let line = if line.chars().count() > MAX_LINE_CHARS {
                        let head: String = line.chars().take(MAX_LINE_CHARS).collect();
                        format!("{head}…")
                    } else {
                        line.to_string()
                    };
                    content_lines.push(format!(
                        "{}:{}: {}",
                        display_path(file, &ctx.cwd),
                        index + 1,
                        line.trim_end()
                    ));
                }
                if total_matches >= MAX_MATCHES {
                    truncated = true;
                    if mode == "content" {
                        break 'files;
                    }
                }
            }
            if count > 0 {
                file_hits.push((display_path(file, &ctx.cwd), count));
            }
        }

        if file_hits.is_empty() {
            return Ok(ToolOutput::ok(format!("没有匹配 {pattern} 的内容")));
        }

        let mut out = String::new();
        match mode.as_str() {
            "content" => {
                out.push_str(&content_lines.join("\n"));
                out.push('\n');
            }
            "count" => {
                for (path, count) in &file_hits {
                    out.push_str(&format!("{path}:{count}\n"));
                }
            }
            _ => {
                for (path, _) in &file_hits {
                    out.push_str(&format!("{path}\n"));
                }
            }
        }
        if truncated {
            out.push_str(&format!("\n（命中数超过 {MAX_MATCHES}，结果已截断）\n"));
        }
        Ok(ToolOutput::ok(out))
    }
}

fn read_text(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).to_string())
}

fn collect_files(
    dir: &Path,
    include: Option<&glob::Pattern>,
    out: &mut Vec<PathBuf>,
    ctx: &ToolContext,
) -> Result<(), ToolError> {
    if out.len() >= MAX_FILES {
        return Ok(());
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        ctx.check_cancel()?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        if file_type.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            collect_files(&path, include, out, ctx)?;
        } else if file_type.is_file() {
            if name.starts_with('.') {
                continue;
            }
            if let Some(pattern) = include {
                if !pattern.matches(&name) {
                    continue;
                }
            }
            out.push(path);
            if out.len() >= MAX_FILES {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ctx() -> (ToolContext, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-grep-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/main.rs"),
            "fn main() {\n    // TODO: 扫描\n    println!(\"hello\");\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/lib.rs"), "pub fn helper() {}\n").unwrap();
        std::fs::write(dir.join("README.md"), "TODO list\n").unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        GrepTool.execute(&input, ctx)
    }

    #[test]
    fn files_mode_lists_files() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "TODO"})).unwrap();
        assert!(out.content.contains("src/main.rs"));
        assert!(out.content.contains("README.md"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn content_mode_includes_line_numbers() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "TODO", "output_mode": "content"})).unwrap();
        assert!(out.content.contains("src/main.rs:2:"));
        assert!(out.content.contains("扫描"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn count_mode_counts_per_file() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "TODO", "output_mode": "count"})).unwrap();
        assert!(out.content.contains("README.md:1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn include_filters_file_types() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "TODO", "include": "*.md"})).unwrap();
        assert!(out.content.contains("README.md"));
        assert!(!out.content.contains("main.rs"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn case_insensitive_flag_works() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "todo", "case_insensitive": true})).unwrap();
        assert!(out.content.contains("README.md"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn case_sensitive_is_default() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "todo"})).unwrap();
        assert!(out.content.contains("没有匹配"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn searches_single_file() {
        let (ctx, dir) = temp_ctx();
        let out = run(&ctx, json!({"pattern": "helper", "path": "src/lib.rs"})).unwrap();
        assert!(out.content.contains("src/lib.rs"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_regex_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(matches!(
            run(&ctx, json!({"pattern": "([a-"})).unwrap_err(),
            ToolError::InvalidInput(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn skips_binary_and_noisy_dirs() {
        let (ctx, dir) = temp_ctx();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target/x.rs"), "TODO\n").unwrap();
        std::fs::write(dir.join("bin.dat"), [0u8, 20, 20]).unwrap();
        let out = run(&ctx, json!({"pattern": "TODO"})).unwrap();
        assert!(!out.content.contains("target"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_path_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"pattern": "x", "path": "nope"})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
