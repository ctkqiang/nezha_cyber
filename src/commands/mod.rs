//! 斜杠命令 —— 内置命令 + 自定义 Markdown 命令。
//!
//! 自定义命令放在 `.nezha/commands/*.md` 或 `~/.nezha/commands/*.md`：
//!
//! ```markdown
//! ---
//! description: 对目标做被动侦察
//! argument-hint: <domain>
//! allowed-tools: Bash, Read, WebFetch
//! ---
//!
//! 对 $ARGUMENTS 做被动侦察：
//! - 证书透明度
//! - DNS 记录
//! - 公开仓库泄露
//! ```
//!
//! 正文支持：
//! - `$ARGUMENTS` / `$1`..`$9` 参数替换
//! - `` !`command` `` 预执行 shell 命令并把输出插入
//! - `@path/to/file` 插入文件内容

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::paths::ConfigPaths;
use crate::frontmatter;
use crate::process;

/// 命令来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandSource {
    Builtin,
    User,
    Project,
}

impl CommandSource {
    pub fn label(self) -> &'static str {
        match self {
            CommandSource::Builtin => "内置",
            CommandSource::User => "用户",
            CommandSource::Project => "项目",
        }
    }
}

/// 一条斜杠命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashCommand {
    /// 不带 `/` 的命令名。
    pub name: String,
    pub description: String,
    pub argument_hint: Option<String>,
    /// 允许使用的工具（仅对自定义命令生效）。
    pub allowed_tools: Option<Vec<String>>,
    pub model: Option<String>,
    /// Markdown 正文（内置命令为空）。
    pub body: String,
    pub source: CommandSource,
    pub path: Option<PathBuf>,
    /// 隐藏命令：不出现在 `/` 菜单，但输入完整名称仍可执行。
    pub hidden: bool,
}

impl SlashCommand {
    /// 解析自定义命令 Markdown。
    pub fn from_markdown(
        text: &str,
        fallback_name: &str,
        source: CommandSource,
        path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let parsed = frontmatter::parse(text)?;
        let name = fallback_name.trim().trim_start_matches('/').to_string();
        if name.is_empty() {
            return Err("命令缺少文件名".into());
        }
        let description = parsed
            .string("description")
            .unwrap_or_else(|| first_line(&parsed.body));
        let body = parsed.body.trim().to_string();
        if body.is_empty() {
            return Err(format!("命令 {name} 的正文为空"));
        }
        Ok(Self {
            name,
            description,
            argument_hint: parsed.string("argument-hint"),
            allowed_tools: parsed.list("allowed-tools"),
            model: parsed.string("model"),
            body,
            source,
            path,
            hidden: false,
        })
    }

    /// 面板中展示的用法：`/recon <domain>`。
    pub fn usage(&self) -> String {
        match &self.argument_hint {
            Some(hint) if !hint.trim().is_empty() => format!("/{} {}", self.name, hint),
            _ => format!("/{}", self.name),
        }
    }

    /// 来源标签。
    pub fn slug(&self) -> String {
        format!("/{}", self.name)
    }

    pub fn is_builtin(&self) -> bool {
        self.source == CommandSource::Builtin
    }
}

fn first_line(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| crate::text::truncate_width(line, 80))
        .unwrap_or_else(|| "自定义命令".into())
}

/// Claude Code 兼容的命令别名（别名 → 正式命令名）。
pub const ALIASES: &[(&str, &str)] = &[
    ("?", "help"),
    ("new", "clear"),
    ("reset", "clear"),
    ("quit", "exit"),
    ("continue", "resume"),
    ("allowed-tools", "permissions"),
    ("code-review", "review"),
    ("cost", "usage"),
    ("stats", "usage"),
    ("checkup", "doctor"),
];

/// 把别名解析为正式命令名（不含前导 `/`，忽略大小写）。
pub fn canonical_name(name: &str) -> String {
    let requested = name.trim().trim_start_matches('/').to_lowercase();
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == requested)
        .map(|(_, canonical)| (*canonical).to_string())
        .unwrap_or(requested)
}

