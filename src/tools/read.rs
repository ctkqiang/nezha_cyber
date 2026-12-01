//! `Read` —— 读取文件内容。

use std::path::Path;

use serde_json::{json, Value};

use crate::tools::{
    optional_usize, required_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput,
};

/// 单次读取的最大行数。
const MAX_LINES: usize = 2000;
/// 单行最大字符数，避免超长压缩文件撑爆上下文。
const MAX_LINE_CHARS: usize = 2000;
/// 单次返回的最大字符数。
const MAX_OUTPUT_CHARS: usize = 120_000;

pub struct ReadTool;

impl Tool for ReadTool {
    fn name(&self) -> &'static str {
        "Read"
    }

    fn description(&self) -> &'static str {
        "读取本地文件。返回带行号的内容，默认最多 2000 行，可用 offset（起始行，从 1 开始）与 limit 分页读取。支持源码、配置、日志与 PDF；二进制文件、图像会返回错误。读取之前优先用 Glob/Grep 定位文件。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "文件路径，相对工作目录或绝对路径"
                },
                "offset": {
                    "type": "integer",
                    "description": "起始行号（从 1 开始），默认 1"
                },
                "limit": {
                    "type": "integer",
                    "description": "读取行数，默认 2000，最大 2000"
                }
            },
            "required": ["file_path"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    fn summary(&self, input: &Value) -> String {
        format!(
            "Read({})",
            input
                .get("file_path")
                .and_then(|value| value.as_str())
                .unwrap_or("?")
        )
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let requested = required_str(input, "file_path")?;
        let path = ctx.resolve_path(&requested)?;
        if !path.exists() {
            return Err(ToolError::Failed(format!(
                "文件不存在：{}",
                display_path(&path, &ctx.cwd)
            )));
        }
        if path.is_dir() {
            return Err(ToolError::Failed(format!(
                "{} 是目录，请使用 LS 工具",
                display_path(&path, &ctx.cwd)
            )));
        }

        let extension = path
            .extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        if extension == "pdf" {
            return read_pdf(&path, &ctx.cwd);
        }
        if matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "mp4" | "mov"
        ) {
            return Err(ToolError::Failed(format!(
                "{} 是二进制媒体文件，Read 不返回其内容",
                display_path(&path, &ctx.cwd)
            )));
        }

        let bytes = std::fs::read(&path)
            .map_err(|error| ToolError::Failed(format!("读取失败：{error}")))?;
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            return Err(ToolError::Failed(format!(
                "{} 看起来是二进制文件",
                display_path(&path, &ctx.cwd)
            )));
        }
        let text = String::from_utf8_lossy(&bytes).to_string();

        let offset = optional_usize(input, "offset").unwrap_or(1).max(1);
        let limit = optional_usize(input, "limit")
            .unwrap_or(MAX_LINES)
            .clamp(1, MAX_LINES);

        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        if total == 0 {
            return Ok(ToolOutput::ok(format!(
                "{} 是空文件",
                display_path(&path, &ctx.cwd)
            )));
        }
        if offset > total {
            return Err(ToolError::Failed(format!(
                "offset {offset} 超出文件行数（共 {total} 行）"
            )));
        }

        let start = offset - 1;
        let end = (start + limit).min(total);
        let mut out = String::new();
        for (index, line) in lines[start..end].iter().enumerate() {
            let number = start + index + 1;
            let line = if line.chars().count() > MAX_LINE_CHARS {
                let head: String = line.chars().take(MAX_LINE_CHARS).collect();
                format!("{head}…")
            } else {
                (*line).to_string()
            };
            out.push_str(&format!("{number:>6}\t{line}\n"));
        }

        if end < total {
            out.push_str(&format!(
                "\n... 还有 {} 行未显示（offset={} 继续读取）\n",
                total - end,
                end + 1
            ));
        }
        if out.chars().count() > MAX_OUTPUT_CHARS {
            out = crate::tools::truncate_middle(&out, MAX_OUTPUT_CHARS);
        }
        Ok(ToolOutput::ok(out))
    }
}

