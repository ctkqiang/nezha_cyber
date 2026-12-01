//! 配置层：路径、settings.json 与 `NEZHA.md` 记忆。

pub mod memory;
pub mod paths;
pub mod settings;

pub use memory::{build_section, init_project_memory, load as load_memory, MemoryFile};
pub use paths::{project_slug, ConfigPaths, MEMORY_FILE, PROJECT_DIR, USER_DIR};
pub use settings::{
    update_local, HookCommand, HookMatcher, LoadedSettings, PermissionsSettings, Settings,
    DEFAULT_API_BASE, DEFAULT_MAX_TURNS, DEFAULT_MODEL, DEFAULT_THEME,
};

/// 一次运行所需的完整配置。
#[derive(Debug, Clone)]
pub struct Config {
    pub paths: ConfigPaths,
    pub settings: Settings,
    /// 实际加载到的配置文件（按覆盖顺序）。
    pub sources: Vec<std::path::PathBuf>,
    /// 加载过程中的警告（JSON 损坏、权限不足等）。
    pub warnings: Vec<String>,
}

impl Config {
    /// 以当前目录发现并加载配置。
    pub fn load() -> Self {
        Self::load_from(ConfigPaths::discover())
    }

    /// 以指定路径加载配置（测试友好）。
    pub fn load_from(paths: ConfigPaths) -> Self {
        let loaded: LoadedSettings = Settings::load(&paths);
        Self {
            paths,
            settings: loaded.settings,
            sources: loaded.sources,
            warnings: loaded.warnings,
        }
    }

    pub fn cwd(&self) -> &std::path::Path {
        &self.paths.cwd
    }

    pub fn api_base(&self) -> String {
        self.settings.api_base()
    }

    pub fn api_key(&self) -> String {
        self.settings.api_key()
    }

    pub fn model(&self) -> String {
        self.settings.model()
    }

    pub fn theme(&self) -> String {
        self.settings.theme()
    }

    pub fn permission_engine(&self) -> crate::permissions::PermissionEngine {
        self.settings.permission_engine()
    }

    /// 记忆文件内容。
    pub fn memory_files(&self) -> Vec<MemoryFile> {
        memory::load(&self.paths)
    }

    /// 记录一条警告。
    pub fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_loads_defaults_for_empty_dir() {
        let dir = std::env::temp_dir().join(format!("nezha-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let config = Config::load_from(paths);
        assert_eq!(config.model(), DEFAULT_MODEL);
        assert_eq!(config.theme(), DEFAULT_THEME);
        assert!(config.sources.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_warns_on_broken_json() {
        let dir = std::env::temp_dir().join(format!("nezha-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(".nezha")).unwrap();
        std::fs::write(dir.join(".nezha/settings.json"), "{").unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let config = Config::load_from(paths);
        assert_eq!(config.warnings.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
