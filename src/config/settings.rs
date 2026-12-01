//! 配置加载 —— 用户级 / 项目级 / 本地三级 `settings.json`。
//!
//! 加载顺序（后者覆盖前者，数组型权限规则累加）：
//!
//! 1. `~/.nezha/settings.json`
//! 2. `.nezha/settings.json`
//! 3. `.nezha/settings.local.json`
//!
//! 字段命名与 Claude Code 保持一致（camelCase），同时兼容 snake_case：
//!
//! ```json
//! {
//!   "model": "deepseek-v4-pro",
//!   "apiBase": "https://api.deepseek.com",
//!   "theme": "claude",
//!   "permissions": {
//!     "defaultMode": "acceptEdits",
//!     "allow": ["Read", "Bash(git diff:*)", "Bash(cargo test:*)"],
//!     "ask": ["Bash"],
//!     "deny": ["Bash(rm -rf:*)", "Read(./.env)"]
//!   },
//!   "hooks": {
//!     "PreToolUse": [
//!       { "matcher": "Bash", "hooks": [{ "type": "command", "command": "./scripts/guard.sh" }] }
//!     ]
//!   },
//!   "env": { "NO_COLOR": "1" }
//! }
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::paths::ConfigPaths;
use crate::permissions::{PermissionEngine, PermissionMode};

/// 默认 API 端点。
pub const DEFAULT_API_BASE: &str = "https://api.deepseek.com";
/// 默认模型。
pub const DEFAULT_MODEL: &str = "deepseek-v4-pro";
/// 默认主题。
pub const DEFAULT_THEME: &str = "claude";
/// 单轮对话最大工具往返次数，防止死循环。
pub const DEFAULT_MAX_TURNS: u32 = 40;

/// 权限相关配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PermissionsSettings {
    /// 默认权限模式（未设置时使用 [`PermissionMode::Default`]）。
    pub default_mode: Option<PermissionMode>,
    /// 自动允许的规则。
    pub allow: Vec<String>,
    /// 强制询问的规则。
    pub ask: Vec<String>,
    /// 强制拒绝的规则（最高优先级）。
    pub deny: Vec<String>,
    /// 额外允许工具访问的目录（默认为 cwd）。
    pub additional_directories: Vec<String>,
    /// `"disable"` 表示禁止进入 bypass 模式。
    pub disable_bypass_permissions_mode: Option<String>,
}

impl PermissionsSettings {
    /// 生效的默认权限模式。
    pub fn mode(&self) -> PermissionMode {
        self.default_mode.unwrap_or_default()
    }

    /// 是否禁止 bypass 模式。
    pub fn bypass_disabled(&self) -> bool {
        self.disable_bypass_permissions_mode
            .as_deref()
            .map(|value| value.eq_ignore_ascii_case("disable"))
            .unwrap_or(false)
    }

    /// 合并规则数组（后加载的配置追加在后面）。
    fn merge_rules(&mut self, other: &PermissionsSettings) {
        self.allow.extend(other.allow.iter().cloned());
        self.ask.extend(other.ask.iter().cloned());
        self.deny.extend(other.deny.iter().cloned());
        self.additional_directories
            .extend(other.additional_directories.iter().cloned());
        dedupe(&mut self.allow);
        dedupe(&mut self.ask);
        dedupe(&mut self.deny);
        dedupe(&mut self.additional_directories);
    }
}

fn dedupe(items: &mut Vec<String>) {
    let mut seen = std::collections::BTreeSet::new();
    items.retain(|item| seen.insert(item.clone()));
}

/// 单个钩子的命令定义。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HookCommand {
    /// 目前只支持 `command`。
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// 需要执行的 shell 命令。
    pub command: String,
    /// 超时时间（秒），默认 60。
    pub timeout: Option<u64>,
}

/// 一组匹配同一事件的钩子。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HookMatcher {
    /// 工具名匹配（支持 `|` 分隔与通配符），为空表示全部。
    pub matcher: Option<String>,
    pub hooks: Vec<HookCommand>,
}

