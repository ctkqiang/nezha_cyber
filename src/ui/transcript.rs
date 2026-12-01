//! 转录渲染 —— 把会话消息变成 Claude Code 风格的 `⏺` / `⎿` 行。
//!
//! 结构示例：
//!
//! ```text
//! ✻ 欢迎使用哪吒！
//!   /help 查看帮助，/status 查看当前配置
//!
//! > 扫描一下这个仓库的攻击面
//! ⏺ 我先看看项目结构。
//! ⏺ Glob(**/*.rs)
//!   ⎿  src/main.rs
//!      src/lib.rs
//! ```
//!
//! 工具结果最多展示 12 行，超出部分折叠成提示，避免长输出淹没对话。

use std::collections::HashMap;
use std::path::Path;

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::api::types::{Message, Role};
use crate::session::Session;
use crate::text;
use crate::tools::{ToolDisplay, ToolRegistry};
use crate::ui::theme::Theme;
use crate::ui::{diff as diff_render, markdown};

/// 工具结果最多展示的行数。
pub const MAX_TOOL_RESULT_LINES: usize = 12;

/// 转录渲染上下文。
pub struct RenderContext<'a> {
    pub session: &'a Session,
    pub registry: &'a ToolRegistry,
    pub theme: &'a Theme,
    /// 可用列数。
    pub width: usize,
    /// 正在流式输出的助手文本。
    pub streaming_text: &'a str,
    pub streaming_active: bool,
    /// 当前运行中的工具摘要。
    pub current_tool: Option<&'a str>,
    pub cwd: &'a Path,
}

/// 渲染整段转录。
pub fn build(ctx: &RenderContext) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    push_header(&mut lines, ctx);
    lines.push(Line::from(""));

    // 工具结果按 tool_call_id 索引，方便和 assistant 的 tool_calls 对齐。
    let mut results: HashMap<&str, &Message> = HashMap::new();
    for message in &ctx.session.messages {
        if message.role == Role::Tool {
            if let Some(id) = &message.tool_call_id {
                results.insert(id.as_str(), message);
            }
        }
    }

    for message in &ctx.session.messages {
        match message.role {
            Role::User => push_user(&mut lines, message, ctx),
            Role::Assistant => push_assistant(&mut lines, message, &results, ctx),
            Role::System => push_system(&mut lines, message, ctx.theme),
            Role::Tool => {} // 结果已随工具调用渲染
        }
    }

    if ctx.streaming_active && !ctx.streaming_text.is_empty() {
        push_streaming(&mut lines, ctx);
    }
    lines
}

fn push_header(lines: &mut Vec<Line<'static>>, ctx: &RenderContext) {
    let theme = ctx.theme;
    lines.push(Line::from(vec![
        Span::styled(
            "✻ ",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "欢迎使用哪吒！",
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        "  /help 查看帮助，/status 查看当前配置",
        Style::default().fg(theme.faint),
    )));
    lines.push(Line::from(Span::styled(
        format!(
            "  {} · {}",
            text::truncate_width(&display_cwd(ctx.cwd), ctx.width.saturating_sub(20)),
            ctx.session.model
        ),
        Style::default().fg(theme.faint),
    )));
    if ctx.session.messages.is_empty() {
        let tip = if ctx.width >= 70 {
            "  提示：@ 引用文件 · Shift+Tab 切换权限模式 · /init 生成 NEZHA.md"
        } else {
            "  提示：@ 引用文件 · /help 查看命令"
        };
        lines.push(Line::from(Span::styled(
            tip,
            Style::default().fg(theme.dim),
        )));
    }
}

fn push_user(lines: &mut Vec<Line<'static>>, message: &Message, ctx: &RenderContext) {
    let theme = ctx.theme;
    let width = ctx.width.saturating_sub(2).max(10);
    let content = message.content.trim_end();
    for (index, wrapped) in text::wrap_text(content, width, "").iter().enumerate() {
        let prefix = if index == 0 {
            Span::styled("> ", Style::default().fg(theme.accent))
        } else {
            Span::raw("  ")
        };
        let style = if index == 0 {
            Style::default().fg(theme.user).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.user)
        };
        lines.push(Line::from(vec![
            prefix,
            Span::styled(wrapped.clone(), style),
        ]));
    }
}

