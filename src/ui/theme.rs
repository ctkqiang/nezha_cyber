//! 界面主题 —— 默认配色对齐 Claude Code（暖橙强调色 + 终端底色）。

use ratatui::style::Color;

/// 一套界面配色。
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    /// 背景（`Reset` 表示沿用终端底色）。
    pub bg: Color,
    pub fg: Color,
    /// 次要信息（路径、参数）。
    pub dim: Color,
    /// 更弱的信息（提示、分隔线）。
    pub faint: Color,
    /// 强调色（`⏺`、标题、当前选项）。
    pub accent: Color,
    /// 强调色的暗版。
    pub accent_dim: Color,
    /// 用户输入文本。
    pub user: Color,
    /// 工具名。
    pub tool: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub border: Color,
    /// 行内代码与代码块。
    pub code: Color,
    pub diff_add: Color,
    pub diff_del: Color,
    pub diff_hunk: Color,
    /// 弹窗选中项底色。
    pub selection_bg: Color,
}

impl Theme {
    /// 弹窗边框颜色。
    pub fn dialog_border(&self) -> Color {
        self.accent
    }
}

/// Claude 默认暗色主题。
pub const CLAUDE_DARK: Theme = Theme {
    name: "claude",
    bg: Color::Reset,
    fg: Color::Rgb(0xE6, 0xE6, 0xE6),
    dim: Color::Rgb(0xA8, 0xA8, 0xA8),
    faint: Color::Rgb(0x6E, 0x6E, 0x6E),
    accent: Color::Rgb(0xD9, 0x77, 0x57),
    accent_dim: Color::Rgb(0xA8, 0x5A, 0x42),
    user: Color::Rgb(0xF2, 0xF2, 0xF2),
    tool: Color::Rgb(0xD9, 0x77, 0x57),
    success: Color::Rgb(0x7F, 0xC8, 0x7F),
    warning: Color::Rgb(0xE5, 0xC0, 0x7B),
    error: Color::Rgb(0xE0, 0x6C, 0x75),
    border: Color::Rgb(0x58, 0x58, 0x58),
    code: Color::Rgb(0x98, 0xC3, 0x79),
    diff_add: Color::Rgb(0x7F, 0xC8, 0x7F),
    diff_del: Color::Rgb(0xE0, 0x6C, 0x75),
    diff_hunk: Color::Rgb(0x56, 0xB6, 0xC2),
    selection_bg: Color::Rgb(0x3A, 0x3A, 0x3A),
};

/// Claude 亮色主题。
pub const CLAUDE_LIGHT: Theme = Theme {
    name: "claude-light",
    bg: Color::Reset,
    fg: Color::Rgb(0x1F, 0x1F, 0x1F),
    dim: Color::Rgb(0x5C, 0x5C, 0x5C),
    faint: Color::Rgb(0x8A, 0x8A, 0x8A),
    accent: Color::Rgb(0xC1, 0x5F, 0x3C),
    accent_dim: Color::Rgb(0x9A, 0x4A, 0x2E),
    user: Color::Rgb(0x10, 0x10, 0x10),
    tool: Color::Rgb(0xC1, 0x5F, 0x3C),
    success: Color::Rgb(0x2E, 0x7D, 0x32),
    warning: Color::Rgb(0x8A, 0x6D, 0x00),
    error: Color::Rgb(0xB3, 0x26, 0x1E),
    border: Color::Rgb(0xB0, 0xB0, 0xB0),
    code: Color::Rgb(0x2E, 0x7D, 0x32),
    diff_add: Color::Rgb(0x2E, 0x7D, 0x32),
    diff_del: Color::Rgb(0xB3, 0x26, 0x1E),
    diff_hunk: Color::Rgb(0x00, 0x6D, 0x8F),
    selection_bg: Color::Rgb(0xE0, 0xE0, 0xE0),
};

/// 赛博暗色（原项目风格）。
pub const CYBER_DARK: Theme = Theme {
    name: "cyber",
    bg: Color::Reset,
    fg: Color::Rgb(0xDC, 0xDC, 0xE6),
    dim: Color::Rgb(0x8C, 0x8C, 0xA6),
    faint: Color::Rgb(0x5A, 0x5A, 0x70),
    accent: Color::Rgb(0x00, 0xD4, 0xFF),
    accent_dim: Color::Rgb(0x00, 0x96, 0xB4),
    user: Color::Rgb(0x9C, 0xD8, 0xF5),
    tool: Color::Rgb(0x00, 0xD4, 0xFF),
    success: Color::Rgb(0x50, 0xFF, 0x78),
    warning: Color::Rgb(0xFF, 0xC8, 0x3C),
    error: Color::Rgb(0xFF, 0x50, 0x50),
    border: Color::Rgb(0x3C, 0x3C, 0x50),
    code: Color::Rgb(0x7C, 0xE3, 0xB0),
    diff_add: Color::Rgb(0x50, 0xFF, 0x78),
    diff_del: Color::Rgb(0xFF, 0x50, 0x50),
    diff_hunk: Color::Rgb(0x00, 0xD4, 0xFF),
    selection_bg: Color::Rgb(0x1E, 0x1E, 0x2A),
};