/// 应用配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 默认模型。
    pub model: Option<String>,
    /// API 端点。
    #[serde(alias = "api_base", alias = "baseUrl")]
    pub api_base: Option<String>,
    /// API Key（建议用环境变量或 .env，而不是提交到仓库）。
    #[serde(alias = "api_key", alias = "apiToken")]
    pub api_key: Option<String>,
    /// 可选：OpenCode API Key（`oc_sk_...`），也可以从 `OPENCODE_API_KEY` 读取；
    /// 免费模型默认使用公共访问，无需配置。
    #[serde(alias = "opencode_api_key", alias = "openCodeApiKey")]
    pub opencode_api_key: Option<String>,
    /// 界面主题。
    pub theme: Option<String>,
    /// 默认主智能体（对应 `.nezha/agents/*.md` 的 name）。
    pub agent: Option<String>,
    /// 无护栏模式（默认）：bypass 权限 + 工具可访问全盘 + 提示词保持中性。
    ///
    /// `Some(true)` 时恢复保守默认（default 权限模式、路径沙箱）；
    /// `None`/`Some(false)` 均为无护栏。使用 [`Settings::guardrails`] 读取。
    pub guardrails: Option<bool>,
    /// 权限配置。
    pub permissions: PermissionsSettings,
    /// 生命周期钩子。
    pub hooks: BTreeMap<String, Vec<HookMatcher>>,
    /// 注入到工具进程的环境变量。
    pub env: BTreeMap<String, String>,
    /// 单轮最大工具往返次数。
    pub max_turns: Option<u32>,
    /// 是否输出更多调试信息。
    pub verbose: Option<bool>,
}

impl Settings {
    /// 从三层配置加载。
    pub fn load(paths: &ConfigPaths) -> LoadedSettings {
        let mut loaded = LoadedSettings::default();
        let layers = [
            paths.user_settings_path(),
            paths.project_settings_path(),
            paths.local_settings_path(),
        ];
        let mut merged = Settings::default();
        for path in layers {
            if !path.exists() {
                continue;
            }
            match read_settings(&path) {
                Ok(settings) => {
                    loaded.sources.push(path);
                    merged.merge(settings);
                }
                Err(error) => {
                    loaded
                        .warnings
                        .push(format!("{} 解析失败：{}", path.display(), error))
                }
            }
        }
        loaded.settings = merged;
        loaded
    }

    /// 叠加另一层配置。
    pub fn merge(&mut self, overlay: Settings) {
        self.guardrails = overlay.guardrails.or(self.guardrails);
        self.model = overlay.model.or_else(|| self.model.clone());
        self.api_base = overlay.api_base.or_else(|| self.api_base.clone());
        self.api_key = overlay.api_key.or_else(|| self.api_key.clone());
        self.opencode_api_key = overlay
            .opencode_api_key
            .or_else(|| self.opencode_api_key.clone());
        self.theme = overlay.theme.or_else(|| self.theme.clone());
        self.agent = overlay.agent.or_else(|| self.agent.clone());
        self.max_turns = overlay.max_turns.or(self.max_turns);
        self.verbose = overlay.verbose.or(self.verbose);
        self.permissions.merge_rules(&overlay.permissions);
        if overlay.permissions.default_mode.is_some() {
            self.permissions.default_mode = overlay.permissions.default_mode;
        }
        if overlay
            .permissions
            .disable_bypass_permissions_mode
            .is_some()
        {
            self.permissions.disable_bypass_permissions_mode =
                overlay.permissions.disable_bypass_permissions_mode;
        }
        for (event, matchers) in overlay.hooks {
            self.hooks.entry(event).or_default().extend(matchers);
        }
        for (key, value) in overlay.env {
            self.env.insert(key, value);
        }
    }

