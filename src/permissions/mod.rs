//! 权限系统 —— 对齐 Claude Code 的 allow / ask / deny 规则与权限模式。
//!
//! 规则写法：
//!
//! ```text
//! Read                    所有 Read 调用
//! Bash(git diff:*)        git diff 开头的命令
//! Bash(nmap -sV:*)        nmap -sV 开头的命令
//! Write(src/**)           匹配路径的写入
//! WebFetch(domain:example.com)
//! ```
//!
//! 判定顺序：`deny` → `ask` → `allow` → 权限模式默认值。
//! `deny` 永远优先，任何模式下都不能绕过。

use serde::{Deserialize, Serialize};

use crate::tools::ToolKind;

/// 权限模式，决定没有命中规则时的默认行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PermissionMode {
    /// 每次写文件 / 执行命令都询问。
    #[default]
    Default,
    /// 自动接受文件编辑，命令仍然询问。
    AcceptEdits,
    /// 只读模式：允许读取与检索，拒绝一切修改与执行。
    Plan,
    /// 全部放行（需显式 `--dangerously-skip-permissions` 或配置）。
    BypassPermissions,
}

impl PermissionMode {
    pub const ALL: [PermissionMode; 4] = [
        PermissionMode::Default,
        PermissionMode::AcceptEdits,
        PermissionMode::Plan,
        PermissionMode::BypassPermissions,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::Default => "default",
            PermissionMode::AcceptEdits => "acceptEdits",
            PermissionMode::Plan => "plan",
            PermissionMode::BypassPermissions => "bypassPermissions",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "default" | "ask" | "normal" => Some(PermissionMode::Default),
            "acceptEdits" | "accept-edits" | "edits" => Some(PermissionMode::AcceptEdits),
            "plan" | "readonly" | "read-only" => Some(PermissionMode::Plan),
            "bypassPermissions" | "bypass" | "yolo" => Some(PermissionMode::BypassPermissions),
            _ => None,
        }
    }

    /// Shift+Tab 循环：default → acceptEdits → plan → default。
    pub fn cycle(self) -> Self {
        match self {
            PermissionMode::Default => PermissionMode::AcceptEdits,
            PermissionMode::AcceptEdits => PermissionMode::Plan,
            PermissionMode::Plan => PermissionMode::Default,
            PermissionMode::BypassPermissions => PermissionMode::Default,
        }
    }

    /// 状态栏中的简短标签。
    pub fn label(self) -> &'static str {
        match self {
            PermissionMode::Default => "默认模式",
            PermissionMode::AcceptEdits => "自动接受编辑",
            PermissionMode::Plan => "计划模式",
            PermissionMode::BypassPermissions => "跳过权限确认",
        }
    }

    /// 状态栏徽标。
    pub fn badge(self) -> &'static str {
        match self {
            PermissionMode::Default => "",
            PermissionMode::AcceptEdits => "⏵⏵ 自动接受编辑（Shift+Tab 切换）",
            PermissionMode::Plan => "⏸ 计划模式（Shift+Tab 切换）",
            PermissionMode::BypassPermissions => "⏵⏵ 跳过权限确认",
        }
    }
}

impl std::fmt::Display for PermissionMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for PermissionMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PermissionMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        PermissionMode::parse(&value)
            .ok_or_else(|| serde::de::Error::custom(format!("未知权限模式: {value}")))
    }
}

/// 单条权限规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRule {
    /// 规则原文，如 `Bash(git diff:*)`。
    pub raw: String,
    /// 工具名，如 `Bash`。
    pub tool: String,
    /// 括号内的限定条件。
    pub specifier: Option<String>,
}

