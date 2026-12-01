//! Markdown 渲染 —— 把模型输出的 Markdown 转成 ratatui 行。
//!
//! 支持：标题、无序/有序列表、引用、代码块、行内代码、粗体、斜体、
//! 删除线、链接与分隔线。渲染风格贴近 Claude Code：代码块用左侧竖线标记。

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::text;
use crate::ui::theme::Theme;

/// 渲染 Markdown 为终端行（不含外层缩进）。
pub fn render(content: &str, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let width = width.max(10);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut in_code = false;

    for raw in content.lines() {
        // ---- 代码块 ----
        if let Some(language) = raw.strip_prefix("```") {
            if in_code {
                in_code = false;
                continue;
            }
            in_code = true;
            let code_language = language.trim();
            if !code_language.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("  {code_language}"),
                    Style::default()
                        .fg(theme.faint)
                        .add_modifier(Modifier::ITALIC),
                )));
            }
            continue;
        }
        if in_code {
            for wrapped in text::wrap_text(raw, width.saturating_sub(2), "") {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(theme.border)),
                    Span::styled(wrapped, Style::default().fg(theme.code)),
                ]));
            }
            continue;
        }

        let trimmed = raw.trim_end();

        // ---- 标题 ----
        if let Some(rest) = trimmed.strip_prefix("# ") {
            lines.push(Line::from(Span::styled(
                rest.to_string(),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("### "))
        {
            lines.push(Line::from(Span::styled(
                rest.to_string(),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            )));
            continue;
        }

        // ---- 分隔线 ----
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            lines.push(Line::from(Span::styled(
                "─".repeat(width.min(40)),
                Style::default().fg(theme.faint),
            )));
            continue;
        }

        // ---- 引用 ----
        if let Some(rest) = trimmed
            .strip_prefix("> ")
            .or_else(|| trimmed.strip_prefix(">"))
        {
            for wrapped in text::wrap_text(rest.trim(), width.saturating_sub(2), "") {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(theme.accent_dim)),
                    Span::styled(
                        wrapped,
                        Style::default()
                            .fg(theme.dim)
                            .add_modifier(Modifier::ITALIC),
                    ),
                ]));
            }
            continue;
        }

        // ---- 无序列表 ----
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            for (index, wrapped) in text::wrap_text(rest, width.saturating_sub(2), "")
                .iter()
                .enumerate()
            {
                let bullet = if index == 0 { "• " } else { "  " };
                let mut spans = vec![Span::styled(bullet, Style::default().fg(theme.accent))];
                spans.extend(inline(wrapped, theme));
                lines.push(Line::from(spans));
            }
            continue;
        }

        // ---- 有序列表 ----
        if let Some((marker, rest)) = ordered_item(trimmed) {
            let prefix = format!("{marker} ");
            for (index, wrapped) in text::wrap_text(rest, width.saturating_sub(prefix.len()), "")
                .iter()
                .enumerate()
            {
                let lead = if index == 0 {
                    prefix.clone()
                } else {
                    " ".repeat(prefix.len())
                };
                let mut spans = vec![Span::styled(lead, Style::default().fg(theme.accent))];
                spans.extend(inline(wrapped, theme));
                lines.push(Line::from(spans));
            }
            continue;
        }

        // ---- 空行 ----
        if trimmed.trim().is_empty() {
            lines.push(Line::from(""));
            continue;
        }

        // ---- 普通段落 ----
        for wrapped in text::wrap_text(trimmed, width, "") {
            lines.push(Line::from(inline(&wrapped, theme)));
        }
    }

    lines
}

fn ordered_item(line: &str) -> Option<(String, &str)> {
    let digits: String = line.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let rest = &line[digits.len()..];
    let rest = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))?;
    Some((format!("{digits}."), rest))
}

/// 行内格式：`code`、**bold**、*italic*、~~strike~~、[text](url)。
pub fn inline(content: &str, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buffer = String::new();
    let chars: Vec<char> = content.chars().collect();
    let mut index = 0;

    let flush = |buffer: &mut String, spans: &mut Vec<Span<'static>>| {
        if !buffer.is_empty() {
            spans.push(Span::styled(
                std::mem::take(buffer),
                Style::default().fg(theme.fg),
            ));
        }
    };

    while index < chars.len() {
        let ch = chars[index];
        // 行内代码
        if ch == '`' {
            if let Some(end) = find_char(&chars, index + 1, '`') {
                flush(&mut buffer, &mut spans);
                let code: String = chars[index + 1..end].iter().collect();
                spans.push(Span::styled(code, Style::default().fg(theme.code)));
                index = end + 1;
                continue;
            }
        }
        // 粗体 / 斜体 / 删除线
        if ch == '*' || ch == '~' {
            let marker = if ch == '*' { "**" } else { "~~" };
            if let Some(rest) = slice_from(&chars, index) {
                if let Some(after_marker) = rest.strip_prefix(marker) {
                    if let Some(end) = after_marker
                        .find(marker)
                        .map(|offset| index + marker.len() + offset)
                    {
                        flush(&mut buffer, &mut spans);
                        let inner: String = chars[index + marker.len()..end].iter().collect();
                        let style = if ch == '*' {
                            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                                .fg(theme.dim)
                                .add_modifier(Modifier::CROSSED_OUT)
                        };
                        spans.push(Span::styled(inner, style));
                        index = end + marker.len();
                        continue;
                    }
                }
            }
            if ch == '*' && index + 1 < chars.len() && chars[index + 1] != '*' {
                if let Some(end) = find_char(&chars, index + 1, '*') {
                    flush(&mut buffer, &mut spans);
                    let inner: String = chars[index + 1..end].iter().collect();
                    spans.push(Span::styled(
                        inner,
                        Style::default().fg(theme.fg).add_modifier(Modifier::ITALIC),
                    ));
                    index = end + 1;
                    continue;
                }
            }
        }
        // 链接 [text](url)
        if ch == '[' {
            if let Some(close) = find_char(&chars, index + 1, ']') {
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(paren) = find_char(&chars, close + 2, ')') {
                        flush(&mut buffer, &mut spans);
                        let label: String = chars[index + 1..close].iter().collect();
                        let url: String = chars[close + 2..paren].iter().collect();
                        let label_text = label.clone();
                        spans.push(Span::styled(
                            label,
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::UNDERLINED),
                        ));
                        if url != label_text {
                            spans.push(Span::styled(
                                format!(" ({url})"),
                                Style::default().fg(theme.faint),
                            ));
                        }
                        index = paren + 1;
                        continue;
                    }
                }
            }
        }
        buffer.push(ch);
        index += 1;
    }
    flush(&mut buffer, &mut spans);
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), Style::default().fg(theme.fg)));
    }
    spans
}