/// Tokyo Night。
pub const TOKYO_NIGHT: Theme = Theme {
    name: "tokyo-night",
    bg: Color::Reset,
    fg: Color::Rgb(0xC0, 0xCA, 0xF5),
    dim: Color::Rgb(0x7A, 0x88, 0xB8),
    faint: Color::Rgb(0x56, 0x5F, 0x89),
    accent: Color::Rgb(0x7A, 0xA2, 0xF7),
    accent_dim: Color::Rgb(0x54, 0x7C, 0xC7),
    user: Color::Rgb(0xC0, 0xCA, 0xF5),
    tool: Color::Rgb(0x7A, 0xA2, 0xF7),
    success: Color::Rgb(0x9E, 0xCE, 0x6A),
    warning: Color::Rgb(0xE0, 0xAF, 0x68),
    error: Color::Rgb(0xF7, 0x76, 0x8E),
    border: Color::Rgb(0x41, 0x48, 0x68),
    code: Color::Rgb(0x9E, 0xCE, 0x6A),
    diff_add: Color::Rgb(0x9E, 0xCE, 0x6A),
    diff_del: Color::Rgb(0xF7, 0x76, 0x8E),
    diff_hunk: Color::Rgb(0x7D, 0xCF, 0xFF),
    selection_bg: Color::Rgb(0x29, 0x2E, 0x42),
};

/// Catppuccin Mocha。
pub const CATPPUCCIN: Theme = Theme {
    name: "catppuccin",
    bg: Color::Reset,
    fg: Color::Rgb(0xCD, 0xD6, 0xF4),
    dim: Color::Rgb(0x93, 0x99, 0xB2),
    faint: Color::Rgb(0x6C, 0x70, 0x86),
    accent: Color::Rgb(0xFA, 0xB3, 0x87),
    accent_dim: Color::Rgb(0xC8, 0x7F, 0x5A),
    user: Color::Rgb(0xCD, 0xD6, 0xF4),
    tool: Color::Rgb(0xF5, 0xA9, 0x7D),
    success: Color::Rgb(0xA6, 0xE3, 0xA1),
    warning: Color::Rgb(0xF9, 0xE2, 0xAF),
    error: Color::Rgb(0xF3, 0x8B, 0xA8),
    border: Color::Rgb(0x58, 0x5B, 0x70),
    code: Color::Rgb(0xA6, 0xE3, 0xA1),
    diff_add: Color::Rgb(0xA6, 0xE3, 0xA1),
    diff_del: Color::Rgb(0xF3, 0x8B, 0xA8),
    diff_hunk: Color::Rgb(0x89, 0xB4, 0xFA),
    selection_bg: Color::Rgb(0x31, 0x32, 0x44),
};

/// Gruvbox Dark。
pub const GRUVBOX: Theme = Theme {
    name: "gruvbox",
    bg: Color::Reset,
    fg: Color::Rgb(0xEB, 0xDB, 0xB2),
    dim: Color::Rgb(0xA8, 0x99, 0x84),
    faint: Color::Rgb(0x7C, 0x6F, 0x64),
    accent: Color::Rgb(0xFE, 0x80, 0x19),
    accent_dim: Color::Rgb(0xC7, 0x64, 0x14),
    user: Color::Rgb(0xEB, 0xDB, 0xB2),
    tool: Color::Rgb(0xFA, 0xBD, 0x2F),
    success: Color::Rgb(0xB8, 0xBB, 0x26),
    warning: Color::Rgb(0xFA, 0xBD, 0x2F),
    error: Color::Rgb(0xFB, 0x49, 0x34),
    border: Color::Rgb(0x50, 0x49, 0x45),
    code: Color::Rgb(0xB8, 0xBB, 0x26),
    diff_add: Color::Rgb(0xB8, 0xBB, 0x26),
    diff_del: Color::Rgb(0xFB, 0x49, 0x34),
    diff_hunk: Color::Rgb(0x83, 0xA5, 0x98),
    selection_bg: Color::Rgb(0x3C, 0x38, 0x36),
};