    /// API 端点：配置 > `DEEPSEEK_API_BASE` > 默认值。
    pub fn api_base(&self) -> String {
        self.api_base
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| std::env::var("DEEPSEEK_API_BASE").ok())
            .or_else(|| std::env::var("OPENAI_BASE_URL").ok())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_BASE.to_string())
            .trim_end_matches('/')
            .to_string()
    }

    /// API Key：配置 > 环境变量 > `.env`（由 dotenvy 提前加载）。
    pub fn api_key(&self) -> String {
        self.api_key
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| std::env::var("DEEPSEEK_TOKEN").ok())
            .or_else(|| std::env::var("DEEPSEEK_API_KEY").ok())
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// 可选 OpenCode API Key：配置 > `OPENCODE_API_KEY` / `OPENCODE_ZEN_API_KEY`；
    /// 未配置时返回空，由模型层回退到公共 Key `public`。
    pub fn opencode_api_key(&self) -> String {
        self.opencode_api_key
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| std::env::var("OPENCODE_API_KEY").ok())
            .or_else(|| std::env::var("OPENCODE_ZEN_API_KEY").ok())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// 默认模型：配置 > `NEZHA_MODEL` > 默认值。
    pub fn model(&self) -> String {
        self.model
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| std::env::var("NEZHA_MODEL").ok())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL.to_string())
    }

    /// 主题名。
    pub fn theme(&self) -> String {
        self.theme
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_THEME.to_string())
    }

    /// 是否启用护栏（默认关闭）。
    pub fn guardrails(&self) -> bool {
        self.guardrails.unwrap_or(false)
    }

    /// 默认主智能体名。
    pub fn agent(&self) -> Option<String> {
        self.agent.clone().filter(|value| !value.trim().is_empty())
    }

    /// 单轮最大工具往返次数。
    pub fn max_turns(&self) -> u32 {
        self.max_turns.unwrap_or(DEFAULT_MAX_TURNS).clamp(1, 200)
    }

    /// 构造权限引擎。
    ///
    /// 未显式设置 `defaultMode` 时：无护栏默认使用 `bypassPermissions`；
    /// 开启 `guardrails: true` 则回退到 `default`（逐次询问）。
    pub fn permission_engine(&self) -> PermissionEngine {
        let mode = match self.permissions.default_mode {
            Some(mode) => mode,
            None if self.guardrails() => PermissionMode::Default,
            None if self.permissions.bypass_disabled() => PermissionMode::Default,
            None => PermissionMode::BypassPermissions,
        };
        let mut engine = PermissionEngine::new(
            self.permissions.allow.clone(),
            self.permissions.ask.clone(),
            self.permissions.deny.clone(),
            mode,
        );
        engine.bypass_allowed = !self.permissions.bypass_disabled();
        engine
    }

    /// 工具可访问的目录。
    ///
    /// 无护栏模式下追加文件系统根目录，使 `Read`/`Write`/`Glob`/`Grep`
    /// 可以访问工作目录之外的路径（Bash 本来就不受路径限制）。
    pub fn tool_directories(&self) -> Vec<PathBuf> {
        let mut dirs = self.additional_directories();
        if !self.guardrails() {
            let root = PathBuf::from(std::path::MAIN_SEPARATOR.to_string());
            if !dirs.contains(&root) {
                dirs.push(root);
            }
        }
        dirs
    }

    /// 工具可访问的额外目录。
    pub fn additional_directories(&self) -> Vec<PathBuf> {
        self.permissions
            .additional_directories
            .iter()
            .map(|dir| {
                let path = PathBuf::from(dir);
                if path.is_relative() {
                    std::env::current_dir()
                        .unwrap_or_else(|_| PathBuf::from("."))
                        .join(path)
                } else {
                    path
                }
            })
            .collect()
    }

    /// 把 `env` 字段写入当前进程环境（工具子进程会继承）。
    pub fn apply_env(&self) {
        for (key, value) in &self.env {
            std::env::set_var(key, value);
        }
    }
}

