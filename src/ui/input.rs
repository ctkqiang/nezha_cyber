//! 输入框编辑 —— 光标移动、按词跳转、多行编辑与宽字符安全换行。
//!
//! 光标是**字节索引**，所有操作都保证落在 UTF-8 字符边界上。

use unicode_width::UnicodeWidthChar;

/// 插入一个字符。
pub fn insert_char(buffer: &mut String, cursor: &mut usize, ch: char) {
    if *cursor > buffer.len() {
        *cursor = buffer.len();
    }
    buffer.insert(*cursor, ch);
    *cursor += ch.len_utf8();
}

/// 在光标处插入一段文本（含换行）。
pub fn insert_str(buffer: &mut String, cursor: &mut usize, text: &str) {
    if *cursor > buffer.len() {
        *cursor = buffer.len();
    }
    buffer.insert_str(*cursor, text);
    *cursor += text.len();
}

/// 插入换行。
pub fn insert_newline(buffer: &mut String, cursor: &mut usize) {
    insert_char(buffer, cursor, '\n');
}

/// 删除光标前一个字符。
pub fn backspace(buffer: &mut String, cursor: &mut usize) {
    if *cursor == 0 || *cursor > buffer.len() {
        return;
    }
    let previous = prev_char_boundary(buffer, *cursor);
    buffer.replace_range(previous..*cursor, "");
    *cursor = previous;
}

/// 删除光标后一个字符。
pub fn delete_forward(buffer: &mut String, cursor: &mut usize) {
    if *cursor >= buffer.len() {
        return;
    }
    let next = next_char_boundary(buffer, *cursor);
    buffer.replace_range(*cursor..next, "");
}

/// 删除光标前一个词。
pub fn delete_word_backward(buffer: &mut String, cursor: &mut usize) {
    if *cursor == 0 || *cursor > buffer.len() {
        return;
    }
    let start = prev_word_boundary(buffer, *cursor);
    buffer.replace_range(start..*cursor, "");
    *cursor = start;
}

/// 光标左移一个字符。
pub fn move_left(buffer: &str, cursor: &mut usize) {
    if *cursor > 0 {
        *cursor = prev_char_boundary(buffer, *cursor);
    }
}

/// 光标右移一个字符。
pub fn move_right(buffer: &str, cursor: &mut usize) {
    if *cursor < buffer.len() {
        *cursor = next_char_boundary(buffer, *cursor);
    }
}

/// 光标左移一个词。
pub fn move_word_left(buffer: &str, cursor: &mut usize) {
    if *cursor > 0 {
        *cursor = prev_word_boundary(buffer, *cursor);
    }
}

/// 光标右移一个词。
pub fn move_word_right(buffer: &str, cursor: &mut usize) {
    if *cursor < buffer.len() {
        *cursor = next_word_boundary(buffer, *cursor);
    }
}

/// 移动到当前行行首（Ctrl+A）。
pub fn line_start(buffer: &str, cursor: &mut usize) {
    let prefix = &buffer[..(*cursor).min(buffer.len())];
    *cursor = prefix.rfind('\n').map(|index| index + 1).unwrap_or(0);
}

/// 移动到当前行行尾（Ctrl+E）。
pub fn line_end(buffer: &str, cursor: &mut usize) {
    let cursor_now = (*cursor).min(buffer.len());
    *cursor = buffer[cursor_now..]
        .find('\n')
        .map(|index| cursor_now + index)
        .unwrap_or(buffer.len());
}

/// 多行输入中上移一行（保持列位置尽量不变）。
pub fn move_up_line(buffer: &str, cursor: &mut usize) {
    let current = *cursor;
    let line_start = buffer[..current]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    if line_start == 0 {
        return;
    }
    let column = current - line_start;
    let previous_start = buffer[..line_start - 1]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let previous_end = line_start - 1;
    *cursor = clamp_column(buffer, previous_start, previous_end, column);
}

/// 多行输入中下移一行。
pub fn move_down_line(buffer: &str, cursor: &mut usize) {
    let current = *cursor;
    let Some(newline) = buffer[current..].find('\n') else {
        return;
    };
    let line_start = buffer[..current]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let column = current - line_start;
    let next_start = current + newline + 1;
    let next_end = buffer[next_start..]
        .find('\n')
        .map(|index| next_start + index)
        .unwrap_or(buffer.len());
    *cursor = clamp_column(buffer, next_start, next_end, column);
}