fn read_pdf(path: &Path, cwd: &Path) -> Result<ToolOutput, ToolError> {
    let text = pdf_extract::extract_text(path)
        .map_err(|error| ToolError::Failed(format!("PDF 解析失败：{error}")))?;
    let text = text.trim();
    if text.is_empty() {
        return Ok(ToolOutput::ok(format!(
            "{} 没有可提取的文本（可能是扫描件）",
            display_path(path, cwd)
        )));
    }
    Ok(ToolOutput::ok(crate::tools::truncate_middle(
        text,
        MAX_OUTPUT_CHARS,
    )))
}

/// 展示用路径：尽量相对工作目录。
pub fn display_path(path: &Path, cwd: &Path) -> String {
    path.strip_prefix(cwd)
        .map(|relative| relative.display().to_string())
        .unwrap_or_else(|_| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolRegistry;

    fn temp_ctx() -> (ToolContext, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-read-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        (ToolContext::new(&dir, "session"), dir)
    }

    fn run(ctx: &ToolContext, input: Value) -> Result<ToolOutput, ToolError> {
        ReadTool.execute(&input, ctx)
    }

    #[test]
    fn reads_file_with_line_numbers() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "alpha\nbeta\n").unwrap();
        let out = run(&ctx, json!({"file_path": "a.txt"})).unwrap();
        assert!(out.content.contains("1\talpha"));
        assert!(out.content.contains("2\tbeta"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn offset_and_limit_paginate() {
        let (ctx, dir) = temp_ctx();
        let text: String = (1..=10).map(|n| format!("line{n}\n")).collect();
        std::fs::write(dir.join("a.txt"), text).unwrap();
        let out = run(&ctx, json!({"file_path": "a.txt", "offset": 3, "limit": 2})).unwrap();
        assert!(out.content.contains("3\tline3"));
        assert!(out.content.contains("4\tline4"));
        assert!(!out.content.contains("5\tline5"));
        assert!(out.content.contains("还有 6 行未显示"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_file_is_error() {
        let (ctx, dir) = temp_ctx();
        assert!(run(&ctx, json!({"file_path": "nope.txt"})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn directory_is_rejected() {
        let (ctx, dir) = temp_ctx();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let error = run(&ctx, json!({"file_path": "sub"})).unwrap_err();
        assert!(error.to_string().contains("LS"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_file_reports_empty() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("empty.txt"), "").unwrap();
        let out = run(&ctx, json!({"file_path": "empty.txt"})).unwrap();
        assert!(out.content.contains("空文件"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn binary_file_is_rejected() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
        let error = run(&ctx, json!({"file_path": "bin.dat"})).unwrap_err();
        assert!(error.to_string().contains("二进制"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn image_is_rejected_with_message() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("x.png"), "not really png").unwrap();
        let error = run(&ctx, json!({"file_path": "x.png"})).unwrap_err();
        assert!(error.to_string().contains("媒体文件"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn offset_beyond_eof_is_error() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        assert!(run(&ctx, json!({"file_path": "a.txt", "offset": 9})).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn schema_requires_file_path() {
        let tool = ToolRegistry::builtin();
        let definition = tool.definitions(Some(&["Read".to_string()])).pop().unwrap();
        assert_eq!(definition.function.parameters["required"][0], "file_path");
    }

    #[test]
    fn path_outside_cwd_is_denied() {
        let (ctx, dir) = temp_ctx();
        let error = run(&ctx, json!({"file_path": "../../etc/passwd"})).unwrap_err();
        assert!(matches!(error, ToolError::Denied(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn long_line_is_truncated() {
        let (ctx, dir) = temp_ctx();
        std::fs::write(dir.join("long.txt"), "x".repeat(5000)).unwrap();
        let out = run(&ctx, json!({"file_path": "long.txt"})).unwrap();
        assert!(out.content.contains('…'));
        let _ = std::fs::remove_dir_all(dir);
    }
}
