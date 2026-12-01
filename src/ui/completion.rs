//! 补全 —— 斜杠命令与 `@` 文件引用。

use std::path::Path;

use crate::commands::{self, SlashCommand};

/// 补全弹窗类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Command,
    File,
}

/// 一条候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: String,
}

/// 补全弹窗状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub kind: CompletionKind,
    pub items: Vec<CompletionItem>,
    pub selected: usize,
}

impl Completion {
    pub fn move_selection(&mut self, delta: isize) {
        if self.items.is_empty() {
            return;
        }
        let len = self.items.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
    }

    pub fn current(&self) -> Option<&CompletionItem> {
        self.items.get(self.selected)
    }
}

/// 文件补全最多返回多少条（命令补全返回全部，由渲染层按屏幕高度截断）。
pub const MAX_FILE_ITEMS: usize = 8;

/// `@` 查询片段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtQuery {
    /// `@` 所在的字节位置。
    pub start: usize,
    /// `@` 之后的查询串。
    pub query: String,
}

/// 检测当前光标处应该弹出什么补全。
pub fn detect(
    input: &str,
    cursor: usize,
    commands_list: &[SlashCommand],
    cwd: &Path,
) -> Option<Completion> {
    let cursor = cursor.min(input.len());
    let before = &input[..cursor];

    // 斜杠命令：只在第一个词内提示。
    if before.starts_with('/') && !before.contains(char::is_whitespace) {
        let query = before.trim_start_matches('/');
        // 完整输入隐藏命令时不弹菜单（Claude Code 的 hidden command 行为）。
        if commands::find(commands_list, query)
            .map(|command| command.hidden && query.eq_ignore_ascii_case(&command.name))
            .unwrap_or(false)
        {
            return None;
        }
        let items: Vec<CompletionItem> = commands::filter(commands_list, query)
            .into_iter()
            .map(|command| CompletionItem {
                // 补全只插入命令名，不插入 `[参数]` 占位符
                label: format!("/{}", command.name),
                detail: match command.argument_hint.as_deref() {
                    Some(hint) if !hint.trim().is_empty() => {
                        format!("{}  {hint}", command.description)
                    }
                    _ => command.description.clone(),
                },
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        return Some(Completion {
            kind: CompletionKind::Command,
            items,
            selected: 0,
        });
    }

    // 文件引用：@ 后面不能有空白。
    if let Some(query) = active_at_query(input, cursor) {
        let files = scan_files(cwd, &query.query, 200);
        if files.is_empty() {
            return None;
        }
        let items: Vec<CompletionItem> = files
            .into_iter()
            .take(MAX_FILE_ITEMS)
            .map(|path| CompletionItem {
                label: path,
                detail: String::new(),
            })
            .collect();
        return Some(Completion {
            kind: CompletionKind::File,
            items,
            selected: 0,
        });
    }
    None
}

/// 找出光标前最近的 `@查询`。
pub fn active_at_query(input: &str, cursor: usize) -> Option<AtQuery> {
    let cursor = cursor.min(input.len());
    let before = &input[..cursor];
    let at = before.rfind('@')?;
    // 必须位于行首或空白之后，避免 email 之类误触发。
    if at > 0 {
        let previous = before[..at].chars().next_back()?;
        if !previous.is_whitespace() {
            return None;
        }
    }
    let query = &before[at + 1..];
    if query.contains(char::is_whitespace) {
        return None;
    }
    Some(AtQuery {
        start: at,
        query: query.to_string(),
    })
}

/// 把补全项写回输入框。
pub fn apply(input: &mut String, cursor: &mut usize, completion: &Completion) {
    let Some(item) = completion.current().cloned() else {
        return;
    };
    match completion.kind {
        CompletionKind::Command => {
            *input = format!("{} ", item.label);
            *cursor = input.len();
        }
        CompletionKind::File => {
            if let Some(query) = active_at_query(input, *cursor) {
                let replacement = format!("@{} ", item.label);
                input.replace_range(query.start..*cursor, &replacement);
                *cursor = query.start + replacement.len();
            }
        }
    }
}

/// 扫描工作目录下的文件（用于 `@` 补全）。
pub fn scan_files(cwd: &Path, prefix: &str, limit: usize) -> Vec<String> {
    let mut files = Vec::new();
    let prefix = prefix.to_lowercase();
    collect(cwd, cwd, &mut files, &prefix, 0, limit);
    files.sort();
    files
}

fn collect(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
    prefix: &str,
    depth: usize,
    limit: usize,
) {
    if depth > 6 || out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        if is_dir {
            if matches!(
                name.as_str(),
                "node_modules" | "target" | "__pycache__" | "dist" | "build" | "vendor"
            ) {
                continue;
            }
            collect(root, &path, out, prefix, depth + 1, limit);
        } else {
            let relative = path
                .strip_prefix(root)
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| name.clone());
            if prefix.is_empty() || relative.to_lowercase().starts_with(prefix) {
                out.push(relative);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands;

    fn temp_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nezha-completion-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        std::fs::write(dir.join("README.md"), "").unwrap();
        dir
    }

    #[test]
    fn slash_triggers_command_completion() {
        let commands = commands::builtin();
        let cwd = temp_dir();
        let completion = detect("/co", 3, &commands, &cwd).unwrap();
        assert_eq!(completion.kind, CompletionKind::Command);
        assert!(completion
            .items
            .iter()
            .any(|item| item.label.starts_with("/compact")));
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn fully_typed_hidden_command_suppresses_menu() {
        let commands = commands::builtin();
        let cwd = temp_dir();
        assert!(detect("/mode", 5, &commands, &cwd).is_none());
        // 只输入一半时仍可能匹配到可见的 /model
        assert!(detect("/mo", 3, &commands, &cwd).is_some());
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn slash_with_space_does_not_complete() {
        let commands = commands::builtin();
        let cwd = temp_dir();
        assert!(detect("/model deep", 11, &commands, &cwd).is_none());
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn command_completion_never_contains_placeholder() {
        let commands = commands::builtin();
        let cwd = temp_dir();
        for query in ["/model", "/mode", "/theme", "/resume"] {
            if let Some(completion) = detect(query, query.len(), &commands, &cwd) {
                for item in &completion.items {
                    assert!(
                        !item.label.contains('[') && !item.label.contains('<'),
                        "label contains placeholder: {}",
                        item.label
                    );
                }
            }
        }
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn applying_model_completion_leaves_room_for_custom_value() {
        let commands = commands::builtin();
        let cwd = temp_dir();
        let mut input = String::from("/mo");
        let mut cursor = input.len();
        let completion = detect(&input, cursor, &commands, &cwd).unwrap();
        apply(&mut input, &mut cursor, &completion);
        assert_eq!(input, "/model ");
        assert!(!input.contains('['));
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn at_triggers_file_completion() {
        let commands = commands::builtin();
        let cwd = temp_dir();
        let input = "看看 @src";
        let completion = detect(input, input.len(), &commands, &cwd).unwrap();
        assert_eq!(completion.kind, CompletionKind::File);
        assert!(completion
            .items
            .iter()
            .any(|item| item.label == "src/main.rs"));
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn at_inside_word_is_ignored() {
        assert!(active_at_query("mail user@example.com", 22).is_none());
        assert!(active_at_query("@src", 4).is_some());
        // 路径中的 `/` 是合法查询字符
        assert!(active_at_query("@src/main", 9).is_some());
        // `@` 后的空白结束查询
        assert!(active_at_query("@src main", 9).is_none());
    }

    #[test]
    fn apply_command_replaces_whole_input() {
        let mut input = String::from("/co");
        let mut cursor = input.len();
        let completion = Completion {
            kind: CompletionKind::Command,
            items: vec![CompletionItem {
                label: "/compact".into(),
                detail: String::new(),
            }],
            selected: 0,
        };
        apply(&mut input, &mut cursor, &completion);
        assert_eq!(input, "/compact ");
        assert_eq!(cursor, 9);
    }

    #[test]
    fn apply_file_replaces_at_query() {
        let mut input = String::from("看 @src");
        let mut cursor = input.len();
        let completion = Completion {
            kind: CompletionKind::File,
            items: vec![CompletionItem {
                label: "src/main.rs".into(),
                detail: String::new(),
            }],
            selected: 0,
        };
        apply(&mut input, &mut cursor, &completion);
        assert_eq!(input, "看 @src/main.rs ");
        assert_eq!(cursor, input.len());
    }

    #[test]
    fn selection_wraps_around() {
        let mut completion = Completion {
            kind: CompletionKind::Command,
            items: vec![
                CompletionItem {
                    label: "a".into(),
                    detail: String::new(),
                },
                CompletionItem {
                    label: "b".into(),
                    detail: String::new(),
                },
            ],
            selected: 0,
        };
        completion.move_selection(-1);
        assert_eq!(completion.selected, 1);
        completion.move_selection(1);
        assert_eq!(completion.selected, 0);
    }

    #[test]
    fn scan_files_respects_prefix_and_limit() {
        let cwd = temp_dir();
        let files = scan_files(&cwd, "src", 10);
        assert_eq!(files, vec!["src/main.rs"]);
        let all = scan_files(&cwd, "", 1);
        assert_eq!(all.len(), 1);
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn scan_files_skips_target_and_hidden() {
        let cwd = temp_dir();
        std::fs::create_dir_all(cwd.join("target")).unwrap();
        std::fs::write(cwd.join("target/x.rs"), "").unwrap();
        std::fs::create_dir_all(cwd.join(".git")).unwrap();
        std::fs::write(cwd.join(".git/y"), "").unwrap();
        let files = scan_files(&cwd, "", 100);
        assert!(!files.iter().any(|file| file.starts_with("target")));
        assert!(!files.iter().any(|file| file.starts_with(".git")));
        let _ = std::fs::remove_dir_all(cwd);
    }
}