fn clamp_column(buffer: &str, start: usize, end: usize, column: usize) -> usize {
    let mut width = 0;
    for (offset, ch) in buffer[start..end].char_indices() {
        if width >= column {
            return start + offset;
        }
        width += ch.width().unwrap_or(0);
    }
    end
}

fn prev_char_boundary(buffer: &str, cursor: usize) -> usize {
    let mut index = cursor.saturating_sub(1);
    while index > 0 && !buffer.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn next_char_boundary(buffer: &str, cursor: usize) -> usize {
    let mut index = cursor + 1;
    while index < buffer.len() && !buffer.is_char_boundary(index) {
        index += 1;
    }
    index.min(buffer.len())
}

/// 前一个词的起点：跳过左侧空白，再跳过非空白。
fn prev_word_boundary(buffer: &str, cursor: usize) -> usize {
    let mut index = cursor;
    let mut chars = buffer[..index].char_indices().rev().peekable();
    while let Some((offset, ch)) = chars.peek().copied() {
        if ch.is_whitespace() {
            index = offset;
            chars.next();
        } else {
            break;
        }
    }
    while let Some((offset, ch)) = chars.peek().copied() {
        if ch.is_whitespace() {
            break;
        }
        index = offset;
        chars.next();
    }
    index
}

/// 下一个词的终点：先跳过空白，再跳过当前词（与 readline 的 forward-word 一致）。
fn next_word_boundary(buffer: &str, cursor: usize) -> usize {
    let mut index = cursor;
    for (offset, ch) in buffer[cursor..].char_indices() {
        if !ch.is_whitespace() {
            break;
        }
        index = cursor + offset + ch.len_utf8();
    }
    for (offset, ch) in buffer[index..].char_indices() {
        if ch.is_whitespace() {
            return index + offset;
        }
    }
    buffer.len()
}

/// 换行后的布局结果：显示行 + 光标所在行列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputLayout {
    /// 每行内容（不含提示符）。
    pub lines: Vec<String>,
    /// 光标所在行（0 起）。
    pub cursor_row: usize,
    /// 光标在该行的显示列（0 起，按终端宽度计算）。
    pub cursor_col: usize,
}

/// 按显示宽度换行，并计算光标位置。
///
/// `width` 是可用列数（调用方需扣掉提示符宽度）。
pub fn layout(buffer: &str, cursor: usize, width: usize) -> InputLayout {
    let width = width.max(1);
    let cursor = cursor.min(buffer.len());
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;
    let mut cursor_row = 0usize;
    let mut cursor_col = 0usize;
    let mut seen_cursor = false;

    for (offset, ch) in buffer.char_indices() {
        if !seen_cursor && offset == cursor {
            cursor_row = lines.len();
            cursor_col = current_width;
            seen_cursor = true;
        }
        if ch == '\n' {
            lines.push(std::mem::take(&mut current));
            current_width = 0;
            continue;
        }
        let char_width = ch.width().unwrap_or(0);
        if current_width + char_width > width && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            current_width = 0;
        }
        current.push(ch);
        current_width += char_width;
    }
    if !seen_cursor {
        cursor_row = lines.len();
        cursor_col = current_width;
    }
    lines.push(current);
    if lines.is_empty() {
        lines.push(String::new());
    }
    cursor_row = cursor_row.min(lines.len() - 1);
    InputLayout {
        lines,
        cursor_row,
        cursor_col,
    }
}

