//! 工具系统 —— 对齐 Claude Code 的工具模型。
//!
//! 每个工具实现 [`Tool`] trait：名字、说明、JSON Schema、权限类别与执行逻辑。
//! [`ToolRegistry`] 负责按名字分发，并生成发送给模型的 function 定义。
//!
//! 内置工具：
//!
//! | 工具 | 作用 | 权限类别 |
//! | --- | --- | --- |
//! | `Bash` | 执行 shell 命令 | Execute |
//! | `Read` | 读取文件（含 PDF） | ReadOnly |
//! | `Edit` | 精确字符串替换 | Edit |
//! | `Write` | 写入/覆写文件 | Edit |
//! | `Glob` | 按模式查找文件 | ReadOnly |
//! | `Grep` | 正则检索内容 | ReadOnly |
//! | `LS` | 列出目录 | ReadOnly |
//! | `WebFetch` | 抓取网页并转文本 | Network |
//! | `TodoWrite` | 维护任务清单 | Interaction |
//! | `Task` | 派生子智能体（由查询引擎执行） | Interaction |

pub mod bash;
pub mod diff;
pub mod edit;
pub mod glob_tool;
pub mod grep;
pub mod ls;
pub mod read;
pub mod task;
pub mod todo;
pub mod webfetch;
pub mod write;

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::types::{FunctionDefinition, Tool as ApiTool};

pub use todo::{TodoItem, TodoStatus};

/// 工具对系统产生的影响类别，权限判定据此决定是否询问。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    /// 只读：读取、检索、列目录。
    ReadOnly,
    /// 修改文件。
    Edit,
    /// 执行命令。
    Execute,
    /// 访问网络。
    Network,
    /// 与界面交互（任务清单、子智能体）。
    Interaction,
}

impl ToolKind {
    pub fn is_read_only(self) -> bool {
        self == ToolKind::ReadOnly
    }

    /// 描述，用于权限弹窗。
    pub fn label(self) -> &'static str {
        match self {
            ToolKind::ReadOnly => "读取",
            ToolKind::Edit => "修改文件",
            ToolKind::Execute => "执行命令",
            ToolKind::Network => "网络请求",
            ToolKind::Interaction => "交互",
        }
    }
}

/// 工具执行时的上下文。
#[derive(Clone)]
pub struct ToolContext {
    /// 工作目录（默认沙箱根）。
    pub cwd: PathBuf,
    /// 额外允许访问的目录。
    pub additional_dirs: Vec<PathBuf>,
    /// 会话 ID（钩子与审计使用）。
    pub session_id: String,
    /// 取消标志。
    pub cancel: Arc<AtomicBool>,
    /// 会话级任务清单（TodoWrite 写入，界面读取）。
    pub todos: Arc<Mutex<Vec<TodoItem>>>,
    /// 子智能体深度，0 表示根。
    pub depth: usize,
}

impl ToolContext {
    pub fn new(cwd: impl Into<PathBuf>, session_id: impl Into<String>) -> Self {
        Self {
            cwd: cwd.into(),
            additional_dirs: Vec::new(),
            session_id: session_id.into(),
            cancel: Arc::new(AtomicBool::new(false)),
            todos: Arc::new(Mutex::new(Vec::new())),
            depth: 0,
        }
    }

    /// 解析路径并做沙箱检查。
    pub fn resolve_path(&self, raw: &str) -> Result<PathBuf, ToolError> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(ToolError::InvalidInput("路径不能为空".into()));
        }
        let input = Path::new(raw);
        let absolute = if input.is_absolute() {
            input.to_path_buf()
        } else {
            self.cwd.join(input)
        };
        let normalized = normalize_path(&absolute);
        if self.is_allowed(&normalized) {
            Ok(normalized)
        } else {
            Err(ToolError::Denied(format!(
                "路径越界：{} 不在工作目录或额外目录中",
                normalized.display()
            )))
        }
    }

    fn is_allowed(&self, path: &Path) -> bool {
        if path.starts_with(normalize_path(&self.cwd)) {
            return true;
        }
        self.additional_dirs
            .iter()
            .any(|dir| path.starts_with(normalize_path(dir)))
    }

    /// 检查取消标志，工具可在循环中调用。
    pub fn check_cancel(&self) -> Result<(), ToolError> {
        if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            Err(ToolError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// 词法归一化路径：处理 `.` 与 `..`，不要求路径存在。
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    if result.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        result
    }
}