/// 某个命令的全部别名。
pub fn aliases_of(name: &str) -> Vec<&'static str> {
    ALIASES
        .iter()
        .filter(|(_, canonical)| canonical.eq_ignore_ascii_case(name))
        .map(|(alias, _)| *alias)
        .collect()
}

/// 内置命令（对齐 Claude Code 的命令集；由界面/引擎实现具体行为）。
///
/// 最后的三个 `hidden` 命令是 Nezha 扩展：Termux 下切换权限模式、
/// 切换主智能体、查看工具列表；它们不出现在菜单里，但可以直接输入执行。
pub fn builtin() -> Vec<SlashCommand> {
    let entries: &[(&str, &str, Option<&str>, bool)] = &[
        // ---- Claude Code 兼容命令（菜单可见，按字母序） ----
        (
            "add-dir",
            "添加工作目录，允许工具访问",
            Some("<路径>"),
            false,
        ),
        ("agents", "列出/管理子智能体", None, false),
        ("bug", "反馈问题（生成本地反馈信息）", Some("[描述]"), false),
        ("clear", "清空上下文，开始新会话", None, false),
        (
            "compact",
            "压缩上下文，保留结论与关键文件",
            Some("[说明]"),
            false,
        ),
        (
            "config",
            "查看或修改配置（key=value）",
            Some("[key=value ...]"),
            false,
        ),
        ("context", "查看上下文占用与构成", None, false),
        ("diff", "查看当前工作区改动", None, false),
        ("doctor", "环境与配置自检", None, false),
        ("exit", "退出 nezha", None, false),
        ("export", "导出当前会话为 Markdown", Some("[路径]"), false),
        ("help", "显示帮助、快捷键与全部命令", None, false),
        ("hooks", "查看生命周期钩子", None, false),
        ("init", "扫描仓库并生成 NEZHA.md", None, false),
        ("memory", "查看已加载的 NEZHA.md 记忆", None, false),
        ("model", "查看或切换模型", Some("[模型名]"), false),
        (
            "permissions",
            "查看权限模式与允许/询问/拒绝规则",
            None,
            false,
        ),
        (
            "plan",
            "进入计划模式（只读），可直接开始任务",
            Some("[任务]"),
            false,
        ),
        ("recap", "生成当前会话的一句话摘要", None, false),
        ("release-notes", "查看版本与更新日志", None, false),
        ("rename", "重命名当前会话", Some("[名称]"), false),
        ("resume", "恢复历史会话", Some("[会话ID]"), false),
        ("review", "审查当前改动（/code-review）", None, false),
        ("security-review", "安全审查当前改动", None, false),
        ("status", "显示版本、模型、平台与会话状态", None, false),
        ("statusline", "查看状态栏内容与说明", None, false),
        ("tasks", "查看当前任务与后台工作", None, false),
        ("terminal-setup", "终端键位与字体配置提示", None, false),
        ("theme", "切换界面主题", Some("[主题名]"), false),
        ("todos", "查看任务清单", None, false),
        ("usage", "会话用量、费用与账户余额", None, false),
        // ---- Nezha 扩展（隐藏，直接输入名称可用） ----
        (
            "mode",
            "切换权限模式（Termux 快捷方式）",
            Some("[模式]"),
            true,
        ),
        ("agent", "切换主智能体（扩展）", Some("[名称]"), true),
        ("tools", "列出内置工具（扩展）", None, true),
    ];
    entries
        .iter()
        .map(|(name, description, hint, hidden)| SlashCommand {
            name: (*name).to_string(),
            description: (*description).to_string(),
            argument_hint: hint.map(str::to_string),
            allowed_tools: None,
            model: None,
            body: String::new(),
            source: CommandSource::Builtin,
            path: None,
            hidden: *hidden,
        })
        .collect()
}

/// 加载全部命令（内置 → 用户 → 项目，同名覆盖）。
pub fn load(paths: &ConfigPaths) -> Vec<SlashCommand> {
    let mut commands = builtin();
    for (dir, source) in [
        (paths.user_commands_dir(), CommandSource::User),
        (paths.project_commands_dir(), CommandSource::Project),
    ] {
        for command in load_dir(&dir, source) {
            upsert(&mut commands, command);
        }
    }
    commands
}

