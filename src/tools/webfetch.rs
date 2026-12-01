//! `WebFetch` —— 抓取网页并转成可读文本。

use std::time::Duration;

use regex::Regex;
use serde_json::{json, Value};

use crate::tools::{
    optional_str, required_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput,
};

/// 返回文本上限。
const MAX_CHARS: usize = 30_000;
/// 网络请求超时。
const TIMEOUT_SECS: u64 = 30;

pub struct WebFetchTool;

impl Tool for WebFetchTool {
    fn name(&self) -> &'static str {
        "WebFetch"
    }

    fn description(&self) -> &'static str {
        "抓取一个 http(s) 网页或接口，返回去掉脚本/样式后的纯文本（HTML 会被转成文本，JSON 原样返回）。适合查文档、读公告、核对 CVE 信息、获取目标站点指纹。仅支持 GET，超时 30 秒，返回最多 30000 字符。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "完整 URL，必须以 http:// 或 https:// 开头"
                },
                "format": {
                    "type": "string",
                    "enum": ["text", "raw"],
                    "description": "text（默认，HTML 转纯文本）或 raw（原样返回）"
                }
            },
            "required": ["url"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Network
    }

    fn summary(&self, input: &Value) -> String {
        format!(
            "WebFetch({})",
            input
                .get("url")
                .and_then(|value| value.as_str())
                .unwrap_or("?")
        )
    }

    fn detail(&self, input: &Value) -> Option<String> {
        input
            .get("url")
            .and_then(|value| value.as_str())
            .map(str::to_string)
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let url = required_str(input, "url")?;
        let url = url.trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(ToolError::InvalidInput(
                "url 必须以 http:// 或 https:// 开头".into(),
            ));
        }
        let raw = optional_str(input, "format")
            .map(|format| format == "raw")
            .unwrap_or(false);

        ctx.check_cancel()?;
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(TIMEOUT_SECS))
            .user_agent(format!(
                "Nezha/{} (+https://github.com/ctkqiang/nezha_cyber)",
                crate::VERSION
            ))
            .build()
            .map_err(|error| ToolError::Failed(format!("创建 HTTP 客户端失败：{error}")))?;

        let response = client
            .get(&url)
            .send()
            .map_err(|error| ToolError::Failed(format!("请求失败：{error}")))?;

        let status = response.status();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("unknown")
            .to_string();
        let body = response
            .text()
            .map_err(|error| ToolError::Failed(format!("读取响应失败：{error}")))?;

        let body = if raw || !content_type.to_ascii_lowercase().contains("html") {
            body
        } else {
            html_to_text(&body)
        };
        let body = crate::tools::truncate_middle(&body, MAX_CHARS);

        let content = format!(
            "网址：{url}\n状态：{}\n内容类型：{content_type}\n\n{body}",
            status.as_u16()
        );
        Ok(ToolOutput {
            content,
            is_error: !status.is_success(),
            display: None,
        })
    }
}

/// HTML 转纯文本：去脚本/样式/注释，块级标签换行，解码常见实体。
pub fn html_to_text(html: &str) -> String {
    let script = Regex::new(r"(?is)<script[^>]*>.*?</script>").unwrap();
    let style = Regex::new(r"(?is)<style[^>]*>.*?</style>").unwrap();
    let comments = Regex::new(r"(?is)<!--.*?-->").unwrap();
    let blocks = Regex::new(
        r"(?is)</(p|div|section|article|li|tr|td|th|h[1-6]|pre|blockquote)>|<br\s*/?>|<hr\s*/?>",
    )
    .unwrap();
    let tags = Regex::new(r"(?is)<[^>]+>").unwrap();

    let text = comments.replace_all(html, " ");
    let text = script.replace_all(&text, " ");
    let text = style.replace_all(&text, " ");
    let text = blocks.replace_all(&text, "\n");
    let text = tags.replace_all(&text, " ");
    let text = decode_entities(&text);

    // 整理缩进与空行。
    let mut out_lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let cleaned = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.is_empty() {
            if out_lines
                .last()
                .map(|last| !last.is_empty())
                .unwrap_or(true)
            {
                out_lines.push(String::new());
            }
        } else {
            out_lines.push(cleaned);
        }
    }
    while out_lines
        .first()
        .map(|line| line.is_empty())
        .unwrap_or(false)
    {
        out_lines.remove(0);
    }
    while out_lines
        .last()
        .map(|line| line.is_empty())
        .unwrap_or(false)
    {
        out_lines.pop();
    }
    out_lines.join("\n")
}

fn decode_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_and_styles() {
        let html = "<html><head><style>.a{color:red}</style></head><body><script>alert(1)</script><p>Hello</p></body></html>";
        let text = html_to_text(html);
        assert!(!text.contains("alert"));
        assert!(!text.contains("color:red"));
        assert!(text.contains("Hello"));
    }

    #[test]
    fn block_tags_become_newlines() {
        let text = html_to_text("<div>one</div><div>two</div><p>three</p>");
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            vec!["one", "two", "three"]
        );
    }

    #[test]
    fn entities_are_decoded() {
        assert_eq!(html_to_text("<p>a &amp; b &lt;c&gt;</p>"), "a & b <c>");
    }

    #[test]
    fn comments_are_removed() {
        assert_eq!(html_to_text("<p>a</p><!-- secret --><p>b</p>"), "a\nb");
    }

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(html_to_text("just words"), "just words");
    }

    #[test]
    fn rejects_non_http_url() {
        let ctx = ToolContext::new("/tmp", "s");
        let error = WebFetchTool
            .execute(&json!({"url": "file:///etc/passwd"}), &ctx)
            .unwrap_err();
        assert!(matches!(error, ToolError::InvalidInput(_)));
    }

    #[test]
    fn summary_includes_url() {
        assert_eq!(
            WebFetchTool.summary(&json!({"url": "https://example.com"})),
            "WebFetch(https://example.com)"
        );
    }

    #[test]
    fn blank_lines_are_collapsed() {
        let text = html_to_text("<p>a</p><p></p><p></p><p>b</p>");
        assert_eq!(text, "a\n\nb");
    }
}