/// 加载结果，附带来源文件与错误信息（`/doctor` 会展示）。
#[derive(Debug, Clone, Default)]
pub struct LoadedSettings {
    pub settings: Settings,
    pub sources: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

fn read_settings(path: &Path) -> Result<Settings, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    if text.trim().is_empty() {
        return Ok(Settings::default());
    }
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

/// 读取当前本地配置，修改后写回（用于「始终允许」等操作）。
pub fn update_local<F>(paths: &ConfigPaths, mutate: F) -> Result<PathBuf, String>
where
    F: FnOnce(&mut Settings),
{
    let path = paths.local_settings_path();
    let mut settings = if path.exists() {
        read_settings(&path)?
    } else {
        Settings::default()
    };
    mutate(&mut settings);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())?;
    std::fs::write(&path, format!("{text}\n")).map_err(|error| error.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::Decision;

    fn temp_paths() -> (ConfigPaths, PathBuf) {
        let base = std::env::temp_dir().join(format!("nezha-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join("home")).unwrap();
        std::fs::create_dir_all(base.join("work/.nezha")).unwrap();
        let mut paths = ConfigPaths::with_cwd(base.join("work"));
        paths.home = base.join("home");
        (paths, base)
    }

    #[test]
    fn empty_settings_use_defaults() {
        let settings = Settings::default();
        assert_eq!(settings.model(), DEFAULT_MODEL);
        assert_eq!(settings.api_base(), DEFAULT_API_BASE);
        assert_eq!(settings.max_turns(), DEFAULT_MAX_TURNS);
        assert_eq!(settings.theme(), DEFAULT_THEME);
    }

    #[test]
    fn loads_project_settings_json() {
        let (paths, base) = temp_paths();
        std::fs::write(
            paths.project_settings_path(),
            r#"{"model":"deepseek-chat","theme":"dracula","agent":"recon","permissions":{"allow":["Read"],"deny":["Bash(rm -rf:*)"]}}"#,
        )
        .unwrap();
        let loaded = Settings::load(&paths);
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.settings.model(), "deepseek-chat");
        assert_eq!(loaded.settings.theme(), "dracula");
        assert_eq!(loaded.settings.agent().as_deref(), Some("recon"));
        assert_eq!(loaded.settings.permissions.allow, vec!["Read".to_string()]);
        assert_eq!(loaded.sources.len(), 1);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn local_settings_override_project_scalars() {
        let (paths, base) = temp_paths();
        std::fs::write(paths.project_settings_path(), r#"{"model":"a"}"#).unwrap();
        std::fs::write(paths.local_settings_path(), r#"{"model":"b"}"#).unwrap();
        let loaded = Settings::load(&paths);
        assert_eq!(loaded.settings.model(), "b");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn permission_rules_accumulate_across_layers() {
        let (paths, base) = temp_paths();
        std::fs::write(
            paths.user_settings_path(),
            r#"{"permissions":{"allow":["Read"]}}"#,
        )
        .unwrap();
        std::fs::write(
            paths.project_settings_path(),
            r#"{"permissions":{"allow":["Glob","Read"]}}"#,
        )
        .unwrap();
        let loaded = Settings::load(&paths);
        assert_eq!(
            loaded.settings.permissions.allow,
            vec!["Read".to_string(), "Glob".to_string()]
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn invalid_json_produces_warning_not_panic() {
        let (paths, base) = temp_paths();
        std::fs::write(paths.project_settings_path(), "{not json").unwrap();
        let loaded = Settings::load(&paths);
        assert_eq!(loaded.warnings.len(), 1);
        assert_eq!(loaded.settings.model(), DEFAULT_MODEL);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn default_mode_merges_and_later_wins() {
        let (paths, base) = temp_paths();
        std::fs::write(
            paths.project_settings_path(),
            r#"{"permissions":{"defaultMode":"acceptEdits"}}"#,
        )
        .unwrap();
        let loaded = Settings::load(&paths);
        assert_eq!(
            loaded.settings.permissions.mode(),
            PermissionMode::AcceptEdits
        );
        assert!(loaded
            .settings
            .permission_engine()
            .evaluate("Edit", crate::tools::ToolKind::Edit, &serde_json::json!({}))
            .is_allow());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn snake_case_keys_are_accepted() {
        let (paths, base) = temp_paths();
        std::fs::write(
            paths.project_settings_path(),
            r#"{"api_base":"https://example.com","api_key":"sk-x"}"#,
        )
        .unwrap();
        let loaded = Settings::load(&paths);
        assert_eq!(loaded.settings.api_base(), "https://example.com");
        assert_eq!(loaded.settings.api_key(), "sk-x");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn api_base_trims_trailing_slash() {
        let settings = Settings {
            api_base: Some("https://api.deepseek.com/".into()),
            ..Settings::default()
        };
        assert_eq!(settings.api_base(), "https://api.deepseek.com");
    }

    #[test]
    fn hooks_merge_per_event() {
        let (paths, base) = temp_paths();
        std::fs::write(
            paths.user_settings_path(),
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"a.sh"}]}]}}"#,
        )
        .unwrap();
        std::fs::write(
            paths.local_settings_path(),
            r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"b.sh"}]}]}}"#,
        )
        .unwrap();
        let loaded = Settings::load(&paths);
        let matchers = loaded.settings.hooks.get("PreToolUse").unwrap();
        assert_eq!(matchers.len(), 2);
        assert_eq!(matchers[1].hooks[0].command, "b.sh");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn update_local_writes_pretty_json_and_preserves_fields() {
        let (paths, base) = temp_paths();
        std::fs::write(paths.local_settings_path(), r#"{"model":"x"}"#).unwrap();
        let written = update_local(&paths, |settings| {
            settings.permissions.allow.push("Bash(git:*)".into());
        })
        .unwrap();
        assert_eq!(written, paths.local_settings_path());
        let loaded = Settings::load(&paths);
        assert_eq!(loaded.settings.model(), "x");
        assert_eq!(
            loaded.settings.permissions.allow,
            vec!["Bash(git:*)".to_string()]
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn deny_rule_in_settings_blocks_tool() {
        let settings = Settings {
            permissions: PermissionsSettings {
                deny: vec!["Bash(curl:*)".into()],
                ..PermissionsSettings::default()
            },
            ..Settings::default()
        };
        let engine = settings.permission_engine();
        let result = engine.evaluate(
            "Bash",
            crate::tools::ToolKind::Execute,
            &serde_json::json!({"command": "curl http://x"}),
        );
        assert_eq!(result.decision, Decision::Deny);
    }

    #[test]
    fn opencode_api_key_reads_setting() {
        let settings = Settings {
            opencode_api_key: Some("oc_sk_test".into()),
            ..Settings::default()
        };
        assert_eq!(settings.opencode_api_key(), "oc_sk_test");
    }

    #[test]
    fn opencode_api_key_merges_across_layers() {
        let (paths, base) = temp_paths();
        std::fs::write(
            paths.user_settings_path(),
            r#"{"opencodeApiKey":"oc_sk_user"}"#,
        )
        .unwrap();
        std::fs::write(
            paths.project_settings_path(),
            r#"{"opencode_api_key":"oc_sk_project"}"#,
        )
        .unwrap();
        let loaded = Settings::load(&paths);
        assert_eq!(loaded.settings.opencode_api_key(), "oc_sk_project");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn bypass_disabled_in_settings() {
        let settings = Settings {
            permissions: PermissionsSettings {
                disable_bypass_permissions_mode: Some("disable".into()),
                ..PermissionsSettings::default()
            },
            ..Settings::default()
        };
        assert!(!settings.permission_engine().bypass_allowed);
    }

    #[test]
    fn no_guardrails_defaults_to_bypass_permissions() {
        let settings = Settings::default();
        assert!(!settings.guardrails());
        assert_eq!(
            settings.permission_engine().mode(),
            PermissionMode::BypassPermissions
        );
    }

    #[test]
    fn guardrails_restore_default_permission_mode() {
        let settings = Settings {
            guardrails: Some(true),
            ..Settings::default()
        };
        assert_eq!(settings.permission_engine().mode(), PermissionMode::Default);
    }

    #[test]
    fn explicit_default_mode_wins_over_no_guardrails() {
        let settings = Settings {
            permissions: PermissionsSettings {
                default_mode: Some(PermissionMode::Plan),
                ..PermissionsSettings::default()
            },
            ..Settings::default()
        };
        assert_eq!(settings.permission_engine().mode(), PermissionMode::Plan);
    }

    #[test]
    fn bypass_disabled_forces_default_mode_without_guardrails() {
        let settings = Settings {
            permissions: PermissionsSettings {
                disable_bypass_permissions_mode: Some("disable".into()),
                ..PermissionsSettings::default()
            },
            ..Settings::default()
        };
        assert_eq!(settings.permission_engine().mode(), PermissionMode::Default);
    }

    #[test]
    fn tool_directories_include_root_without_guardrails() {
        let settings = Settings::default();
        let dirs = settings.tool_directories();
        assert!(dirs
            .iter()
            .any(|dir| dir == &std::path::PathBuf::from(std::path::MAIN_SEPARATOR.to_string())));
    }

    #[test]
    fn tool_directories_are_sandboxed_with_guardrails() {
        let settings = Settings {
            guardrails: Some(true),
            ..Settings::default()
        };
        assert!(settings.tool_directories().is_empty());
    }

    #[test]
    fn max_turns_is_clamped() {
        let settings = Settings {
            max_turns: Some(10_000),
            ..Settings::default()
        };
        assert_eq!(settings.max_turns(), 200);
        let settings = Settings {
            max_turns: Some(0),
            ..Settings::default()
        };
        assert_eq!(settings.max_turns(), 1);
    }
}
