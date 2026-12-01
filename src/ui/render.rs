//! 终端渲染 —— Claude Code 风格的单栏布局。
//!
//! ```text
//! ✻ 欢迎使用哪吒！
//!   /help 查看帮助，/status 查看当前配置
//!   /Users/me/project · deepseek-v4-pro
//!
//! > 扫描一下 example.com
//! ⏺ 我先做被动侦察。
//! ⏺ Bash(nmap -sV example.com)
//!   ⎿  22/tcp open ssh
//!
//! ✻ 正在运行 Bash(nmap -sV example.com)…（4 秒 · Esc 中断）
//! ╭──────────────────────────────────────────────╮
//! │ > ▊                                          │
//! ╰──────────────────────────────────────────────╯
//!  ? 快捷键               ⏵⏵ 自动接受编辑 · deepseek-v4-pro · 1.2千 词元
//! ```

use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::text;
use crate::ui::app::{App, Dialog, StatusLevel};
use crate::ui::input::{self, InputLayout};
use crate::ui::transcript::{self, RenderContext};

/// 输入框最多展开的行数。
pub const MAX_INPUT_ROWS: u16 = 8;

/// 渲染整个界面。
pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let theme = app.theme.clone();

    if area.width < 24 || area.height < 8 {
        let paragraph = Paragraph::new("终端窗口过小，请放大后继续。")
            .style(Style::default().fg(theme.warning));
        frame.render_widget(paragraph, area);
        return;
    }

    let content_width = area.width.saturating_sub(2) as usize;
    let input_layout = app.input_rows(content_width.saturating_sub(3));
    let input_rows = input::display_height(&input_layout, MAX_INPUT_ROWS as usize) as u16;
    let input_height = input_rows + 2;

    let activity_rows = if app.status.is_active() || app.streaming.active {
        1
    } else {
        0
    };
    // 让 `/` 菜单尽量完整显示：按终端高度分配空间，至少保留 3 行转录区。
    let max_completion_rows = area
        .height
        .saturating_sub(3 + activity_rows + input_height + 1 + 3)
        .max(1);
    let completion_rows = app
        .completion
        .as_ref()
        .map(|completion| {
            let cap = match completion.kind {
                crate::ui::completion::CompletionKind::Command => max_completion_rows,
                crate::ui::completion::CompletionKind::File => max_completion_rows.min(12),
            };
            (completion.items.len() as u16).min(cap)
        })
        .unwrap_or(0);

    let chunks = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(activity_rows),
        Constraint::Length(completion_rows),
        Constraint::Length(input_height),
        Constraint::Length(1),
    ])
    .split(area);

    render_transcript(frame, app, chunks[0]);
    if activity_rows > 0 {
        render_activity(frame, app, chunks[1]);
    }
    if completion_rows > 0 {
        render_completion(frame, app, chunks[2]);
    }
    render_input(frame, app, chunks[3], &input_layout);
    render_footer(frame, app, chunks[4]);

    if let Some(dialog) = app.dialog.clone() {
        render_dialog(frame, app, &dialog, area);
    }
}

fn render_transcript(frame: &mut Frame, app: &mut App, area: Rect) {
    let height = area.height as usize;
    let width = area.width.saturating_sub(1) as usize;
    let max_scroll;
    {
        let session = app.session_lock();
        let context = RenderContext {
            session: &session,
            registry: &app.registry,
            theme: &app.theme,
            width,
            streaming_text: &app.streaming.text,
            streaming_active: app.streaming.active,
            current_tool: app.streaming.current_tool.as_deref(),
            cwd: app.cwd(),
        };
        let mut lines = transcript::build(&context);
        // 有对话时把内容贴到底部（贴近 Claude Code 的滚动观感）。
        let has_conversation = session.messages.iter().any(|message| {
            matches!(
                message.role,
                crate::api::types::Role::User | crate::api::types::Role::Assistant
            )
        });
        if has_conversation && lines.len() < height {
            let mut padding = vec![Line::from(""); height - lines.len()];
            padding.append(&mut lines);
            lines = padding;
        }
        max_scroll = lines.len().saturating_sub(height);
        let scroll = if app.auto_scroll {
            max_scroll
        } else {
            app.scroll.min(max_scroll)
        };
        let paragraph = Paragraph::new(lines).scroll((scroll as u16, 0));
        frame.render_widget(paragraph, area);
    }
    app.max_scroll = max_scroll;
    app.scroll = if app.auto_scroll {
        max_scroll
    } else {
        app.scroll.min(max_scroll)
    };
}