/// 工具执行结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// 回传给模型的内容。
    pub content: String,
    /// 是否按错误展示（UI 标红）。
    pub is_error: bool,
    /// 额外展示信息（diff 等），只用于界面，不回传模型。
    pub display: Option<ToolDisplay>,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            display: None,
        }
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            display: None,
        }
    }

    pub fn with_display(mut self, display: ToolDisplay) -> Self {
        self.display = Some(display);
        self
    }
}

/// 只用于界面展示的附加信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolDisplay {
    /// 统一 diff 文本（`+`/`-` 行）。
    Diff(String),
    /// 任务清单快照。
    Todos(Vec<TodoItem>),
    /// 执行失败（界面标红）。
    Error,
}

/// 工具错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    Denied(String),
    #[error("{0}")]
    Failed(String),
    #[error("已取消")]
    Cancelled,
}

impl ToolError {
    /// 转换为回传模型的文本。
    pub fn to_result(&self) -> ToolOutput {
        ToolOutput::error(self.to_string())
    }
}

/// 工具定义与执行接口。
pub trait Tool: Send + Sync {
    /// 工具名，必须与模型 function 名一致。
    fn name(&self) -> &'static str;
    /// 给模型的说明。
    fn description(&self) -> &'static str;
    /// 参数 JSON Schema。
    fn input_schema(&self) -> Value;
    /// 权限类别。
    fn kind(&self) -> ToolKind;
    /// 转录与权限弹窗中的一行摘要，例如 `Read(src/main.rs)`。
    fn summary(&self, input: &Value) -> String;
    /// 权限弹窗中的详细预览（命令、diff 等）。
    fn detail(&self, _input: &Value) -> Option<String> {
        None
    }
    /// 执行工具。
    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError>;
}

/// 工具注册表。
pub struct ToolRegistry {
    tools: Vec<Arc<dyn Tool>>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

impl ToolRegistry {
    /// 注册全部内置工具。
    pub fn builtin() -> Self {
        let tools: Vec<Arc<dyn Tool>> = vec![
            Arc::new(read::ReadTool),
            Arc::new(edit::EditTool),
            Arc::new(write::WriteTool),
            Arc::new(bash::BashTool),
            Arc::new(glob_tool::GlobTool),
            Arc::new(grep::GrepTool),
            Arc::new(ls::LsTool),
            Arc::new(webfetch::WebFetchTool),
            Arc::new(todo::TodoWriteTool),
            Arc::new(task::TaskTool),
        ];
        Self { tools }
    }

    /// 仅用于测试 / 自定义：按名字白名单构造。
    pub fn with_only(names: &[&str]) -> Self {
        let all = Self::builtin();
        let tools = all
            .tools
            .into_iter()
            .filter(|tool| names.contains(&tool.name()))
            .collect();
        Self { tools }
    }

    pub fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self.tools.iter().map(|tool| tool.name()).collect();
        names.sort_unstable();
        names
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools
            .iter()
            .find(|tool| tool.name().eq_ignore_ascii_case(name))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// 工具名列表（按固定顺序，用于提示词）。
    pub fn ordered_names(&self) -> Vec<&'static str> {
        self.tools.iter().map(|tool| tool.name()).collect()
    }

    /// 生成给模型的 function 定义。
    ///
    /// `allowed` 为 `None` 表示全部；否则只保留列表中的工具
    /// （支持 `*` 通配与大小写不敏感）。
    pub fn definitions(&self, allowed: Option<&[String]>) -> Vec<ApiTool> {
        self.tools
            .iter()
            .filter(|tool| is_tool_allowed(tool.name(), allowed))
            .map(|tool| ApiTool {
                tool_type: "function".into(),
                function: FunctionDefinition {
                    name: tool.name().to_string(),
                    description: tool.description().to_string(),
                    parameters: tool.input_schema(),
                },
            })
            .collect()
    }