fn find_char(chars: &[char], from: usize, target: char) -> Option<usize> {
    if from >= chars.len() {
        return None;
    }
    chars[from..]
        .iter()
        .position(|ch| *ch == target)
        .map(|offset| from + offset)
}

fn slice_from(chars: &[char], from: usize) -> Option<String> {
    if from >= chars.len() {
        return None;
    }
    Some(chars[from..].iter().collect())
}

/// 测试辅助：把一行拼成纯文本。
pub fn line_text(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

/// 未使用颜色的占位（保持 `Color` 导入有意义，便于后续扩展）。
#[allow(dead_code)]
fn _unused(_color: Color) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;

    fn theme() -> Theme {
        theme::get("claude")
    }

    fn texts(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(line_text).collect()
    }

    #[test]
    fn plain_text_passes_through() {
        let lines = render("hello world", 80, &theme());
        assert_eq!(texts(&lines), vec!["hello world"]);
    }

    #[test]
    fn headings_are_bold_and_unmarked() {
        let lines = render("# 标题\n## 小节", 80, &theme());
        assert_eq!(texts(&lines), vec!["标题", "小节"]);
        let first = &lines[0].spans[0];
        assert!(first.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn bullets_get_markers() {
        let lines = render("- 第一项\n- 第二项", 80, &theme());
        assert_eq!(texts(&lines), vec!["• 第一项", "• 第二项"]);
    }

    #[test]
    fn ordered_lists_keep_numbers() {
        let lines = render("1. one\n2. two", 80, &theme());
        assert_eq!(texts(&lines), vec!["1. one", "2. two"]);
    }

    #[test]
    fn code_blocks_use_vertical_bar() {
        let lines = render("```rust\nfn main() {}\n```", 80, &theme());
        assert_eq!(texts(&lines), vec!["  rust", "│ fn main() {}"]);
    }

    #[test]
    fn inline_code_is_styled() {
        let spans = inline("use `cargo test` now", &theme());
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, "use cargo test now");
        assert!(spans.iter().any(|span| span.style.fg == Some(theme().code)));
    }

    #[test]
    fn bold_and_italic_markers_are_removed() {
        let text: String = inline("**bold** and *italic*", &theme())
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "bold and italic");
    }

    #[test]
    fn links_render_label_and_url() {
        let text: String = inline("见 [文档](https://example.com)", &theme())
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "见 文档 (https://example.com)");
    }

    #[test]
    fn blockquotes_use_bar() {
        let lines = render("> 引用内容", 80, &theme());
        assert_eq!(texts(&lines), vec!["│ 引用内容"]);
    }

    #[test]
    fn horizontal_rule_renders() {
        let lines = render("---", 80, &theme());
        assert!(line_text(&lines[0]).starts_with('─'));
    }

    #[test]
    fn long_paragraph_wraps() {
        let lines = render(&"a".repeat(120), 40, &theme());
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(text::display_width(&line_text(line)) <= 40);
        }
    }

    #[test]
    fn cjk_wraps_by_display_width() {
        let lines = render(&"中文测试".repeat(10), 10, &theme());
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(text::display_width(&line_text(line)) <= 10);
        }
    }

    #[test]
    fn blank_lines_are_preserved() {
        let lines = render("a\n\nb", 80, &theme());
        assert_eq!(texts(&lines), vec!["a", "", "b"]);
    }

    #[test]
    fn unclosed_code_block_still_renders() {
        let lines = render("```\ncode", 80, &theme());
        assert_eq!(texts(&lines), vec!["│ code"]);
    }

    #[test]
    fn strike_through_is_removed() {
        let text: String = inline("~~old~~", &theme())
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "old");
    }

    #[test]
    fn empty_input_returns_no_lines() {
        assert!(render("", 80, &theme()).is_empty());
    }
}