fn push_assistant(
    lines: &mut Vec<Line<'static>>,
    message: &Message,
    results: &HashMap<&str, &Message>,
    ctx: &RenderContext,
) {
    let theme = ctx.theme;
    let width = ctx.width.saturating_sub(2).max(10);

    let text = message.content.trim();
    if !text.is_empty() {
        let rendered = markdown::render(text, width, theme);
        push_indented(lines, &rendered, theme.accent, true);
    }

    if let Some(calls) = &message.tool_calls {
        for call in calls {
            let input: serde_json::Value =
                serde_json::from_str(&call.function.arguments).unwrap_or_default();
            let summary = ctx.registry.summary(&call.function.name, &input);
            let (tool_name, tool_args) = match summary.split_once('(') {
                Some((name, args)) => (name.to_string(), format!("({args}")),
                None => (summary.clone(), String::new()),
            };
            lines.push(Line::from(vec![
                Span::styled("⏺ ", Style::default().fg(theme.accent)),
                Span::styled(
                    tool_name,
                    Style::default().fg(theme.tool).add_modifier(Modifier::BOLD),
                ),
                Span::styled(tool_args, Style::default().fg(theme.dim)),
            ]));
            match results.get(call.id.as_str()) {
                Some(result) => push_tool_result(lines, call.id.as_str(), result, ctx),
                None => lines.push(Line::from(Span::styled(
                    "  ⎿  运行中…",
                    Style::default().fg(theme.faint),
                ))),
            }
        }
    }
}