impl PermissionRule {
    /// 解析 `Tool` 或 `Tool(specifier)` 形式的规则。
    pub fn parse(raw: &str) -> Self {
        let raw = raw.trim();
        if let Some(open) = raw.find('(') {
            if raw.ends_with(')') {
                let tool = raw[..open].trim().to_string();
                let specifier = raw[open + 1..raw.len() - 1].trim().to_string();
                return Self {
                    raw: raw.to_string(),
                    tool,
                    specifier: if specifier.is_empty() {
                        None
                    } else {
                        Some(specifier)
                    },
                };
            }
        }
        Self {
            raw: raw.to_string(),
            tool: raw.to_string(),
            specifier: None,
        }
    }

    /// 该规则是否命中一次工具调用。
    pub fn matches(&self, tool: &str, input: &serde_json::Value) -> bool {
        if !tool_matches(&self.tool, tool) {
            return false;
        }
        let Some(specifier) = &self.specifier else {
            return true;
        };
        specifier_matches(&self.tool, specifier, input)
    }
}

fn tool_matches(rule_tool: &str, tool: &str) -> bool {
    if rule_tool == "*" {
        return true;
    }
    rule_tool.eq_ignore_ascii_case(tool)
}

/// 判断规则的括号条件是否命中。
fn specifier_matches(rule_tool: &str, specifier: &str, input: &serde_json::Value) -> bool {
    match rule_tool.to_ascii_lowercase().as_str() {
        "bash" | "shell" => bash_matches(specifier, input),
        "webfetch" | "websearch" => {
            let url = input
                .get("url")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            match specifier.strip_prefix("domain:") {
                Some(domain) => host_of(url)
                    .map(|host| host == domain || host.ends_with(&format!(".{domain}")))
                    .unwrap_or(false),
                None => glob_match(specifier, url),
            }
        }
        "task" | "agent" => {
            let agent = input
                .get("subagent_type")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            glob_match(specifier, agent)
        }
        _ => {
            // 路径类工具：Read/Write/Edit/Glob/Grep/LS
            let path = input
                .get("file_path")
                .or_else(|| input.get("path"))
                .or_else(|| input.get("notebook_path"))
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            path_matches(specifier, path)
        }
    }
}

fn bash_matches(specifier: &str, input: &serde_json::Value) -> bool {
    let Some(command) = input.get("command").and_then(|value| value.as_str()) else {
        return false;
    };
    let command = collapse_spaces(command);
    if let Some(prefix) = specifier.strip_suffix(":*") {
        let prefix = collapse_spaces(prefix);
        return command == prefix || command.starts_with(&format!("{prefix} "));
    }
    if specifier.ends_with('*') {
        return glob_match(specifier, &command);
    }
    collapse_spaces(specifier) == command
}

fn path_matches(specifier: &str, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let normalized = path.replace('\\', "/");
    let specifier = specifier.replace('\\', "/");
    let specifier = specifier.strip_prefix("./").unwrap_or(&specifier);

    // `//abs/path` 表示绝对路径（Claude Code 约定）。
    if let Some(absolute) = specifier.strip_prefix("/") {
        let absolute = format!("/{absolute}");
        return normalized == absolute || normalized.starts_with(&format!("{absolute}/"));
    }
    if let Some(rest) = specifier.strip_prefix("~/") {
        if let Some(home) = crate::config::paths::user_home() {
            let full = home.join(rest);
            let full = full.to_string_lossy().replace('\\', "/");
            return normalized == full || normalized.starts_with(&format!("{full}/"));
        }
    }
    if normalized.starts_with('/') {
        // 绝对路径输入：同时尝试完整路径与后缀匹配。
        if glob_match(specifier, &normalized) {
            return true;
        }
        return glob_match(&format!("**/{specifier}"), &normalized);
    }
    glob_match(specifier, &normalized)
}

fn glob_match(pattern: &str, value: &str) -> bool {
    if pattern == "*" || pattern == "**" {
        return true;
    }
    glob::Pattern::new(pattern)
        .map(|compiled| {
            compiled.matches(value) || compiled.matches_path(std::path::Path::new(value))
        })
        .unwrap_or(false)
}

fn host_of(url: &str) -> Option<String> {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 单次权限判定的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}

