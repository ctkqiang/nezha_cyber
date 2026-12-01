//! 配置路径解析 —— 对齐 Claude Code 的目录约定。
//!
//! | 作用 | 路径 |
//! | --- | --- |
//! | 用户级配置 | `~/.nezha/settings.json` |
//! | 项目级配置 | `.nezha/settings.json` |
//! | 本地覆盖 | `.nezha/settings.local.json` |
//! | 项目记忆 | `./NEZHA.md`（含各级父目录） |
//! | 用户记忆 | `~/.nezha/NEZHA.md` |
//! | 项目命令 | `.nezha/commands/*.md` |
//! | 用户命令 | `~/.nezha/commands/*.md` |
//! | 项目子智能体 | `.nezha/agents/*.md` |
//! | 用户子智能体 | `~/.nezha/agents/*.md` |
//! | 会话记录 | `~/.nezha/projects/<slug>/<session>.jsonl` |

use std::path::{Path, PathBuf};

/// 项目配置目录名（放在项目根目录下）。
pub const PROJECT_DIR: &str = ".nezha";
/// 用户配置目录名（放在 $HOME 下）。
pub const USER_DIR: &str = ".nezha";
/// 记忆文件名。
pub const MEMORY_FILE: &str = "NEZHA.md";
/// 本地覆盖配置文件名。
pub const LOCAL_SETTINGS_FILE: &str = "settings.local.json";
/// 项目/用户配置文件名。
pub const SETTINGS_FILE: &str = "settings.json";

/// 一次运行所涉及的路径集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigPaths {
    /// 当前工作目录（工具的默认根目录）。
    pub cwd: PathBuf,
    /// 用户级配置目录，默认 `~/.nezha`，可用 `NEZHA_HOME` 覆盖。
    pub home: PathBuf,
}

impl ConfigPaths {
    /// 以当前工作目录创建路径集合。
    pub fn discover() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self::with_cwd(cwd)
    }

    /// 指定工作目录创建路径集合（测试友好）。
    pub fn with_cwd(cwd: impl Into<PathBuf>) -> Self {
        let cwd = cwd.into();
        let home = std::env::var_os("NEZHA_HOME")
            .map(PathBuf::from)
            .or_else(|| user_home().map(|path| path.join(USER_DIR)))
            .unwrap_or_else(|| cwd.join(PROJECT_DIR));
        Self { cwd, home }
    }

    /// 用户级配置目录（`~/.nezha`）。
    pub fn user_dir(&self) -> &Path {
        &self.home
    }

    /// 项目配置目录（`<cwd>/.nezha`）。
    pub fn project_dir(&self) -> PathBuf {
        self.cwd.join(PROJECT_DIR)
    }

    pub fn user_settings_path(&self) -> PathBuf {
        self.home.join(SETTINGS_FILE)
    }

    pub fn project_settings_path(&self) -> PathBuf {
        self.project_dir().join(SETTINGS_FILE)
    }

    pub fn local_settings_path(&self) -> PathBuf {
        self.project_dir().join(LOCAL_SETTINGS_FILE)
    }

    pub fn user_commands_dir(&self) -> PathBuf {
        self.home.join("commands")
    }

    pub fn project_commands_dir(&self) -> PathBuf {
        self.project_dir().join("commands")
    }

    pub fn user_agents_dir(&self) -> PathBuf {
        self.home.join("agents")
    }

    pub fn project_agents_dir(&self) -> PathBuf {
        self.project_dir().join("agents")
    }

    /// 项目记忆文件（`./NEZHA.md`）。
    pub fn project_memory_path(&self) -> PathBuf {
        self.cwd.join(MEMORY_FILE)
    }

    /// 用户记忆文件（`~/.nezha/NEZHA.md`）。
    pub fn user_memory_path(&self) -> PathBuf {
        self.home.join(MEMORY_FILE)
    }

    /// 所有需要加载的记忆文件，顺序为：用户记忆 → 根目录 → 当前目录。
    ///
    /// 与 Claude Code 一致，父目录的 `NEZHA.md` 也会被读取，
    /// 这样 monorepo 根部的约定对子目录同样生效。
    pub fn memory_files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let user = self.user_memory_path();
        if user.is_file() {
            files.push(user);
        }

        let mut ancestors: Vec<PathBuf> = self
            .cwd
            .ancestors()
            .map(|dir| dir.join(MEMORY_FILE))
            .filter(|path| path.is_file())
            .collect();
        ancestors.reverse();
        for path in ancestors {
            if !files.contains(&path) {
                files.push(path);
            }
        }
        files
    }

    /// 会话记录根目录（`~/.nezha/projects`）。
    pub fn projects_dir(&self) -> PathBuf {
        self.home.join("projects")
    }

    /// 当前项目的会话目录（`~/.nezha/projects/<slug>`）。
    pub fn transcript_dir(&self) -> PathBuf {
        self.projects_dir().join(project_slug(&self.cwd))
    }
}