    /// 过滤出允许的工具名。
    pub fn filtered_names(&self, allowed: Option<&[String]>) -> Vec<&'static str> {
        self.tools
            .iter()
            .filter(|tool| is_tool_allowed(tool.name(), allowed))
            .map(|tool| tool.name())
            .collect()
    }

    pub fn kind(&self, name: &str) -> ToolKind {
        self.get(name)
            .map(|tool| tool.kind())
            .unwrap_or(ToolKind::Execute)
    }

    /// 一行摘要。
    pub fn summary(&self, name: &str, input: &Value) -> String {
        self.get(name)
            .map(|tool| tool.summary(input))
            .unwrap_or_else(|| name.to_string())
    }

    /// 权限弹窗预览。
    pub fn detail(&self, name: &str, input: &Value) -> Option<String> {
        self.get(name).and_then(|tool| tool.detail(input))
    }

    /// 执行指定工具。
    pub fn execute(
        &self,
        name: &str,
        input: &Value,
        ctx: &ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        let tool = self
            .get(name)
            .ok_or_else(|| ToolError::InvalidInput(format!("未知工具：{name}")))?;
        ctx.check_cancel()?;
        tool.execute(input, ctx)
    }

    /// 工具说明（用于 `/tools` 与系统提示词）。
    pub fn describe(&self) -> Vec<(String, String, ToolKind)> {
        self.tools
            .iter()
            .map(|tool| {
                (
                    tool.name().to_string(),
                    tool.description().to_string(),
                    tool.kind(),
                )
            })
            .collect()
    }
}

/// 判断工具是否在白名单中。
///
/// `None` 表示不限制；`Some(["*"])` 也视为不限制；
/// `Some([])` 表示**一个工具都不允许**（例如 agent 与命令白名单的交集为空）。
pub fn is_tool_allowed(name: &str, allowed: Option<&[String]>) -> bool {
    let Some(allowed) = allowed else {
        return true;
    };
    allowed.iter().any(|item| {
        let item = item.trim();
        item == "*" || item.eq_ignore_ascii_case(name)
    })
}

