//! `Task` —— 派生子智能体。
//!
//! 工具本身只负责声明 schema 与摘要；真正的子智能体循环由
//! [`crate::query`] 拦截 `Task` 调用后执行，因为只有查询引擎持有
//! 模型客户端、权限引擎与会话上下文。

use serde_json::{json, Value};

use crate::tools::{
    optional_str, required_str, Tool, ToolContext, ToolError, ToolKind, ToolOutput,
};

pub struct TaskTool;

impl Tool for TaskTool {
    fn name(&self) -> &'static str {
        "Task"
    }

    fn description(&self) -> &'static str {
        "派生一个子智能体去独立完成一段探索或实现任务，返回它的最终结论。适合并行的代码检索、大范围调研、独立验证。subagent_type 可选 general-purpose / redteam-lead / code-auditor / threat-intel / exploit-dev；prompt 必须自包含，子智能体看不到当前对话。"
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "description": {
                    "type": "string",
                    "description": "3-5 个词的任务摘要，展示在界面上"
                },
                "prompt": {
                    "type": "string",
                    "description": "给子智能体的完整任务说明（自包含）"
                },
                "subagent_type": {
                    "type": "string",
                    "description": "子智能体类型，默认 general-purpose"
                }
            },
            "required": ["description", "prompt"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Interaction
    }

    fn summary(&self, input: &Value) -> String {
        let description = optional_str(input, "description")
            .or_else(|| optional_str(input, "subagent_type"))
            .unwrap_or_else(|| "subagent".into());
        format!("Task({description})")
    }

    fn execute(&self, input: &Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        // 保证必填参数存在，避免模型发空任务。
        required_str(input, "prompt")?;
        Err(ToolError::Failed(
            "Task 必须由查询引擎执行（工具层不直接运行子智能体）".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_uses_description() {
        assert_eq!(
            TaskTool.summary(&json!({"description": "调研认证流程"})),
            "Task(调研认证流程)"
        );
    }

    #[test]
    fn execute_without_engine_fails_cleanly() {
        let ctx = ToolContext::new("/tmp", "s");
        let error = TaskTool
            .execute(&json!({"prompt": "do it"}), &ctx)
            .unwrap_err();
        assert!(error.to_string().contains("查询引擎"));
    }

    #[test]
    fn missing_prompt_is_invalid_input() {
        let ctx = ToolContext::new("/tmp", "s");
        assert!(matches!(
            TaskTool.execute(&json!({}), &ctx).unwrap_err(),
            ToolError::InvalidInput(_)
        ));
    }
}