fn upsert(commands: &mut Vec<SlashCommand>, command: SlashCommand) {
    if let Some(index) = commands
        .iter()
        .position(|existing| existing.name.eq_ignore_ascii_case(&command.name))
    {
        commands[index] = command;
    } else {
        commands.push(command);
    }
}

/// 读取目录下的 `*.md` 命令（不递归）。
pub fn load_dir(dir: &Path, source: CommandSource) -> Vec<SlashCommand> {
    let mut commands = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return commands;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let fallback = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "command".to_string());
        if let Ok(command) = SlashCommand::from_markdown(&text, &fallback, source, Some(path)) {
            commands.push(command);
        }
    }
    commands.sort_by(|left, right| left.name.cmp(&right.name));
    commands
}

/// 按名字或别名查找（忽略前导 `/` 与大小写）。
///
/// 隐藏命令也能被找到——只要用户输入了完整名称或别名。
pub fn find<'a>(commands: &'a [SlashCommand], name: &str) -> Option<&'a SlashCommand> {
    let canonical = canonical_name(name);
    commands
        .iter()
        .find(|command| command.name.eq_ignore_ascii_case(&canonical))
}

/// 模糊过滤 `/` 菜单：名字前缀 > 别名前缀 > 名字包含 > 描述包含。
///
/// 隐藏命令永远不会出现在菜单里（Claude Code 的 hidden command 行为）。
pub fn filter<'a>(commands: &'a [SlashCommand], query: &str) -> Vec<&'a SlashCommand> {
    let query = query.trim().trim_start_matches('/').to_lowercase();
    if query.is_empty() {
        return commands.iter().filter(|command| !command.hidden).collect();
    }
    let mut scored: Vec<(u8, &SlashCommand)> = commands
        .iter()
        .filter(|command| !command.hidden)
        .filter_map(|command| {
            let name = command.name.to_lowercase();
            let alias_hit = ALIASES.iter().any(|(alias, canonical)| {
                canonical.eq_ignore_ascii_case(&command.name) && alias.starts_with(&query)
            });
            let rank = if name.starts_with(&query) {
                0
            } else if alias_hit {
                1
            } else if name.contains(&query) {
                2
            } else if command.description.to_lowercase().contains(&query) {
                3
            } else {
                return None;
            };
            Some((rank, command))
        })
        .collect();
    scored.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.name.cmp(&right.1.name))
    });
    scored.into_iter().map(|(_, command)| command).collect()
}

/// 展开自定义命令正文。
///
/// - `$ARGUMENTS` → 完整参数
/// - `$1`..`$9` → 空格分隔的参数
/// - 没有占位符时把参数追加到末尾
/// - `` !`cmd` `` → 命令输出
/// - `@path` → 文件内容（仅在文件存在时）
pub fn expand(command: &SlashCommand, args: &str, cwd: &Path) -> Result<String, String> {
    let args = args.trim();
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let mut body = command.body.clone();
    let had_placeholder =
        body.contains("$ARGUMENTS") || (1..=9).any(|index| body.contains(&format!("${index}")));

    body = body.replace("$ARGUMENTS", args);
    for index in (1..=9).rev() {
        let value = tokens.get(index - 1).copied().unwrap_or("");
        body = body.replace(&format!("${index}"), value);
    }

    body = expand_bang_blocks(&body, cwd);
    body = expand_at_files(&body, cwd);

    if !had_placeholder && !args.is_empty() {
        body.push_str("\n\n用户参数：\n");
        body.push_str(args);
        body.push('\n');
    }
    Ok(body)
}