/// 把 Markdown 行加上 `⏺` / 两空格缩进。
fn push_indented(
    lines: &mut Vec<Line<'static>>,
    rendered: &[Line<'static>],
    bullet_color: ratatui::style::Color,
    with_bullet: bool,
) {
    for (index, line) in rendered.iter().enumerate() {
        let mut spans: Vec<Span<'static>> = Vec::new();
        if with_bullet && index == 0 {
            spans.push(Span::styled("⏺ ", Style::default().fg(bullet_color)));
        } else {
            spans.push(Span::raw("  "));
        }
        spans.extend(line.spans.iter().cloned());
        lines.push(Line::from(spans));
    }
}

fn push_tool_result(
    lines: &mut Vec<Line<'static>>,
    call_id: &str,
    message: &Message,
    ctx: &RenderContext,
) {
    let theme = ctx.theme;
    let width = ctx.width.saturating_sub(6).max(10);
    let display = ctx.session.tool_meta.get(call_id);

    // 第一行：⎿ + 摘要
    let content_lines: Vec<&str> = message.content.lines().collect();
    let first = content_lines.first().copied().unwrap_or("(无输出)");
    let color = match display {
        Some(ToolDisplay::Error) => theme.error,
        _ => theme.dim,
    };
    lines.push(Line::from(vec![
        Span::styled("  ⎿  ", Style::default().fg(theme.faint)),
        Span::styled(
            text::truncate_width(first, width),
            Style::default().fg(color),
        ),
    ]));

    if let Some(ToolDisplay::Diff(diff)) = display {
        for line in diff_render::render(diff, width, theme) {
            let mut spans = vec![Span::raw("     ")];
            spans.extend(line.spans);
            lines.push(Line::from(spans));
        }
        return;
    }

    // 其余行缩进展示，最多 MAX_TOOL_RESULT_LINES 行
    let mut shown = 0usize;
    for raw in content_lines.iter().skip(1) {
        if shown >= MAX_TOOL_RESULT_LINES {
            break;
        }
        for wrapped in text::wrap_text(raw, width, "") {
            if shown >= MAX_TOOL_RESULT_LINES {
                break;
            }
            lines.push(Line::from(Span::styled(
                format!("     {wrapped}"),
                Style::default().fg(if content_lines.len() > 1 {
                    theme.dim
                } else {
                    color
                }),
            )));
            shown += 1;
        }
    }
    let total = content_lines.len().saturating_sub(1);
    if total > shown {
        lines.push(Line::from(Span::styled(
            format!("     … 还有 {} 行", total - shown),
            Style::default().fg(theme.faint),
        )));
    }
}

fn push_system(lines: &mut Vec<Line<'static>>, message: &Message, theme: &Theme) {
    let width = 200;
    for (index, raw) in message.content.lines().enumerate() {
        let wrapped = text::wrap_text(raw, width, "");
        for (inner, line) in wrapped.iter().enumerate() {
            let prefix = if index == 0 && inner == 0 {
                "  ⎿  "
            } else {
                "     "
            };
            lines.push(Line::from(Span::styled(
                format!("{prefix}{line}"),
                Style::default().fg(theme.faint),
            )));
        }
    }
}

fn push_streaming(lines: &mut Vec<Line<'static>>, ctx: &RenderContext) {
    let theme = ctx.theme;
    let width = ctx.width.saturating_sub(2).max(10);
    let rendered = markdown::render(ctx.streaming_text, width, theme);
    push_indented(lines, &rendered, theme.accent, true);
}

/// 把主目录缩写为 `~`。
fn display_cwd(cwd: &Path) -> String {
    if let Some(home) = crate::config::paths::user_home() {
        if let Ok(rest) = cwd.strip_prefix(&home) {
            let rest = rest.display().to_string();
            return if rest.is_empty() {
                "~".to_string()
            } else {
                format!("~/{rest}")
            };
        }
    }
    cwd.display().to_string()
}

/// 转录最后一行的文本（测试辅助）。
pub fn plain(lines: &[Line<'_>]) -> Vec<String> {
    lines.iter().map(markdown::line_text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{Message, ToolCall, ToolFunction};
    use crate::tools::ToolRegistry;
    use crate::ui::theme;

    fn session_with(messages: Vec<Message>) -> Session {
        let mut session = Session::new("/work", "deepseek-v4-pro", "general-purpose");
        session.messages = messages;
        session
    }

    fn render(session: &Session, streaming: &str, active: bool) -> Vec<String> {
        let theme = theme::get("claude");
        let registry = ToolRegistry::builtin();
        let lines = build(&RenderContext {
            session,
            registry: &registry,
            theme: &theme,
            width: 80,
            streaming_text: streaming,
            streaming_active: active,
            current_tool: None,
            cwd: Path::new("/work"),
        });
        plain(&lines)
    }

    fn tool_call(id: &str, name: &str, args: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            call_type: "function".into(),
            function: ToolFunction {
                name: name.into(),
                arguments: args.into(),
            },
        }
    }

    #[test]
    fn header_is_always_present() {
        let session = session_with(vec![]);
        let lines = render(&session, "", false);
        assert!(lines[0].contains("欢迎使用哪吒！"));
        assert!(lines.iter().any(|line| line.contains("/help 查看帮助")));
    }

    #[test]
    fn user_message_uses_prompt_prefix() {
        let session = session_with(vec![Message::user("你好")]);
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line == "> 你好"));
    }

    #[test]
    fn multi_line_user_message_is_indented() {
        let session = session_with(vec![Message::user("a\nb")]);
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line == "> a"));
        assert!(lines.iter().any(|line| line == "  b"));
    }

    #[test]
    fn assistant_message_uses_bullet() {
        let mut session = session_with(vec![]);
        session.messages.push(Message::assistant("结论：存在风险"));
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line == "⏺ 结论：存在风险"));
    }

    #[test]
    fn tool_call_shows_name_and_result() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![tool_call("c1", "Bash", r#"{"command":"echo hi"}"#)]);
        let mut session = session_with(vec![assistant]);
        session
            .messages
            .push(Message::tool("c1", "hi\nsecond line"));
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line.contains("⏺ Bash(echo hi)")));
        assert!(lines.iter().any(|line| line.contains("⎿  hi")));
        assert!(lines.iter().any(|line| line.contains("second line")));
    }

    #[test]
    fn pending_tool_call_shows_running() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![tool_call("c1", "Read", r#"{"file_path":"a.rs"}"#)]);
        let session = session_with(vec![assistant]);
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line.contains("运行中")));
    }

    #[test]
    fn diff_display_is_rendered() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![tool_call(
            "c1",
            "Edit",
            r#"{"file_path":"a.rs","old_string":"a","new_string":"b"}"#,
        )]);
        let mut session = session_with(vec![assistant]);
        session
            .messages
            .push(Message::tool("c1", "已修改 a.rs (+1 -1)"));
        session.tool_meta.insert(
            "c1".into(),
            ToolDisplay::Diff("--- a\n+++ b\n@@ -1 +1 @@\n-a\n+b\n".into()),
        );
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line.contains("⎿  已修改")));
        assert!(lines.iter().any(|line| line.contains("+b")));
        assert!(lines.iter().any(|line| line.contains("-a")));
    }

    #[test]
    fn error_tool_result_is_marked() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![tool_call("c1", "Read", r#"{"file_path":"missing"}"#)]);
        let mut session = session_with(vec![assistant]);
        session.messages.push(Message::tool("c1", "文件不存在"));
        session.tool_meta.insert("c1".into(), ToolDisplay::Error);
        let theme = theme::get("claude");
        let registry = ToolRegistry::builtin();
        let lines = build(&RenderContext {
            session: &session,
            registry: &registry,
            theme: &theme,
            width: 80,
            streaming_text: "",
            streaming_active: false,
            current_tool: None,
            cwd: Path::new("/work"),
        });
        let error_line = lines
            .iter()
            .find(|line| markdown::line_text(line).contains("⎿"))
            .unwrap();
        assert_eq!(error_line.spans[1].style.fg, Some(theme.error));
    }

    #[test]
    fn system_message_uses_result_prefix() {
        let session = session_with(vec![Message::system("模型已切换")]);
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line.contains("⎿  模型已切换")));
    }

    #[test]
    fn streaming_text_is_shown() {
        let session = session_with(vec![]);
        let lines = render(&session, "正在分析…", true);
        assert!(lines.iter().any(|line| line.contains("⏺ 正在分析")));
    }

    #[test]
    fn long_tool_output_is_folded() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![tool_call("c1", "Bash", r#"{"command":"seq 100"}"#)]);
        let mut session = session_with(vec![assistant]);
        let content: String = (1..=100).map(|n| format!("line{n}\n")).collect();
        session.messages.push(Message::tool("c1", content));
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line.contains("还有")));
    }

    #[test]
    fn markdown_in_assistant_is_rendered() {
        let mut session = session_with(vec![]);
        session
            .messages
            .push(Message::assistant("## 结论\n- 第一点\n- 第二点"));
        let lines = render(&session, "", false);
        assert!(lines.iter().any(|line| line == "⏺ 结论"));
        assert!(lines.iter().any(|line| line.contains("• 第一点")));
    }

    #[test]
    fn tool_result_is_not_rendered_twice() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![tool_call("c1", "LS", "{}")]);
        let mut session = session_with(vec![assistant]);
        session.messages.push(Message::tool("c1", "only-once"));
        let lines = render(&session, "", false);
        let count = lines
            .iter()
            .filter(|line| line.contains("only-once"))
            .count();
        assert_eq!(count, 1);
    }
}
