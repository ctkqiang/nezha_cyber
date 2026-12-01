//! 统一 diff 生成 —— 用于 Edit/Write 工具的结果展示。

use similar::{ChangeTag, TextDiff};

/// 生成统一 diff；无变化时返回空字符串。
pub fn unified(old: &str, new: &str, context: usize) -> String {
    let diff = TextDiff::from_lines(old, new);
    if diff.ratio() == 1.0 && old == new {
        return String::new();
    }
    diff.unified_diff()
        .context_radius(context)
        .header("before", "after")
        .to_string()
}

/// 统计新增/删除行数。
pub fn stats(old: &str, new: &str) -> (usize, usize) {
    let diff = TextDiff::from_lines(old, new);
    let mut added = 0;
    let mut removed = 0;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

/// 生成 `+2 -1` 形式的摘要。
pub fn summary(old: &str, new: &str) -> String {
    let (added, removed) = stats(old, new);
    match (added, removed) {
        (0, 0) => "无变化".into(),
        (added, 0) => format!("+{added}"),
        (0, removed) => format!("-{removed}"),
        (added, removed) => format!("+{added} -{removed}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_contains_added_and_removed_lines() {
        let diff = unified("a\nb\n", "a\nc\n", 3);
        assert!(diff.contains("-b"));
        assert!(diff.contains("+c"));
    }

    #[test]
    fn identical_text_has_empty_diff() {
        assert_eq!(unified("same\n", "same\n", 3), "");
    }

    #[test]
    fn stats_counts_changes() {
        assert_eq!(stats("a\nb\n", "a\nc\nd\n"), (2, 1));
    }

    #[test]
    fn summary_formats() {
        assert_eq!(summary("a\n", "a\nb\n"), "+1");
        assert_eq!(summary("a\nb\n", "a\n"), "-1");
        assert_eq!(summary("a\nb\n", "c\nd\n"), "+2 -2");
        assert_eq!(summary("a\n", "a\n"), "无变化");
    }
}