fn expand_bang_blocks(body: &str, cwd: &Path) -> String {
    let mut out = String::with_capacity(body.len());
    let chars: Vec<char> = body.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '!' && index + 1 < chars.len() && chars[index + 1] == '`' {
            if let Some(relative_end) = chars[index + 2..].iter().position(|ch| *ch == '`') {
                let start = index + 2;
                let end = start + relative_end;
                let command: String = chars[start..end].iter().collect();
                let output =
                    process::run_shell(command.trim(), cwd, None, Duration::from_secs(30), None)
                        .map(|result| {
                            let text = format!("{}{}", result.stdout, result.stderr);
                            text.trim().to_string()
                        })
                        .unwrap_or_else(|error| format!("[命令执行失败：{error}]"));
                out.push_str(&output);
                index = end + 1;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn expand_at_files(body: &str, cwd: &Path) -> String {
    let regex = regex::Regex::new(r"(?m)(^|[\s(])@([A-Za-z0-9_./~-]+\.[A-Za-z0-9_-]+)").unwrap();
    let mut result = String::new();
    let mut last = 0;
    for capture in regex.captures_iter(body) {
        let matched = capture.get(0).unwrap();
        let prefix = capture.get(1).map(|item| item.as_str()).unwrap_or("");
        let path_text = capture.get(2).unwrap().as_str();
        let candidate = if let Some(rest) = path_text.strip_prefix("~/") {
            crate::config::paths::user_home().map(|home| home.join(rest))
        } else {
            Some(cwd.join(path_text))
        };
        let Some(candidate) = candidate else {
            continue;
        };
        if !candidate.is_file() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&candidate) else {
            continue;
        };
        let content = crate::tools::truncate_middle(&content, 40_000);
        result.push_str(&body[last..matched.start()]);
        result.push_str(prefix);
        result.push_str(&format!(
            "\n```{}\n{}\n```\n",
            candidate
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or(""),
            content.trim_end()
        ));
        last = matched.end();
    }
    result.push_str(&body[last..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nezha-cmd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn custom(text: &str) -> SlashCommand {
        SlashCommand::from_markdown(text, "recon", CommandSource::Project, None).unwrap()
    }

    #[test]
    fn builtin_commands_are_available() {
        let commands = builtin();
        for name in [
            "help",
            "clear",
            "compact",
            "model",
            "permissions",
            "init",
            "usage",
            "plan",
            "review",
            "security-review",
            "context",
            "diff",
            "todos",
            "add-dir",
            "rename",
            "recap",
            "release-notes",
            "statusline",
            "tasks",
            "terminal-setup",
            "bug",
        ] {
            assert!(find(&commands, name).is_some(), "missing /{name}");
        }
        assert_eq!(find(&commands, "/help").unwrap().name, "help");
        // Claude Code 兼容别名
        assert_eq!(find(&commands, "quit").unwrap().name, "exit");
        assert_eq!(find(&commands, "new").unwrap().name, "clear");
        assert_eq!(find(&commands, "reset").unwrap().name, "clear");
        assert_eq!(find(&commands, "continue").unwrap().name, "resume");
        assert_eq!(
            find(&commands, "allowed-tools").unwrap().name,
            "permissions"
        );
        assert_eq!(find(&commands, "code-review").unwrap().name, "review");
        assert_eq!(find(&commands, "cost").unwrap().name, "usage");
        assert_eq!(find(&commands, "stats").unwrap().name, "usage");
        assert_eq!(find(&commands, "checkup").unwrap().name, "doctor");
        assert_eq!(find(&commands, "?").unwrap().name, "help");
    }

    #[test]
    fn hidden_extensions_are_findable_but_not_in_menu() {
        let commands = builtin();
        let mode = find(&commands, "mode").expect("mode should stay usable");
        assert!(mode.hidden);
        assert!(!filter(&commands, "")
            .iter()
            .any(|command| command.name == "mode"));
        // 输入 mode 会匹配到可见的 /model，但隐藏的 /mode 本身不出现
        assert!(!filter(&commands, "mode")
            .iter()
            .any(|command| command.name == "mode"));
        assert!(filter(&commands, "mode")
            .iter()
            .any(|command| command.name == "model"));
        assert!(find(&commands, "agent").is_some());
        assert!(find(&commands, "tools").is_some());
    }

    #[test]
    fn aliases_appear_when_filtering() {
        let commands = builtin();
        assert!(filter(&commands, "new")
            .iter()
            .any(|command| command.name == "clear"));
        assert!(filter(&commands, "cost")
            .iter()
            .any(|command| command.name == "usage"));
        assert!(filter(&commands, "code-review")
            .iter()
            .any(|command| command.name == "review"));
    }

    #[test]
    fn parse_custom_command() {
        let command = custom(
            "---\ndescription: 被动侦察\nargument-hint: <domain>\nallowed-tools: Bash, WebFetch\n---\n\n调研 $ARGUMENTS\n",
        );
        assert_eq!(command.name, "recon");
        assert_eq!(command.description, "被动侦察");
        assert_eq!(command.usage(), "/recon <domain>");
        assert_eq!(command.allowed_tools.unwrap().len(), 2);
    }

    #[test]
    fn description_falls_back_to_first_line() {
        let command = custom("---\n---\n\n做一件很具体的事\n");
        assert_eq!(command.description, "做一件很具体的事");
    }

    #[test]
    fn empty_body_is_error() {
        assert!(SlashCommand::from_markdown(
            "---\ndescription: x\n---\n",
            "x",
            CommandSource::User,
            None
        )
        .is_err());
    }

    #[test]
    fn load_dir_reads_markdown() {
        let dir = temp_dir();
        std::fs::write(dir.join("scan.md"), "---\ndescription: 扫描\n---\n扫描正文").unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let commands = load_dir(&dir, CommandSource::Project);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].name, "scan");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn filter_ranks_prefix_first() {
        let commands = builtin();
        let filtered = filter(&commands, "co");
        assert_eq!(filtered.first().unwrap().name, "compact");
        // `/cost` 是 `/usage` 的别名，输入 cost 也能找到 usage
        assert!(filter(&commands, "cost")
            .iter()
            .any(|command| command.name == "usage"));
    }

    #[test]
    fn filter_matches_chinese_description() {
        let commands = builtin();
        assert!(filter(&commands, "权限")
            .iter()
            .any(|command| command.name == "permissions"));
        let visible = commands.iter().filter(|command| !command.hidden).count();
        assert_eq!(filter(&commands, "").len(), visible);
    }

    #[test]
    fn expand_replaces_arguments() {
        let command = custom("---\n---\n目标：$ARGUMENTS\n第一项：$1\n");
        let expanded = expand(&command, "example.com foo", Path::new("/tmp")).unwrap();
        assert!(expanded.contains("目标：example.com foo"));
        assert!(expanded.contains("第一项：example.com"));
    }

    #[test]
    fn expand_appends_args_when_no_placeholder() {
        let command = custom("---\n---\n做点事\n");
        let expanded = expand(&command, "extra", Path::new("/tmp")).unwrap();
        assert!(expanded.contains("用户参数："));
        assert!(expanded.contains("extra"));
    }

    #[test]
    fn expand_runs_bang_command() {
        let command = custom("---\n---\n结果：!`echo hi`\n");
        let expanded = expand(&command, "", Path::new("/tmp")).unwrap();
        assert!(expanded.contains("结果：hi"));
    }

    #[test]
    fn expand_includes_files() {
        let dir = temp_dir();
        std::fs::write(dir.join("data.txt"), "file-content").unwrap();
        let command = custom("---\n---\n参考 @data.txt\n");
        let expanded = expand(&command, "", &dir).unwrap();
        assert!(expanded.contains("file-content"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn expand_leaves_missing_files_alone() {
        let command = custom("---\n---\n参考 @missing.txt\n");
        let expanded = expand(&command, "", Path::new("/tmp")).unwrap();
        assert!(expanded.contains("@missing.txt"));
    }

    #[test]
    fn project_command_overrides_builtin_name() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".nezha/commands")).unwrap();
        std::fs::write(
            dir.join(".nezha/commands/help.md"),
            "---\ndescription: 覆盖帮助\n---\n自定义帮助",
        )
        .unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let commands = load(&paths);
        let help = find(&commands, "help").unwrap();
        assert_eq!(help.description, "覆盖帮助");
        assert_eq!(help.source, CommandSource::Project);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn usage_without_hint_has_no_suffix() {
        let commands = builtin();
        assert_eq!(find(&commands, "help").unwrap().usage(), "/help");
    }
}
