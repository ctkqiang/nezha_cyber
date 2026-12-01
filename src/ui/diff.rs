//! Diff 渲染 —— 把统一 diff 着色后放进转录。

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::text;
use crate::ui::theme::Theme;

/// 渲染统一 diff，`width` 为可用列数（含缩进）。
pub fn render(diff: &str, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let width = width.max(10);
    let mut lines = Vec::new();
    for raw in diff.lines() {
        let style = if raw.starts_with("+++") || raw.starts_with("---") {
            Style::default().fg(theme.faint)
        } else if raw.starts_with("@@") {
            Style::default().fg(theme.diff_hunk)
        } else if raw.starts_with('+') {
            Style::default().fg(theme.diff_add)
        } else if raw.starts_with('-') {
            Style::default().fg(theme.diff_del)
        } else {
            Style::default().fg(theme.dim)
        };
        let text = text::truncate_width(raw, width);
        lines.push(Line::from(Span::styled(text, style)));
    }
    lines
}

/// diff 摘要（`+3 -1`）着色的行。
pub fn summary(diff: &str, theme: &Theme) -> Line<'static> {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    Line::from(vec![
        Span::styled(
            format!("+{added}"),
            Style::default()
                .fg(theme.diff_add)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("-{removed}"),
            Style::default()
                .fg(theme.diff_del)
                .add_modifier(Modifier::BOLD),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;

    fn theme() -> Theme {
        theme::get("claude")
    }

    #[test]
    fn added_and_removed_lines_are_colored() {
        let diff = "--- before\n+++ after\n@@ -1 +1 @@\n-old\n+new\n context\n";
        let lines = render(diff, 80, &theme());
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[3].spans[0].style.fg, Some(theme().diff_del));
        assert_eq!(lines[4].spans[0].style.fg, Some(theme().diff_add));
        assert_eq!(lines[5].spans[0].style.fg, Some(theme().dim));
    }

    #[test]
    fn hunk_header_is_colored() {
        let lines = render("@@ -1 +1 @@", 80, &theme());
        assert_eq!(lines[0].spans[0].style.fg, Some(theme().diff_hunk));
    }

    #[test]
    fn long_lines_are_truncated() {
        let diff = format!("+{}", "x".repeat(200));
        let lines = render(&diff, 30, &theme());
        assert!(text::display_width(&lines[0].spans[0].content) <= 30);
    }

    #[test]
    fn summary_counts_changes() {
        let diff = "--- a\n+++ b\n+a\n+b\n-c\n";
        let line = summary(diff, &theme());
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "+2 -1");
    }
}