/// Nord。
pub const NORD: Theme = Theme {
    name: "nord",
    bg: Color::Reset,
    fg: Color::Rgb(0xD8, 0xDE, 0xE9),
    dim: Color::Rgb(0x9A, 0xA4, 0xB8),
    faint: Color::Rgb(0x6C, 0x76, 0x8A),
    accent: Color::Rgb(0x88, 0xC0, 0xD0),
    accent_dim: Color::Rgb(0x5E, 0x8C, 0xA0),
    user: Color::Rgb(0xE5, 0xE9, 0xF0),
    tool: Color::Rgb(0x88, 0xC0, 0xD0),
    success: Color::Rgb(0xA3, 0xBE, 0x8C),
    warning: Color::Rgb(0xEB, 0xCB, 0x8B),
    error: Color::Rgb(0xBF, 0x61, 0x6A),
    border: Color::Rgb(0x4C, 0x56, 0x6A),
    code: Color::Rgb(0xA3, 0xBE, 0x8C),
    diff_add: Color::Rgb(0xA3, 0xBE, 0x8C),
    diff_del: Color::Rgb(0xBF, 0x61, 0x6A),
    diff_hunk: Color::Rgb(0x81, 0xA1, 0xC1),
    selection_bg: Color::Rgb(0x3B, 0x42, 0x52),
};

/// Dracula。
pub const DRACULA: Theme = Theme {
    name: "dracula",
    bg: Color::Reset,
    fg: Color::Rgb(0xF8, 0xF8, 0xF2),
    dim: Color::Rgb(0xB8, 0xB8, 0xC8),
    faint: Color::Rgb(0x7A, 0x7A, 0x90),
    accent: Color::Rgb(0xBD, 0x93, 0xF9),
    accent_dim: Color::Rgb(0x8F, 0x6B, 0xC8),
    user: Color::Rgb(0xF8, 0xF8, 0xF2),
    tool: Color::Rgb(0xBD, 0x93, 0xF9),
    success: Color::Rgb(0x50, 0xFA, 0x7B),
    warning: Color::Rgb(0xF1, 0xFA, 0x8C),
    error: Color::Rgb(0xFF, 0x55, 0x55),
    border: Color::Rgb(0x44, 0x47, 0x5A),
    code: Color::Rgb(0x50, 0xFA, 0x7B),
    diff_add: Color::Rgb(0x50, 0xFA, 0x7B),
    diff_del: Color::Rgb(0xFF, 0x55, 0x55),
    diff_hunk: Color::Rgb(0x8B, 0xE9, 0xFD),
    selection_bg: Color::Rgb(0x33, 0x35, 0x48),
};

/// 全部主题名（`/theme` 使用）。
pub const THEME_NAMES: &[&str] = &[
    "claude",
    "claude-light",
    "cyber",
    "tokyo-night",
    "catppuccin",
    "gruvbox",
    "nord",
    "dracula",
];

/// 按名字取主题，未知名字回退到 `claude`。
pub fn get(name: &str) -> Theme {
    match name.trim().to_ascii_lowercase().as_str() {
        "claude" | "default" => CLAUDE_DARK,
        "claude-light" | "light" => CLAUDE_LIGHT,
        "cyber" | "cyber-dark" => CYBER_DARK,
        "tokyo-night" | "tokyo" => TOKYO_NIGHT,
        "catppuccin" | "mocha" => CATPPUCCIN,
        "gruvbox" => GRUVBOX,
        "nord" => NORD,
        "dracula" => DRACULA,
        _ => CLAUDE_DARK,
    }
}

/// 默认主题。
pub fn default_theme() -> Theme {
    CLAUDE_DARK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_theme_is_claude() {
        assert_eq!(default_theme().name, "claude");
    }

    #[test]
    fn every_theme_name_resolves() {
        for name in THEME_NAMES {
            assert_eq!(get(name).name, *name, "theme {name} is broken");
        }
    }

    #[test]
    fn unknown_theme_falls_back() {
        assert_eq!(get("nope").name, "claude");
        assert_eq!(get("CLAUDE").name, "claude");
        assert_eq!(get("light").name, "claude-light");
    }

    #[test]
    fn accent_is_warm_orange_by_default() {
        let theme = get("claude");
        assert_eq!(theme.accent, Color::Rgb(0xD9, 0x77, 0x57));
    }

    #[test]
    fn theme_names_are_unique() {
        let mut names: Vec<&str> = THEME_NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), THEME_NAMES.len());
    }

    #[test]
    fn light_theme_uses_dark_text() {
        let theme = get("claude-light");
        assert_ne!(theme.fg, CLAUDE_DARK.fg);
        assert_eq!(theme.dialog_border(), theme.accent);
    }
}