/// 判定结果 + 人话解释（用于权限弹窗与 `/permissions`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub decision: Decision,
    /// 命中的规则（`allow: Bash(git diff:*)`），用于解释。
    pub rule: Option<String>,
    /// 展示给用户的理由。
    pub reason: String,
}

impl Evaluation {
    pub fn is_allow(&self) -> bool {
        self.decision == Decision::Allow
    }
}

/// 权限引擎：持有规则集合与当前模式。
#[derive(Debug, Clone)]
pub struct PermissionEngine {
    allow: Vec<PermissionRule>,
    ask: Vec<PermissionRule>,
    deny: Vec<PermissionRule>,
    mode: PermissionMode,
    /// 是否允许通过 Shift+Tab 切到 bypass 模式。
    pub bypass_allowed: bool,
}

impl PermissionEngine {
    pub fn new(
        allow: Vec<String>,
        ask: Vec<String>,
        deny: Vec<String>,
        mode: PermissionMode,
    ) -> Self {
        Self {
            allow: allow
                .iter()
                .map(|rule| PermissionRule::parse(rule))
                .collect(),
            ask: ask.iter().map(|rule| PermissionRule::parse(rule)).collect(),
            deny: deny
                .iter()
                .map(|rule| PermissionRule::parse(rule))
                .collect(),
            mode,
            bypass_allowed: false,
        }
    }

    pub fn mode(&self) -> PermissionMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.mode = mode;
    }

    pub fn cycle_mode(&mut self) -> PermissionMode {
        let mut next = self.mode.cycle();
        if next == PermissionMode::BypassPermissions && !self.bypass_allowed {
            next = PermissionMode::Default;
        }
        self.mode = next;
        next
    }

    pub fn allow_rules(&self) -> Vec<String> {
        self.allow.iter().map(|rule| rule.raw.clone()).collect()
    }

    pub fn deny_rules(&self) -> Vec<String> {
        self.deny.iter().map(|rule| rule.raw.clone()).collect()
    }

    pub fn ask_rules(&self) -> Vec<String> {
        self.ask.iter().map(|rule| rule.raw.clone()).collect()
    }

    /// 追加一条永久允许规则（在内存中生效，并由调用方决定是否落盘）。
    pub fn add_allow_rule(&mut self, rule: impl Into<String>) {
        let rule = rule.into();
        if self.allow.iter().any(|existing| existing.raw == rule) {
            return;
        }
        self.allow.push(PermissionRule::parse(&rule));
    }

    /// 追加一条拒绝规则。
    pub fn add_deny_rule(&mut self, rule: impl Into<String>) {
        let rule = rule.into();
        if self.deny.iter().any(|existing| existing.raw == rule) {
            return;
        }
        self.deny.push(PermissionRule::parse(&rule));
    }

    /// 判定一次工具调用。
    pub fn evaluate(&self, tool: &str, kind: ToolKind, input: &serde_json::Value) -> Evaluation {
        if let Some(rule) = self.deny.iter().find(|rule| rule.matches(tool, input)) {
            return Evaluation {
                decision: Decision::Deny,
                rule: Some(format!("deny: {}", rule.raw)),
                reason: format!("被 deny 规则拦截：{}", rule.raw),
            };
        }
        if let Some(rule) = self.ask.iter().find(|rule| rule.matches(tool, input)) {
            return Evaluation {
                decision: Decision::Ask,
                rule: Some(format!("ask: {}", rule.raw)),
                reason: format!("命中 ask 规则：{}", rule.raw),
            };
        }
        if let Some(rule) = self.allow.iter().find(|rule| rule.matches(tool, input)) {
            return Evaluation {
                decision: Decision::Allow,
                rule: Some(format!("allow: {}", rule.raw)),
                reason: format!("命中 allow 规则：{}", rule.raw),
            };
        }

        match self.mode {
            PermissionMode::BypassPermissions => Evaluation {
                decision: Decision::Allow,
                rule: None,
                reason: "跳过权限确认模式".into(),
            },
            PermissionMode::Plan => {
                if kind.is_read_only() || kind == ToolKind::Interaction {
                    allowed("计划模式允许只读与交互操作")
                } else {
                    Evaluation {
                        decision: Decision::Deny,
                        rule: None,
                        reason: "计划模式：只允许读取与检索，禁止修改或执行".into(),
                    }
                }
            }
            PermissionMode::AcceptEdits => match kind {
                ToolKind::ReadOnly | ToolKind::Edit | ToolKind::Interaction => {
                    allowed("自动接受编辑模式允许编辑")
                }
                ToolKind::Execute | ToolKind::Network => needs_confirmation(tool),
            },
            PermissionMode::Default => {
                if kind.is_read_only() || kind == ToolKind::Interaction {
                    allowed("只读工具默认放行")
                } else {
                    needs_confirmation(tool)
                }
            }
        }
    }
}