/// 解析 agent 定义中的工具列表：`"Read, Grep, Bash"` / `["Read","Grep"]` / `"*"`。
pub fn parse_tool_list(raw: &str) -> Vec<String> {
    raw.split([',', ';'])
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// 任务清单状态（供 serde 使用）。
pub fn parse_todo_status(raw: &str) -> Option<TodoStatus> {
    match raw {
        "pending" => Some(TodoStatus::Pending),
        "in_progress" => Some(TodoStatus::InProgress),
        "completed" => Some(TodoStatus::Completed),
        _ => None,
    }
}

/// 工具输入的通用解析：取必填字符串字段。
pub fn required_str(input: &Value, key: &str) -> Result<String, ToolError> {
    input
        .get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .ok_or_else(|| ToolError::InvalidInput(format!("缺少参数 {key}")))
}

/// 工具输入的通用解析：取可选字符串字段。
pub fn optional_str(input: &Value, key: &str) -> Option<String> {
    input
        .get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// 工具输入的通用解析：取可选 usize 字段。
pub fn optional_usize(input: &Value, key: &str) -> Option<usize> {
    input.get(key).and_then(|value| {
        value
            .as_u64()
            .map(|number| number as usize)
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    })
}

/// 截断长文本，保留头尾。
pub fn truncate_middle(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let head: String = text.chars().take(max_chars * 6 / 10).collect();
    let tail: String = text
        .chars()
        .rev()
        .take(max_chars * 3 / 10)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!(
        "{head}\n\n... (已省略 {} 字符) ...\n\n{tail}",
        text.chars().count() - max_chars
    )
}

/// 任务清单序列化（钩子与 transcript 使用）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoSnapshot {
    pub content: String,
    pub status: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_removes_dot_and_parent() {
        assert_eq!(
            normalize_path(Path::new("/a/b/../c/./d")),
            PathBuf::from("/a/c/d")
        );
        assert_eq!(normalize_path(Path::new("a/../..")), PathBuf::from("."));
    }

    #[test]
    fn context_allows_paths_inside_cwd() {
        let ctx = ToolContext::new("/work/project", "s");
        let path = ctx.resolve_path("src/main.rs").unwrap();
        assert_eq!(path, PathBuf::from("/work/project/src/main.rs"));
    }

    #[test]
    fn context_denies_paths_outside_cwd() {
        let ctx = ToolContext::new("/work/project", "s");
        let error = ctx.resolve_path("../../etc/passwd").unwrap_err();
        assert!(matches!(error, ToolError::Denied(_)));
    }

    #[test]
    fn context_allows_additional_dirs() {
        let mut ctx = ToolContext::new("/work/project", "s");
        ctx.additional_dirs = vec![PathBuf::from("/opt/wordlists")];
        assert!(ctx.resolve_path("/opt/wordlists/rockyou.txt").is_ok());
        assert!(ctx.resolve_path("/opt/other/x").is_err());
    }

    #[test]
    fn context_rejects_empty_path() {
        let ctx = ToolContext::new("/work", "s");
        assert!(matches!(
            ctx.resolve_path(" ").unwrap_err(),
            ToolError::InvalidInput(_)
        ));
    }

    #[test]
    fn registry_contains_all_builtin_tools() {
        let registry = ToolRegistry::builtin();
        for name in [
            "Bash",
            "Read",
            "Edit",
            "Write",
            "Glob",
            "Grep",
            "LS",
            "WebFetch",
            "TodoWrite",
            "Task",
        ] {
            assert!(registry.contains(name), "missing tool {name}");
        }
        assert_eq!(registry.names().len(), 10);
    }

    #[test]
    fn registry_is_case_insensitive() {
        let registry = ToolRegistry::builtin();
        assert!(registry.contains("read"));
        assert_eq!(
            registry.summary("read", &json!({"file_path": "a.rs"})),
            "Read(a.rs)"
        );
    }

    #[test]
    fn definitions_filter_by_allowed_list() {
        let registry = ToolRegistry::builtin();
        let allowed = vec!["Read".to_string(), "Grep".to_string()];
        let definitions = registry.definitions(Some(&allowed));
        let names: Vec<_> = definitions
            .iter()
            .map(|tool| tool.function.name.clone())
            .collect();
        assert_eq!(names, vec!["Read", "Grep"]);
    }

    #[test]
    fn wildcard_allows_everything() {
        let registry = ToolRegistry::builtin();
        let allowed = vec!["*".to_string()];
        assert_eq!(registry.definitions(Some(&allowed)).len(), 10);
    }

    #[test]
    fn empty_allowed_list_allows_no_tools() {
        let registry = ToolRegistry::builtin();
        let allowed: Vec<String> = Vec::new();
        assert!(registry.definitions(Some(&allowed)).is_empty());
        assert!(registry.filtered_names(Some(&allowed)).is_empty());
    }

    #[test]
    fn empty_list_is_not_the_same_as_none() {
        assert!(!is_tool_allowed("Read", Some(&[])));
        assert!(is_tool_allowed("Read", None));
    }

    #[test]
    fn every_tool_has_valid_schema() {
        let registry = ToolRegistry::builtin();
        for tool in registry.ordered_names() {
            let definition = registry
                .definitions(None)
                .into_iter()
                .find(|item| item.function.name == tool)
                .unwrap();
            assert_eq!(
                definition.function.parameters["type"], "object",
                "{tool} schema must be object"
            );
            assert!(
                !definition.function.description.trim().is_empty(),
                "{tool} needs a description"
            );
        }
    }

    #[test]
    fn tool_names_are_pascal_case() {
        let registry = ToolRegistry::builtin();
        for name in registry.ordered_names() {
            assert!(
                name.chars()
                    .next()
                    .map(|ch| ch.is_uppercase())
                    .unwrap_or(false),
                "{name} should start uppercase"
            );
        }
    }

    #[test]
    fn parse_tool_list_handles_separators() {
        assert_eq!(
            parse_tool_list("Read, Grep;Bash"),
            vec!["Read".to_string(), "Grep".to_string(), "Bash".to_string()]
        );
        assert!(parse_tool_list("  ").is_empty());
    }

    #[test]
    fn truncate_middle_keeps_head_and_tail() {
        let text = "a".repeat(100);
        let truncated = truncate_middle(&text, 20);
        assert!(truncated.starts_with("aaaaaaaa"));
        assert!(truncated.contains("已省略"));
        assert_eq!(truncate_middle("short", 20), "short");
    }

    #[test]
    fn cancelled_context_fails_fast() {
        let ctx = ToolContext::new("/work", "s");
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let registry = ToolRegistry::builtin();
        assert!(matches!(
            registry.execute("LS", &json!({}), &ctx).unwrap_err(),
            ToolError::Cancelled
        ));
    }
}