/// 把工作目录压成可做目录名的 slug（`/Users/a/b` → `-Users-a-b`）。
pub fn project_slug(cwd: &Path) -> String {
    let raw = cwd.to_string_lossy();
    let mut slug: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    if slug.chars().count() > 180 {
        slug = slug.chars().take(180).collect();
    }
    if slug.is_empty() {
        slug.push('-');
    }
    slug
}

/// 用户主目录：优先 `HOME`，其次 `USERPROFILE`（Windows）。
pub fn user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_replaces_separators() {
        assert_eq!(project_slug(Path::new("/Users/a/b")), "-Users-a-b");
        assert_eq!(project_slug(Path::new("/tmp/x y")), "-tmp-x-y");
    }

    #[test]
    fn project_paths_live_under_cwd() {
        let paths = ConfigPaths::with_cwd("/tmp/work");
        assert_eq!(paths.project_dir(), PathBuf::from("/tmp/work/.nezha"));
        assert_eq!(
            paths.project_settings_path(),
            PathBuf::from("/tmp/work/.nezha/settings.json")
        );
        assert_eq!(
            paths.local_settings_path(),
            PathBuf::from("/tmp/work/.nezha/settings.local.json")
        );
        assert_eq!(
            paths.project_memory_path(),
            PathBuf::from("/tmp/work/NEZHA.md")
        );
    }

    #[test]
    fn transcript_dir_uses_home_and_slug() {
        let mut paths = ConfigPaths::with_cwd("/tmp/work");
        paths.home = PathBuf::from("/home/nezha/.nezha");
        assert_eq!(
            paths.transcript_dir(),
            PathBuf::from("/home/nezha/.nezha/projects/-tmp-work")
        );
    }

    #[test]
    fn memory_files_are_empty_when_no_files_exist() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("nezha-paths-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = ConfigPaths::with_cwd(dir.join("nested"));
        std::fs::create_dir_all(&paths.cwd).unwrap();
        paths.home = dir.join("home");
        std::fs::create_dir_all(&paths.home).unwrap();
        assert!(paths.memory_files().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_files_order_user_then_root_then_cwd() {
        let base = std::env::temp_dir().join(format!("nezha-mem-{}", uuid::Uuid::new_v4()));
        let cwd = base.join("repo").join("crate");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(base.join("repo").join(MEMORY_FILE), "root").unwrap();
        std::fs::write(cwd.join(MEMORY_FILE), "crate").unwrap();
        let home = base.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(MEMORY_FILE), "user").unwrap();

        let mut paths = ConfigPaths::with_cwd(&cwd);
        paths.home = home;
        let files = paths.memory_files();
        let names: Vec<String> = files
            .iter()
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect();
        assert_eq!(names, vec!["user", "root", "crate"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn slug_never_empty() {
        assert_eq!(project_slug(Path::new("/")), "-");
    }
}