/// 为「始终允许」生成一条尽量窄的规则。
///
/// - `Bash`：取命令前两个词，如 `nmap -sV` → `Bash(nmap -sV:*)`
/// - `WebFetch`：按域名，如 `WebFetch(domain:example.com)`
/// - 路径类工具：取具体路径
pub fn suggest_rule(tool: &str, input: &serde_json::Value) -> String {
    match tool.to_ascii_lowercase().as_str() {
        "bash" | "shell" => {
            let command = input
                .get("command")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            let words: Vec<&str> = command.split_whitespace().collect();
            match words.len() {
                0 => "Bash".to_string(),
                1 => format!("Bash({})", words[0]),
                _ => format!("Bash({} {}:*)", words[0], words[1]),
            }
        }
        "webfetch" => {
            let url = input
                .get("url")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            match host_of(url) {
                Some(host) => format!("WebFetch(domain:{host})"),
                None => tool.to_string(),
            }
        }
        "task" => {
            let agent = input
                .get("subagent_type")
                .and_then(|value| value.as_str())
                .unwrap_or("*");
            format!("Task({agent})")
        }
        _ => {
            let path = input
                .get("file_path")
                .or_else(|| input.get("path"))
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            if path.is_empty() {
                tool.to_string()
            } else {
                format!("{tool}({path})")
            }
        }
    }
}

fn allowed(reason: &str) -> Evaluation {
    Evaluation {
        decision: Decision::Allow,
        rule: None,
        reason: reason.to_string(),
    }
}

