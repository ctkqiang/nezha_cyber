//! 项目记忆（`NEZHA.md`）—— 对应 Claude Code 的 `CLAUDE.md`。
//!
//! 记忆文件会在每次请求时注入系统提示词，用来告诉 Agent：
//! 这个项目是什么、怎么构建、有哪些约定、哪些命令不能跑。

use std::path::{Path, PathBuf};

use crate::config::paths::ConfigPaths;

/// 一个已加载的记忆文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryFile {
    pub path: PathBuf,
    pub content: String,
}

impl MemoryFile {
    /// 展示用路径（尽量相对 cwd）。
    pub fn display_path(&self, cwd: &Path) -> String {
        self.path
            .strip_prefix(cwd)
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| self.path.display().to_string())
    }
}

/// 加载所有记忆文件（用户级 → 祖先目录 → 当前目录）。
pub fn load(paths: &ConfigPaths) -> Vec<MemoryFile> {
    paths
        .memory_files()
        .into_iter()
        .filter_map(|path| {
            let content = std::fs::read_to_string(&path).ok()?;
            if content.trim().is_empty() {
                None
            } else {
                Some(MemoryFile { path, content })
            }
        })
        .collect()
}

/// 把记忆拼成系统提示词中的一段。
pub fn build_section(files: &[MemoryFile], cwd: &Path) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let mut out = String::from(
        "以下 NEZHA.md 是本项目/用户提供的长期约定，除非用户明确要求，否则必须遵守：\n",
    );
    for file in files {
        out.push_str(&format!(
            "\n---\n### {}\n\n{}\n",
            file.display_path(cwd),
            file.content.trim()
        ));
    }
    Some(out)
}

/// 追加一段内容到记忆文件（不存在则创建并写入标题）。
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut content = std::fs::read_to_string(path).unwrap_or_default();
    if content.trim().is_empty() {
        content.push_str("# NEZHA.md\n\n");
    }
    if !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&format!("\n- {}\n", text));
    std::fs::write(path, content)
}

/// 项目技术栈探测结果，供 `/init` 生成初始记忆。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectFacts {
    pub name: String,
    pub description: String,
    pub language: Option<String>,
    pub build_command: Option<String>,
    pub test_command: Option<String>,
    pub run_command: Option<String>,
    pub entries: Vec<String>,
}

/// 扫描仓库，推断语言、构建/测试命令与顶层结构。
pub fn detect_project(cwd: &Path) -> ProjectFacts {
    let mut facts = ProjectFacts {
        name: cwd
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "project".to_string()),
        ..ProjectFacts::default()
    };

    let cargo = cwd.join("Cargo.toml");
    let package = cwd.join("package.json");
    let pyproject = cwd.join("pyproject.toml");
    let requirements = cwd.join("requirements.txt");
    let go_mod = cwd.join("go.mod");

    if cargo.is_file() {
        facts.language = Some("Rust".into());
        facts.build_command = Some("cargo build".into());
        facts.test_command = Some("cargo test".into());
        facts.run_command = Some("cargo run".into());
        if let Ok(text) = std::fs::read_to_string(&cargo) {
            for key in ["name", "description"] {
                if let Some(value) = toml_value(&text, key) {
                    if key == "name" {
                        facts.name = value.clone();
                    }
                    if key == "description" {
                        facts.description = value;
                    }
                }
            }
        }
    } else if package.is_file() {
        facts.language = Some("JavaScript/TypeScript".into());
        facts.build_command = Some("npm run build".into());
        facts.test_command = Some("npm test".into());
        facts.run_command = Some("npm start".into());
        if let Ok(text) = std::fs::read_to_string(&package) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(name) = value.get("name").and_then(|v| v.as_str()) {
                    facts.name = name.to_string();
                }
                if let Some(description) = value.get("description").and_then(|v| v.as_str()) {
                    facts.description = description.to_string();
                }
            }
        }
    } else if pyproject.is_file() || requirements.is_file() {
        facts.language = Some("Python".into());
        facts.build_command = Some("python -m pip install -e .".into());
        facts.test_command = Some("pytest".into());
        facts.run_command = Some("python -m <module>".into());
        if pyproject.is_file() {
            if let Ok(text) = std::fs::read_to_string(&pyproject) {
                facts.name = toml_value(&text, "name").unwrap_or(facts.name);
                facts.description = toml_value(&text, "description").unwrap_or_default();
            }
        }
    } else if go_mod.is_file() {
        facts.language = Some("Go".into());
        facts.build_command = Some("go build ./...".into());
        facts.test_command = Some("go test ./...".into());
        facts.run_command = Some("go run .".into());
        if let Ok(text) = std::fs::read_to_string(&go_mod) {
            if let Some(line) = text.lines().find(|line| line.starts_with("module ")) {
                facts.name = line.trim_start_matches("module ").trim().to_string();
            }
        }
    }

    facts.entries = top_level_entries(cwd, 20);
    facts
}

