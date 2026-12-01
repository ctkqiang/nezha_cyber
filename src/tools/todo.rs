//! `TodoWrite` —— 维护会话任务清单。
//!
//! 对应 Claude Code 的 TodoWrite 工具：模型把多步任务写成清单，
//! 每次更新都会覆盖整个列表，界面据此显示进度。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::tools::{
    parse_todo_status, Tool, ToolContext, ToolDisplay, ToolError, ToolKind, ToolOutput,
};

/// 单条任务状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

impl TodoStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TodoStatus::Pending => "pending",
            TodoStatus::InProgress => "in_progress",
            TodoStatus::Completed => "completed",
        }
    }

    /// 中文展示名（界面用；`as_str` 保留给工具参数）。
    pub fn label(self) -> &'static str {
        match self {
            TodoStatus::Pending => "待办",
            TodoStatus::InProgress => "进行中",
            TodoStatus::Completed => "已完成",
        }
    }

    /// 界面中的勾选框。
    pub fn symbol(self) -> &'static str {
        match self {
            TodoStatus::Pending => "☐",
            TodoStatus::InProgress => "◐",
            TodoStatus::Completed => "☒",
        }
    }

    pub fn is_done(self) -> bool {
        self == TodoStatus::Completed
    }
}

/// 单条任务。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub content: String,
    pub status: TodoStatus,
    /// 进行中时的展示文案（如「正在扫描端口」）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_form: Option<String>,
}

impl TodoItem {
    /// 界面展示文案：进行中优先用 activeForm。
    pub fn display(&self) -> &str {
        match self.status {
            TodoStatus::InProgress => self
                .active_form
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(&self.content),
            _ => &self.content,
        }
    }
}

/// 任务清单快照（界面共享）。
pub type TodoList = Vec<TodoItem>;

pub struct TodoWriteTool;

impl Tool for TodoWriteTool {
    fn name(&self) -> &'static str {
        "TodoWrite"
    }

    fn description(&self) -> &'static str {
        "创建或更新本次会话的任务清单，用来跟踪多步任务进度。每次调用都会整体替换列表；同一时刻最多一条 in_progress。简单的一次性问题不要使用。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "todos": {
                    "type": "array",
                    "description": "完整任务清单（覆盖旧列表）",
                    "items": {
                        "type": "object",
                        "properties": {
                            "content": {
                                "type": "string",
                                "description": "任务描述（命令式，如「扫描暴露端口」）"
                            },
                            "status": {
                                "type": "string",
                                "enum": ["pending", "in_progress", "completed"],
                                "description": "任务状态"
                            },
                            "active_form": {
                                "type": "string",
                                "description": "进行中时的展示文案（可选）"
                            }
                        },
                        "required": ["content", "status"]
                    }
                }
            },
            "required": ["todos"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Interaction
    }

    fn summary(&self, _input: &Value) -> String {
        "更新任务清单".to_string()
    }

    fn execute(&self, input: &Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let raw = input
            .get("todos")
            .and_then(|value| value.as_array())
            .ok_or_else(|| ToolError::InvalidInput("todos 必须是数组".into()))?;
        if raw.len() > 50 {
            return Err(ToolError::InvalidInput("任务清单最多 50 条".into()));
        }

        let mut todos: TodoList = Vec::new();
        let mut in_progress = 0;
        for (index, item) in raw.iter().enumerate() {
            let content = item
                .get("content")
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    ToolError::InvalidInput(format!("第 {} 条任务缺少 content", index + 1))
                })?;
            let status_raw = item
                .get("status")
                .and_then(|value| value.as_str())
                .unwrap_or("pending");
            let status = parse_todo_status(status_raw).ok_or_else(|| {
                ToolError::InvalidInput(format!("第 {} 条任务状态无效：{status_raw}", index + 1))
            })?;
            if status == TodoStatus::InProgress {
                in_progress += 1;
            }
            todos.push(TodoItem {
                content,
                status,
                active_form: item
                    .get("active_form")
                    .and_then(|value| value.as_str())
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty()),
            });
        }
        if in_progress > 1 {
            return Err(ToolError::InvalidInput(
                "同一时刻只能有一条 in_progress 任务".into(),
            ));
        }

        {
            let mut shared = ctx
                .todos
                .lock()
                .map_err(|_| ToolError::Failed("任务清单锁被污染".into()))?;
            *shared = todos.clone();
        }

        let mut out = String::new();
        for todo in &todos {
            out.push_str(&format!("{} {}\n", todo.status.symbol(), todo.display()));
        }
        let done = todos.iter().filter(|todo| todo.status.is_done()).count();
        if !todos.is_empty() && done == todos.len() {
            out.push_str("\n全部任务已完成 ✓");
        }
        Ok(ToolOutput::ok(out).with_display(ToolDisplay::Todos(todos)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ToolContext {
        ToolContext::new("/tmp", "s")
    }

    #[test]
    fn writes_todos_to_shared_state() {
        let ctx = ctx();
        TodoWriteTool
            .execute(
                &json!({"todos": [
                    {"content": "扫描端口", "status": "in_progress", "active_form": "正在扫描端口"},
                    {"content": "写报告", "status": "pending"}
                ]}),
                &ctx,
            )
            .unwrap();
        let todos = ctx.todos.lock().unwrap().clone();
        assert_eq!(todos.len(), 2);
        assert_eq!(todos[0].display(), "正在扫描端口");
        assert_eq!(todos[1].status, TodoStatus::Pending);
    }

    #[test]
    fn replaces_previous_list() {
        let ctx = ctx();
        TodoWriteTool
            .execute(
                &json!({"todos": [{"content": "a", "status": "pending"}]}),
                &ctx,
            )
            .unwrap();
        TodoWriteTool
            .execute(
                &json!({"todos": [{"content": "b", "status": "completed"}]}),
                &ctx,
            )
            .unwrap();
        let todos = ctx.todos.lock().unwrap().clone();
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].content, "b");
    }

    #[test]
    fn rejects_two_in_progress() {
        let ctx = ctx();
        let error = TodoWriteTool
            .execute(
                &json!({"todos": [
                    {"content": "a", "status": "in_progress"},
                    {"content": "b", "status": "in_progress"}
                ]}),
                &ctx,
            )
            .unwrap_err();
        assert!(error.to_string().contains("in_progress"));
    }

    #[test]
    fn rejects_unknown_status() {
        let ctx = ctx();
        assert!(TodoWriteTool
            .execute(
                &json!({"todos": [{"content": "a", "status": "done"}]}),
                &ctx
            )
            .is_err());
    }

    #[test]
    fn rejects_missing_content() {
        let ctx = ctx();
        assert!(TodoWriteTool
            .execute(&json!({"todos": [{"status": "pending"}]}), &ctx)
            .is_err());
    }

    #[test]
    fn completion_message_shown_when_all_done() {
        let ctx = ctx();
        let out = TodoWriteTool
            .execute(
                &json!({"todos": [{"content": "a", "status": "completed"}]}),
                &ctx,
            )
            .unwrap();
        assert!(out.content.contains("全部任务已完成"));
        assert!(matches!(out.display, Some(ToolDisplay::Todos(_))));
    }

    #[test]
    fn summary_is_update_todos() {
        assert_eq!(TodoWriteTool.summary(&json!({})), "更新任务清单");
    }

    #[test]
    fn status_symbols() {
        assert_eq!(TodoStatus::Pending.symbol(), "☐");
        assert_eq!(TodoStatus::InProgress.symbol(), "◐");
        assert_eq!(TodoStatus::Completed.symbol(), "☒");
    }
}