fn render_activity(frame: &mut Frame, app: &App, area: Rect) {
    let theme = &app.theme;
    let line = if app.status.is_active() {
        let color = match app.status.level {
            StatusLevel::Info => theme.dim,
            StatusLevel::Success => theme.success,
            StatusLevel::Warning => theme.warning,
            StatusLevel::Error => theme.error,
        };
        let glyph = match app.status.level {
            StatusLevel::Info => "·",
            StatusLevel::Success => "✓",
            StatusLevel::Warning => "!",
            StatusLevel::Error => "✗",
        };
        Line::from(vec![
            Span::styled(
                format!(" {glyph} "),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                text::truncate_width(&app.status.message, area.width.saturating_sub(4) as usize),
                Style::default().fg(color),
            ),
        ])
    } else if let Some(activity) = app.activity_text() {
        Line::from(vec![
            Span::styled(
                format!(" {} ", app.spinner_frame()),
                Style::default().fg(theme.accent),
            ),
            Span::styled(activity, Style::default().fg(theme.dim)),
        ])
    } else {
        Line::from("")
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn render_completion(frame: &mut Frame, app: &App, area: Rect) {
    let Some(completion) = &app.completion else {
        return;
    };
    let theme = &app.theme;
    let width = area.width.saturating_sub(2) as usize;
    let total = completion.items.len();
    let visible = (area.height as usize).max(1);
    // 列表放不下时底部留一行显示区间/总数，滚动时始终可见。
    let needs_hint = total > visible && visible > 1;
    let list_visible = if needs_hint { visible - 1 } else { visible };
    // 选中项超出可视区时滚动窗口，保证键盘选择始终可见。
    let offset = if completion.selected >= list_visible {
        completion.selected + 1 - list_visible
    } else {
        0
    };
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (index, item) in completion
        .items
        .iter()
        .enumerate()
        .skip(offset)
        .take(list_visible)
    {
        let selected = index == completion.selected;
        let prefix = if selected { "❯ " } else { "  " };
        let label = text::truncate_width(&item.label, width.saturating_sub(4));
        let detail_width = width.saturating_sub(text::display_width(&label) + 4);
        let mut spans = vec![
            Span::styled(prefix.to_string(), Style::default().fg(theme.accent)),
            Span::styled(
                label,
                Style::default()
                    .fg(if selected { theme.accent } else { theme.fg })
                    .add_modifier(if selected {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ];
        if !item.detail.is_empty() && detail_width > 6 {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                text::truncate_width(&item.detail, detail_width),
                Style::default().fg(theme.faint),
            ));
        }
        let mut line = Line::from(spans);
        if selected {
            line = line.style(Style::default().bg(theme.selection_bg));
        }
        lines.push(line);
    }
    if needs_hint {
        let end = (offset + list_visible).min(total);
        lines.push(Line::from(Span::styled(
            format!("  {}-{} / {}  ↑↓ 滚动", offset + 1, end, total),
            Style::default().fg(theme.faint),
        )));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_input(frame: &mut Frame, app: &App, area: Rect, layout: &InputLayout) {
    let theme = &app.theme;
    let block = Block::default()
        .borders(ratatui::widgets::Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if app.dialog.is_some() {
            theme.border
        } else {
            theme.accent_dim
        }));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let visible_rows = inner.height as usize;
    let cursor_row = layout.cursor_row;
    let offset = if cursor_row >= visible_rows {
        cursor_row + 1 - visible_rows
    } else {
        0
    };

    let mut lines: Vec<Line<'static>> = Vec::new();
    if app.input.buffer.is_empty() {
        lines.push(Line::from(vec![
            Span::styled(
                " > ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                text::truncate_width(app.placeholder(), inner.width.saturating_sub(4) as usize),
                Style::default().fg(theme.faint),
            ),
        ]));
    } else {
        for (index, content) in layout.lines.iter().enumerate().skip(offset) {
            let prefix = if index == 0 { " > " } else { "   " };
            lines.push(Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(content.clone(), Style::default().fg(theme.user)),
            ]));
        }
    }
    frame.render_widget(Paragraph::new(lines), inner);

    // 光标：把终端光标放到文本位置（弹窗打开时不显示）。
    if app.dialog.is_none() && !app.input.buffer.is_empty() {
        let row = cursor_row.saturating_sub(offset);
        let x = inner.x
            + 3
            + layout
                .cursor_col
                .min(inner.width.saturating_sub(4) as usize) as u16;
        let y = inner.y + (row.min(inner.height.saturating_sub(1) as usize)) as u16;
        frame.set_cursor_position(Position::new(x, y));
    } else if app.dialog.is_none() {
        frame.set_cursor_position(Position::new(inner.x + 3, inner.y));
    }
}

fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    let theme = &app.theme;
    let width = area.width.saturating_sub(2) as usize;
    let (model, tokens, cost) = {
        let session = app.session_lock();
        (
            session.model.clone(),
            session.usage.total_tokens,
            session.usage.cost(&crate::models::pricing(&session.model)),
        )
    };
    // 窄屏（手机 / Termux）逐级隐藏次要信息，避免右侧被截断。
    let badge = if width >= 95 {
        app.permissions.mode().badge()
    } else {
        ""
    };
    let mut rest = String::new();
    if width >= 30 {
        rest.push_str(&text::truncate_width(
            &model,
            width.saturating_sub(20).max(8),
        ));
    }
    if width >= 58 && tokens > 0 {
        rest.push_str(&format!(" · {} 词元", format_tokens(tokens)));
    }
    if width >= 78 && tokens > 0 && cost > 0.0 {
        rest.push_str(&format!(" · ¥{cost:.4}"));
    }

    let right = if badge.is_empty() {
        rest.clone()
    } else {
        format!("{badge} · {rest}")
    };

    let left = if width >= 36 {
        "? 查看快捷键"
    } else {
        "?"
    };
    let left_width = text::display_width(left);
    let right_width = text::display_width(&right);
    let pad = width.saturating_sub(left_width + right_width + 2);

    let mut spans = vec![
        Span::raw(" "),
        Span::styled(left, Style::default().fg(theme.faint)),
        Span::raw(" ".repeat(pad)),
    ];
    if !badge.is_empty() {
        spans.push(Span::styled(badge, Style::default().fg(theme.accent)));
        spans.push(Span::styled(" · ", Style::default().fg(theme.faint)));
        spans.push(Span::styled(rest, Style::default().fg(theme.dim)));
    } else {
        spans.push(Span::styled(rest, Style::default().fg(theme.dim)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

pub fn format_tokens(tokens: u64) -> String {
    if tokens >= 10_000 {
        format!("{:.1}万", tokens as f64 / 10_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}千", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

fn render_dialog(frame: &mut Frame, app: &App, dialog: &Dialog, area: Rect) {
    let theme = &app.theme;
    match dialog {
        Dialog::Permission { request, selected } => {
            let detail_lines: Vec<String> = request
                .detail
                .clone()
                .unwrap_or_default()
                .lines()
                .take(8)
                .map(|line| text::truncate_width(line, area.width.saturating_sub(8) as usize))
                .collect();
            let height = (8 + detail_lines.len() as u16).min(area.height.saturating_sub(2));
            let rect = centered(area, 76.min(area.width.saturating_sub(2)), height);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(ratatui::widgets::Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.accent))
                .title(Span::styled(
                    " 需要确认 ",
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let mut lines: Vec<Line<'static>> = vec![
                Line::from(vec![
                    Span::styled("⏺ ", Style::default().fg(theme.accent)),
                    Span::styled(
                        request.summary.clone(),
                        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(Span::styled(
                    request.reason.clone(),
                    Style::default().fg(theme.dim),
                )),
                Line::from(""),
            ];
            for line in &detail_lines {
                lines.push(Line::from(Span::styled(
                    format!("  {line}"),
                    Style::default().fg(theme.code),
                )));
            }
            if !detail_lines.is_empty() {
                lines.push(Line::from(""));
            }
            let options = [
                "1. 允许本次调用".to_string(),
                format!("2. 始终允许（记住 {}）", request.rule_hint),
                "3. 拒绝并换个方案（Esc）".to_string(),
            ];
            for (index, option) in options.iter().enumerate() {
                let is_selected = index == *selected;
                let prefix = if is_selected { "❯ " } else { "  " };
                lines.push(Line::from(vec![
                    Span::styled(prefix.to_string(), Style::default().fg(theme.accent)),
                    Span::styled(
                        option.clone(),
                        if is_selected {
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(theme.dim)
                        },
                    ),
                ]));
            }
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        }
        Dialog::Help { scroll } => {
            let rect = centered(
                area,
                84.min(area.width.saturating_sub(2)),
                area.height.saturating_sub(2),
            );
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(ratatui::widgets::Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.accent))
                .title(Span::styled(
                    " 哪吒帮助 ",
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let mut lines: Vec<Line<'static>> = Vec::new();
            lines.push(Line::from(Span::styled(
                "命令",
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            )));
            for command in app.commands.iter().filter(|command| !command.hidden) {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {}", command.usage()),
                        Style::default().fg(theme.accent),
                    ),
                    Span::raw("  "),
                    Span::styled(command.description.clone(), Style::default().fg(theme.dim)),
                    Span::styled(
                        format!("  [{}]", command.source.label()),
                        Style::default().fg(theme.faint),
                    ),
                ]));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "快捷键",
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            )));
            for (key, description) in KEYMAP {
                lines.push(Line::from(vec![
                    Span::styled(format!("  {key:<22}"), Style::default().fg(theme.accent)),
                    Span::styled(*description, Style::default().fg(theme.dim)),
                ]));
            }
            let start = (*scroll).min(lines.len().saturating_sub(1));
            let visible: Vec<Line<'static>> = lines
                .into_iter()
                .skip(start)
                .take(inner.height as usize)
                .collect();
            frame.render_widget(Paragraph::new(visible).wrap(Wrap { trim: false }), inner);
        }
        Dialog::Resume { sessions, selected } => {
            let visible_sessions = sessions.len().min(8);
            let height = (visible_sessions as u16 * 2 + 4).min(area.height.saturating_sub(2));
            let rect = centered(area, 88.min(area.width.saturating_sub(2)), height);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(ratatui::widgets::Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.accent))
                .title(Span::styled(
                    " 恢复会话 ",
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let offset = if *selected >= visible_sessions {
                selected + 1 - visible_sessions
            } else {
                0
            };
            let mut lines: Vec<Line<'static>> = Vec::new();
            for (index, summary) in sessions
                .iter()
                .enumerate()
                .skip(offset)
                .take(visible_sessions)
            {
                let is_selected = index == *selected;
                let prefix = if is_selected { "❯ " } else { "  " };
                lines.push(Line::from(vec![
                    Span::styled(prefix.to_string(), Style::default().fg(theme.accent)),
                    Span::styled(
                        format!(
                            "{}  {} 条  ",
                            summary.updated.format("%m-%d %H:%M"),
                            summary.messages
                        ),
                        Style::default().fg(theme.faint),
                    ),
                    Span::styled(
                        text::truncate_width(
                            &summary.title,
                            rect.width.saturating_sub(22) as usize,
                        ),
                        if is_selected {
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(theme.fg)
                        },
                    ),
                ]));
                lines.push(Line::from(Span::styled(
                    format!(
                        "     {}",
                        text::truncate_width(
                            &summary.preview,
                            rect.width.saturating_sub(8) as usize
                        )
                    ),
                    Style::default().fg(theme.dim),
                )));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "  ↑/↓ 选择 · Enter 恢复 · Esc 取消",
                Style::default().fg(theme.faint),
            )));
            frame.render_widget(Paragraph::new(lines), inner);
        }
        Dialog::Picker { kind, selected } => {
            let items = app.picker_items(*kind);
            let height = (items.len() as u16 + 4).min(area.height.saturating_sub(2));
            let rect = centered(area, 100.min(area.width.saturating_sub(2)), height);
            frame.render_widget(Clear, rect);
            let block = Block::default()
                .borders(ratatui::widgets::Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.accent))
                .title(Span::styled(
                    format!(" {} ", app.picker_title(*kind)),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = block.inner(rect);
            frame.render_widget(block, rect);

            let visible = inner.height.saturating_sub(2) as usize;
            let offset = if *selected >= visible {
                selected + 1 - visible
            } else {
                0
            };
            let mut lines: Vec<Line<'static>> = Vec::new();
            for (index, item) in items.iter().enumerate().skip(offset).take(visible.max(1)) {
                let is_selected = index == *selected;
                let prefix = if is_selected { "❯ " } else { "  " };
                let label_width = inner.width.saturating_sub(6) as usize;
                let label = text::truncate_width(&item.label, label_width);
                let detail_width = label_width.saturating_sub(text::display_width(&label));
                let mut spans = vec![
                    Span::styled(prefix.to_string(), Style::default().fg(theme.accent)),
                    Span::styled(
                        label,
                        if is_selected {
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(theme.fg)
                        },
                    ),
                ];
                if !item.detail.is_empty() && detail_width > 4 {
                    spans.push(Span::raw("  "));
                    spans.push(Span::styled(
                        text::truncate_width(&item.detail, detail_width.saturating_sub(2)),
                        Style::default().fg(theme.faint),
                    ));
                }
                lines.push(Line::from(spans));
            }
            if inner.height as usize > lines.len() + 1 {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "  ↑/↓ 选择 · Enter 确认 · Esc 取消",
                    Style::default().fg(theme.faint),
                )));
            }
            frame.render_widget(Paragraph::new(lines), inner);
        }
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    }
}

/// 帮助面板中的快捷键列表。
pub const KEYMAP: &[(&str, &str)] = &[
    ("Enter", "发送消息 / 执行命令"),
    ("Shift+Enter / Ctrl+J", "换行"),
    ("Tab", "补全 @文件 或 /命令"),
    ("↑ / ↓", "历史输入 / 滚动"),
    ("PgUp / PgDn", "翻页"),
    ("Shift+Tab", "切换权限模式"),
    ("Esc", "取消生成 / 关闭弹窗"),
    ("Ctrl+C", "取消生成 · 清空输入 · 退出"),
    ("Ctrl+L", "清空上下文"),
    ("?", "显示本帮助"),
    ("/", "斜杠命令"),
    ("@", "引用文件"),
    ("#", "追加到 NEZHA.md"),
    ("!", "直接执行 shell 命令"),
];

/// 离屏渲染：把 App 画到指定尺寸的缓冲区（示例、截图、测试共用）。
pub fn render_screen(app: &mut App, width: u16, height: u16) -> ratatui::buffer::Buffer {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal.draw(|frame| render(frame, app)).expect("draw");
    terminal.backend().buffer().clone()
}

/// 测试辅助：渲染到 TestBackend 并返回缓冲区文本。
pub fn render_to_string(app: &mut App, width: u16, height: u16) -> String {
    let buffer = render_screen(app, width, height);
    let mut out = String::new();
    for y in 0..buffer.area.height {
        let mut x = 0;
        while x < buffer.area.width {
            let symbol = buffer[(x, y)].symbol();
            out.push_str(symbol);
            // 宽字符（中文/emoji）占两列，跳过紧随其后的续行单元格。
            let width = unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            x += width;
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::app::AppOptions;
    use crate::ui::app::ResumeMode;
    use crate::ui::completion::{Completion, CompletionItem, CompletionKind};
    use crate::ui::theme;

    fn app() -> (crate::ui::app::App, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nezha-render-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = crate::config::paths::ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let config = crate::config::Config::load_from(paths);
        let mut app = crate::ui::app::App::new(config, ResumeMode::New, AppOptions::default());
        app.theme = theme::get("claude");
        // 去掉启动警告，方便断言
        app.session_lock().messages.clear();
        (app, dir)
    }

    #[test]
    fn renders_welcome_header_and_input() {
        let (mut app, dir) = app();
        let screen = render_to_string(&mut app, 100, 30);
        assert!(screen.contains("欢迎使用哪吒！"));
        assert!(screen.contains("/help 查看帮助"));
        assert!(screen.contains("? 查看快捷键"));
        assert!(screen.contains('>'));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renders_user_and_assistant_messages() {
        let (mut app, dir) = app();
        {
            let mut session = app.session_lock();
            session.push(crate::api::types::Message::user("扫描 example.com"));
            session.push(crate::api::types::Message::assistant(
                "好的，先做被动侦察。",
            ));
        }
        let screen = render_to_string(&mut app, 100, 30);
        assert!(screen.contains("扫描 example.com"));
        assert!(screen.contains("⏺ 好的"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renders_tool_call_and_result() {
        let (mut app, dir) = app();
        {
            let mut session = app.session_lock();
            let mut assistant = crate::api::types::Message::assistant("");
            assistant.tool_calls = Some(vec![crate::api::types::ToolCall {
                id: "c1".into(),
                call_type: "function".into(),
                function: crate::api::types::ToolFunction {
                    name: "Bash".into(),
                    arguments: r#"{"command":"echo hi"}"#.into(),
                },
            }]);
            session.push(assistant);
            session.push(crate::api::types::Message::tool("c1", "hi"));
        }
        let screen = render_to_string(&mut app, 110, 34);
        assert!(screen.contains("Bash(echo hi)"), "screen:\n{screen}");
        assert!(screen.contains("⎿"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renders_spinner_while_streaming() {
        let (mut app, dir) = app();
        app.status = crate::ui::app::Status::default();
        app.streaming.active = true;
        app.streaming.started = Some(std::time::Instant::now());
        let screen = render_to_string(&mut app, 100, 30);
        assert!(screen.contains("思考中"));
        assert!(screen.contains("Esc 中断"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renders_permission_dialog() {
        let (mut app, dir) = app();
        app.dialog = Some(Dialog::Permission {
            request: crate::query::PermissionRequest {
                call_id: "c1".into(),
                tool: "Bash".into(),
                summary: "Bash(nmap -sV x)".into(),
                detail: Some("nmap -sV x".into()),
                reason: "Bash 需要确认".into(),
                rule_hint: "Bash(nmap -sV:*)".into(),
            },
            selected: 0,
        });
        let screen = render_to_string(&mut app, 100, 34);
        assert!(screen.contains("需要确认"));
        assert!(screen.contains("允许本次调用"));
        assert!(screen.contains("Bash(nmap -sV:*)"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renders_completion_popup() {
        let (mut app, dir) = app();
        app.completion = Some(Completion {
            kind: CompletionKind::Command,
            items: vec![
                CompletionItem {
                    label: "/help".into(),
                    detail: "显示帮助".into(),
                },
                CompletionItem {
                    label: "/clear".into(),
                    detail: "清空上下文".into(),
                },
            ],
            selected: 0,
        });
        let screen = render_to_string(&mut app, 100, 30);
        assert!(screen.contains("/help"));
        assert!(screen.contains("显示帮助"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn slash_menu_shows_complete_command_list_on_tall_screen() {
        let (mut app, dir) = app();
        app.input.buffer = "/".into();
        app.input.cursor = 1;
        app.completion = crate::ui::completion::detect("/", 1, &app.commands, &dir);
        let screen = render_to_string(&mut app, 110, 50);
        assert!(screen.contains("/add-dir"), "{screen}");
        assert!(screen.contains("/todos"), "{screen}");
        assert!(
            screen.contains("/usage"),
            "完整列表应包含最后一条 /usage:\n{screen}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn slash_menu_scroll_hint_reports_total() {
        let (mut app, dir) = app();
        app.input.buffer = "/".into();
        app.input.cursor = 1;
        app.completion = crate::ui::completion::detect("/", 1, &app.commands, &dir);
        let screen = render_to_string(&mut app, 100, 40);
        let total = app
            .commands
            .iter()
            .filter(|command| !command.hidden)
            .count();
        assert!(
            screen.contains(&format!(" / {total}")),
            "should show total {total} and scroll hint:\n{screen}"
        );
        assert!(screen.contains("↑↓ 滚动"), "{screen}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn completion_popup_scrolls_to_selected_item() {
        let (mut app, dir) = app();
        let items: Vec<CompletionItem> = (0..40)
            .map(|index| CompletionItem {
                label: format!("/cmd{index:02}"),
                detail: "测试".into(),
            })
            .collect();
        app.completion = Some(Completion {
            kind: CompletionKind::Command,
            items,
            selected: 30,
        });
        let screen = render_to_string(&mut app, 100, 20);
        assert!(
            screen.contains("/cmd30"),
            "selected item should be visible:\n{screen}"
        );
        assert!(
            !screen.contains("/cmd00"),
            "window should scroll past the first item:\n{screen}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn footer_shows_mode_badge_for_accept_edits() {
        let (mut app, dir) = app();
        app.permissions
            .set_mode(crate::permissions::PermissionMode::AcceptEdits);
        let screen = render_to_string(&mut app, 120, 30);
        assert!(screen.contains("自动接受编辑"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn narrow_phone_layout_hides_secondary_footer_info() {
        let (mut app, dir) = app();
        {
            let mut session = app.session_lock();
            session.usage = crate::api::types::Usage {
                prompt_tokens: 1200,
                completion_tokens: 300,
                total_tokens: 1500,
            };
        }
        let screen = render_to_string(&mut app, 40, 22);
        assert!(screen.contains("哪吒"));
        assert!(screen.contains("?"));
        assert!(
            !screen.contains("词元"),
            "narrow footer should hide tokens:\n{screen}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn very_narrow_terminal_still_renders() {
        let (mut app, dir) = app();
        let screen = render_to_string(&mut app, 32, 16);
        assert!(screen.contains("哪吒") || screen.contains("?"));
        assert!(screen.contains('>'));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tiny_terminal_shows_hint() {
        let (mut app, dir) = app();
        let screen = render_to_string(&mut app, 20, 5);
        assert!(screen.contains("过小"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn long_input_grows_but_is_capped() {
        let (mut app, dir) = app();
        app.input.buffer = "line\n".repeat(20);
        app.input.cursor = app.input.buffer.len();
        let screen = render_to_string(&mut app, 80, 30);
        assert!(screen.contains("line"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn status_message_is_shown() {
        let (mut app, dir) = app();
        app.status.set(StatusLevel::Success, "完成 · 42 词元");
        let screen = render_to_string(&mut app, 100, 30);
        assert!(screen.contains("完成 · 42 词元"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