fn top_level_entries(cwd: &Path, limit: usize) -> Vec<String> {
    let mut entries: Vec<String> = std::fs::read_dir(cwd)
        .map(|dir| {
            dir.filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name == "target" || name == "node_modules" {
                    return None;
                }
                Some(if entry.path().is_dir() {
                    format!("{name}/")
                } else {
                    name
                })
            })
            .collect()
        })
        .unwrap_or_default();
    entries.sort();
    entries.truncate(limit);
    entries
}

/// 极简 TOML 取值：只处理 `key = "value"` 形式的顶格键。
fn toml_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (candidate, value) = line.split_once('=')?;
        if candidate.trim() != key {
            return None;
        }
        let value = value.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    })
}

/// 生成初始 `NEZHA.md`，已存在时不覆盖。
pub fn init_project_memory(paths: &ConfigPaths) -> Result<(PathBuf, bool), String> {
    let path = paths.project_memory_path();
    if path.exists() {
        return Ok((path, false));
    }
    let facts = detect_project(&paths.cwd);
    let mut out = String::from(
        "# NEZHA.md\n\n本文件为 Nezha（nezha）提供项目上下文，请与代码一起提交到版本库。\n",
    );
    out.push_str(&format!("\n## 项目\n\n- 名称：{}\n", facts.name));
    if !facts.description.is_empty() {
        out.push_str(&format!("- 简介：{}\n", facts.description));
    }
    if let Some(language) = &facts.language {
        out.push_str(&format!("- 语言：{language}\n"));
    }

    out.push_str("\n## 常用命令\n\n");
    for (label, command) in [
        ("构建", facts.build_command.as_deref()),
        ("测试", facts.test_command.as_deref()),
        ("运行", facts.run_command.as_deref()),
    ] {
        if let Some(command) = command {
            out.push_str(&format!("- {label}：`{command}`\n"));
        }
    }

    if !facts.entries.is_empty() {
        out.push_str("\n## 顶层结构\n\n");
        for entry in &facts.entries {
            out.push_str(&format!("- `{entry}`\n"));
        }
    }

    out.push_str(
        "\n## 约定\n\n\
         - 修改代码后运行测试，保持构建通过。\n\
         - 敏感信息（API Key、令牌、客户数据）不要写入仓库或报告。\n",
    );

    std::fs::write(&path, out).map_err(|error| error.to_string())?;
    Ok((path, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::paths::MEMORY_FILE;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nezha-memory-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn append_creates_file_with_header() {
        let dir = temp_dir();
        let path = dir.join("NEZHA.md");
        append(&path, "用中文回答").unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.starts_with("# NEZHA.md"));
        assert!(content.contains("- 用中文回答"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn append_is_idempotent_for_empty_text() {
        let dir = temp_dir();
        let path = dir.join("NEZHA.md");
        append(&path, "   ").unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_skips_empty_files() {
        let dir = temp_dir();
        std::fs::write(dir.join(MEMORY_FILE), "  \n").unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        assert!(load(&paths).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn build_section_lists_paths() {
        let dir = temp_dir();
        let file = MemoryFile {
            path: dir.join("NEZHA.md"),
            content: "先跑测试".into(),
        };
        let section = build_section(&[file], &dir).unwrap();
        assert!(section.contains("NEZHA.md"));
        assert!(section.contains("先跑测试"));
        assert!(build_section(&[], &dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detect_rust_project_commands() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\ndescription = \"示例项目\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        let facts = detect_project(&dir);
        assert_eq!(facts.language.as_deref(), Some("Rust"));
        assert_eq!(facts.name, "demo");
        assert_eq!(facts.description, "示例项目");
        assert_eq!(facts.test_command.as_deref(), Some("cargo test"));
        assert!(facts.entries.contains(&"src/".to_string()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detect_node_project() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"web","description":"前端"}"#,
        )
        .unwrap();
        let facts = detect_project(&dir);
        assert_eq!(facts.language.as_deref(), Some("JavaScript/TypeScript"));
        assert_eq!(facts.name, "web");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detect_python_project() {
        let dir = temp_dir();
        std::fs::write(dir.join("requirements.txt"), "pytest\n").unwrap();
        let facts = detect_project(&dir);
        assert_eq!(facts.language.as_deref(), Some("Python"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn detect_go_project_uses_module_name() {
        let dir = temp_dir();
        std::fs::write(dir.join("go.mod"), "module example.com/scan\n\ngo 1.22\n").unwrap();
        let facts = detect_project(&dir);
        assert_eq!(facts.language.as_deref(), Some("Go"));
        assert_eq!(facts.name, "example.com/scan");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn init_writes_file_and_does_not_overwrite() {
        let dir = temp_dir();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let (path, created) = init_project_memory(&paths).unwrap();
        assert!(created);
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("cargo test"));
        let (_, created_again) = init_project_memory(&paths).unwrap();
        assert!(!created_again);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_project_still_gets_memory() {
        let dir = temp_dir();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let (path, created) = init_project_memory(&paths).unwrap();
        assert!(created && path.exists());
        assert!(std::fs::read_to_string(&path).unwrap().contains("## 项目"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