fn needs_confirmation(tool: &str) -> Evaluation {
    Evaluation {
        decision: Decision::Ask,
        rule: None,
        reason: format!("{tool} 需要确认"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn engine(allow: &[&str], ask: &[&str], deny: &[&str]) -> PermissionEngine {
        PermissionEngine::new(
            allow.iter().map(|rule| rule.to_string()).collect(),
            ask.iter().map(|rule| rule.to_string()).collect(),
            deny.iter().map(|rule| rule.to_string()).collect(),
            PermissionMode::Default,
        )
    }

    #[test]
    fn parse_tool_only_rule() {
        let rule = PermissionRule::parse("Read");
        assert_eq!(rule.tool, "Read");
        assert_eq!(rule.specifier, None);
    }

    #[test]
    fn parse_bash_prefix_rule() {
        let rule = PermissionRule::parse("Bash(git diff:*)");
        assert_eq!(rule.tool, "Bash");
        assert_eq!(rule.specifier.as_deref(), Some("git diff:*"));
    }

    #[test]
    fn bash_prefix_matches_command_and_subcommands() {
        let rule = PermissionRule::parse("Bash(npm run:*)");
        assert!(rule.matches("Bash", &json!({"command": "npm run build"})));
        assert!(rule.matches("Bash", &json!({"command": "npm run"})));
        assert!(!rule.matches("Bash", &json!({"command": "npm install"})));
    }

    #[test]
    fn bash_command_normalises_whitespace() {
        let rule = PermissionRule::parse("Bash(git   diff:*)");
        assert!(rule.matches("Bash", &json!({"command": "git diff HEAD"})));
        assert!(rule.matches("Bash", &json!({"command": "git   diff" })));
    }

    #[test]
    fn bash_exact_rule_does_not_match_suffix() {
        let rule = PermissionRule::parse("Bash(ls)");
        assert!(rule.matches("Bash", &json!({"command": "ls"})));
        assert!(!rule.matches("Bash", &json!({"command": "ls -la"})));
    }

    #[test]
    fn path_glob_matches_relative_paths() {
        let rule = PermissionRule::parse("Write(src/**)");
        assert!(rule.matches("Write", &json!({"file_path": "src/main.rs"})));
        assert!(!rule.matches("Write", &json!({"file_path": "docs/x.md"})));
    }

    #[test]
    fn path_glob_matches_absolute_suffix() {
        let rule = PermissionRule::parse("Edit(src/**)");
        assert!(rule.matches(
            "Edit",
            &json!({"file_path": "/Users/me/project/src/lib.rs"})
        ));
    }

    #[test]
    fn webfetch_domain_rule_matches_subdomains() {
        let rule = PermissionRule::parse("WebFetch(domain:example.com)");
        assert!(rule.matches("WebFetch", &json!({"url": "https://api.example.com/x"})));
        assert!(rule.matches("WebFetch", &json!({"url": "https://example.com" })));
        assert!(!rule.matches("WebFetch", &json!({"url": "https://evil.com/?example.com"})));
    }

    #[test]
    fn deny_wins_over_allow() {
        let engine = engine(&["Bash"], &[], &["Bash(rm -rf:*)"]);
        let result = engine.evaluate(
            "Bash",
            ToolKind::Execute,
            &json!({"command": "rm -rf /tmp/x"}),
        );
        assert_eq!(result.decision, Decision::Deny);
    }

    #[test]
    fn ask_wins_over_allow_but_loses_to_deny() {
        let engine = engine(&["Bash"], &["Bash(git push:*)"], &[]);
        assert_eq!(
            engine
                .evaluate(
                    "Bash",
                    ToolKind::Execute,
                    &json!({"command": "git push origin main"})
                )
                .decision,
            Decision::Ask
        );
        assert_eq!(
            engine
                .evaluate("Bash", ToolKind::Execute, &json!({"command": "cargo test"}))
                .decision,
            Decision::Allow
        );
    }

    #[test]
    fn read_only_tools_are_allowed_by_default() {
        let engine = engine(&[], &[], &[]);
        for tool in ["Read", "Glob", "Grep", "LS"] {
            assert_eq!(
                engine
                    .evaluate(tool, ToolKind::ReadOnly, &json!({}))
                    .decision,
                Decision::Allow
            );
        }
    }

    #[test]
    fn writes_ask_by_default() {
        let engine = engine(&[], &[], &[]);
        assert_eq!(
            engine
                .evaluate("Write", ToolKind::Edit, &json!({}))
                .decision,
            Decision::Ask
        );
        assert_eq!(
            engine
                .evaluate("Bash", ToolKind::Execute, &json!({}))
                .decision,
            Decision::Ask
        );
    }

    #[test]
    fn accept_edits_allows_writes_but_not_execution() {
        let mut engine = engine(&[], &[], &[]);
        engine.set_mode(PermissionMode::AcceptEdits);
        assert_eq!(
            engine.evaluate("Edit", ToolKind::Edit, &json!({})).decision,
            Decision::Allow
        );
        assert_eq!(
            engine
                .evaluate("Bash", ToolKind::Execute, &json!({}))
                .decision,
            Decision::Ask
        );
    }

    #[test]
    fn plan_mode_denies_writes_and_execution() {
        let mut engine = engine(&[], &[], &[]);
        engine.set_mode(PermissionMode::Plan);
        assert_eq!(
            engine
                .evaluate("Read", ToolKind::ReadOnly, &json!({}))
                .decision,
            Decision::Allow
        );
        assert_eq!(
            engine
                .evaluate("Write", ToolKind::Edit, &json!({}))
                .decision,
            Decision::Deny
        );
        assert_eq!(
            engine
                .evaluate("Bash", ToolKind::Execute, &json!({}))
                .decision,
            Decision::Deny
        );
    }

    #[test]
    fn bypass_allows_everything_except_deny_rules() {
        let mut engine = engine(&[], &[], &["Bash(curl:*)"]);
        engine.set_mode(PermissionMode::BypassPermissions);
        assert_eq!(
            engine
                .evaluate("Write", ToolKind::Edit, &json!({}))
                .decision,
            Decision::Allow
        );
        assert_eq!(
            engine
                .evaluate(
                    "Bash",
                    ToolKind::Execute,
                    &json!({"command": "curl http://x"})
                )
                .decision,
            Decision::Deny
        );
    }

    #[test]
    fn cycle_skips_bypass_when_disallowed() {
        let mut engine = engine(&[], &[], &[]);
        assert_eq!(engine.cycle_mode(), PermissionMode::AcceptEdits);
        assert_eq!(engine.cycle_mode(), PermissionMode::Plan);
        assert_eq!(engine.cycle_mode(), PermissionMode::Default);
        engine.bypass_allowed = true;
        engine.set_mode(PermissionMode::Plan);
        assert_eq!(
            engine.mode().cycle(),
            PermissionMode::Default,
            "plan 循环回 default，bypass 只能显式开启"
        );
    }

    #[test]
    fn tool_only_rule_matches_any_input() {
        let engine = engine(&["Bash"], &[], &[]);
        assert!(engine
            .evaluate("Bash", ToolKind::Execute, &json!({"command": "anything"}))
            .is_allow());
    }

    #[test]
    fn mode_serialisation_round_trips() {
        for mode in PermissionMode::ALL {
            let json = serde_json::to_string(&mode).unwrap();
            let parsed: PermissionMode = serde_json::from_str(&json).unwrap();
            assert_eq!(mode, parsed);
        }
        assert!(serde_json::from_str::<PermissionMode>("\"nonsense\"").is_err());
    }

    #[test]
    fn suggest_rule_for_bash_uses_two_words() {
        assert_eq!(
            suggest_rule("Bash", &json!({"command": "nmap -sV -O 10.0.0.1"})),
            "Bash(nmap -sV:*)"
        );
        assert_eq!(suggest_rule("Bash", &json!({"command": "ls"})), "Bash(ls)");
        assert_eq!(suggest_rule("Bash", &json!({})), "Bash");
    }

    #[test]
    fn suggest_rule_for_webfetch_uses_domain() {
        assert_eq!(
            suggest_rule("WebFetch", &json!({"url": "https://docs.example.com/a"})),
            "WebFetch(domain:docs.example.com)"
        );
    }

    #[test]
    fn suggest_rule_for_path_tools_uses_path() {
        assert_eq!(
            suggest_rule("Read", &json!({"file_path": "src/main.rs"})),
            "Read(src/main.rs)"
        );
        assert_eq!(suggest_rule("TodoWrite", &json!({})), "TodoWrite");
    }

    #[test]
    fn suggest_rule_for_task_uses_agent() {
        assert_eq!(
            suggest_rule("Task", &json!({"subagent_type": "recon"})),
            "Task(recon)"
        );
    }

    #[test]
    fn add_allow_rule_is_idempotent() {
        let mut engine = engine(&[], &[], &[]);
        engine.add_allow_rule("Bash(nmap:*)");
        engine.add_allow_rule("Bash(nmap:*)");
        assert_eq!(engine.allow_rules().len(), 1);
        assert!(engine
            .evaluate("Bash", ToolKind::Execute, &json!({"command": "nmap -sV x"}))
            .is_allow());
    }
}