/// 输入框显示高度（不含边框）。
pub fn display_height(layout: &InputLayout, max_lines: usize) -> usize {
    layout.lines.len().clamp(1, max_lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str) -> (String, usize) {
        let cursor = text.len();
        (text.to_string(), cursor)
    }

    #[test]
    fn insert_char_advances_cursor() {
        let (mut buffer, mut cursor) = state("");
        insert_char(&mut buffer, &mut cursor, '你');
        assert_eq!(buffer, "你");
        assert_eq!(cursor, 3);
    }

    #[test]
    fn insert_str_handles_newlines() {
        let (mut buffer, mut cursor) = state("ab");
        insert_str(&mut buffer, &mut cursor, "1\n2");
        assert_eq!(buffer, "ab1\n2");
        assert_eq!(cursor, 5);
    }

    #[test]
    fn backspace_removes_wide_char() {
        let (mut buffer, mut cursor) = state("你a");
        backspace(&mut buffer, &mut cursor);
        assert_eq!(buffer, "你");
        assert_eq!(cursor, 3);
        backspace(&mut buffer, &mut cursor);
        assert_eq!(buffer, "");
        assert_eq!(cursor, 0);
        backspace(&mut buffer, &mut cursor);
        assert_eq!(cursor, 0);
    }

    #[test]
    fn delete_forward_removes_next_char() {
        let (mut buffer, mut cursor) = (String::from("abc"), 0usize);
        delete_forward(&mut buffer, &mut cursor);
        assert_eq!(buffer, "bc");
        assert_eq!(cursor, 0);
    }

    #[test]
    fn word_movement() {
        let (buffer, mut cursor) = state("hello world again");
        move_word_left(&buffer, &mut cursor);
        assert_eq!(&buffer[cursor..], "again");
        move_word_left(&buffer, &mut cursor);
        assert_eq!(&buffer[cursor..], "world again");
        move_word_right(&buffer, &mut cursor);
        assert_eq!(&buffer[cursor..], " again");
    }

    #[test]
    fn delete_word_backward_removes_word() {
        let (mut buffer, mut cursor) = state("scan example.com now");
        delete_word_backward(&mut buffer, &mut cursor);
        assert_eq!(buffer, "scan example.com ");
        delete_word_backward(&mut buffer, &mut cursor);
        assert_eq!(buffer, "scan ");
    }

    #[test]
    fn line_navigation() {
        let (buffer, mut cursor) = state("one\ntwo\nthree");
        line_start(&buffer, &mut cursor);
        assert_eq!(cursor, 8);
        line_end(&buffer, &mut cursor);
        assert_eq!(cursor, 13);
        cursor = 5;
        line_start(&buffer, &mut cursor);
        assert_eq!(cursor, 4);
    }

    #[test]
    fn move_up_and_down_preserve_column() {
        let (buffer, mut cursor) = (String::from("abcd\nef\nghij"), 8usize);
        move_up_line(&buffer, &mut cursor);
        assert_eq!(cursor, 5); // "ef" 行首
        move_up_line(&buffer, &mut cursor);
        assert_eq!(cursor, 0); // 首行行首
        move_down_line(&buffer, &mut cursor);
        assert_eq!(cursor, 5); // 回到 "ef" 行首
    }

    #[test]
    fn move_up_on_first_line_is_noop() {
        let (buffer, mut cursor) = state("abc");
        move_up_line(&buffer, &mut cursor);
        assert_eq!(cursor, 3);
    }

    #[test]
    fn layout_single_line() {
        let layout = layout("hello", 5, 80);
        assert_eq!(layout.lines, vec!["hello"]);
        assert_eq!(layout.cursor_row, 0);
        assert_eq!(layout.cursor_col, 5);
    }

    #[test]
    fn layout_wraps_and_tracks_cursor() {
        let layout = layout("abcdef", 4, 4);
        assert_eq!(layout.lines, vec!["abcd", "ef"]);
        // 光标停在第一行末尾（换行边界处）
        assert_eq!(layout.cursor_row, 0);
        assert_eq!(layout.cursor_col, 4);
    }

    #[test]
    fn layout_handles_explicit_newlines() {
        let layout = layout("a\nb", 2, 80);
        assert_eq!(layout.lines, vec!["a", "b"]);
        assert_eq!(layout.cursor_row, 1);
        assert_eq!(layout.cursor_col, 0);
    }

    #[test]
    fn layout_empty_input() {
        let layout = layout("", 0, 20);
        assert_eq!(layout.lines, vec![""]);
        assert_eq!(layout.cursor_row, 0);
        assert_eq!(layout.cursor_col, 0);
    }

    #[test]
    fn layout_cjk_width() {
        let layout = layout("中文中文", 6, 4);
        assert_eq!(layout.lines, vec!["中文", "中文"]);
        assert_eq!(layout.cursor_row, 0);
        assert_eq!(layout.cursor_col, 4);
    }

    #[test]
    fn display_height_is_clamped() {
        let layout = layout("a\nb\nc", 0, 80);
        assert_eq!(display_height(&layout, 2), 2);
        assert_eq!(display_height(&layout, 10), 3);
    }
}
