//! 系统提示词构建 —— 身份 + 环境 + 记忆 + 工具说明。
//!
//! 与 Claude Code 一样，系统提示词由「Agent 人格 / 环境信息 / 项目记忆 /
//! 工具使用约定 / 输出格式」几段拼成，在每次请求时注入。

use std::path::Path;

use crate::agents::AgentDefinition;
use crate::process;
use std::time::Duration;

/// 构建系统提示词所需的上下文。
pub struct PromptContext<'a> {
    pub cwd: &'a Path,
    /// `NEZHA.md` 拼装好的段落。
    pub memory_section: Option<&'a str>,
    /// 可用工具名（已按 agent 过滤）。
    pub tool_names: &'a [&'a str],
    /// `/compact` 生成的摘要。
    pub session_summary: Option<&'a str>,
    pub model: &'a str,
    /// 是否为子智能体（会追加额外约束）。
    pub is_subagent: bool,
}

/// 组装完整系统提示词。
pub fn build(agent: &AgentDefinition, ctx: &PromptContext) -> String {
    let mut prompt = String::new();
    prompt.push_str(agent.prompt.trim());
    prompt.push_str("\n\n");

    prompt.push_str("# 运行环境\n\n");
    prompt.push_str(&format!("- 工作目录：{}\n", ctx.cwd.display()));
    prompt.push_str(&format!(
        "- 平台：{} {}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    prompt.push_str(&format!(
        "- 日期：{}\n",
        chrono::Local::now().format("%Y-%m-%d")
    ));
    prompt.push_str(&format!("- 模型：{}\n", ctx.model));
    if let Some(git) = git_section(ctx.cwd) {
        prompt.push_str(&git);
    }
    prompt.push('\n');

    if let Some(summary) = ctx
        .session_summary
        .filter(|summary| !summary.trim().is_empty())
    {
        prompt.push_str("# 会话摘要（早前对话已压缩）\n\n");
        prompt.push_str(summary.trim());
        prompt.push_str("\n\n");
    }

    if let Some(memory) = ctx
        .memory_section
        .filter(|memory| !memory.trim().is_empty())
    {
        prompt.push_str("# 项目记忆\n\n");
        prompt.push_str(memory.trim());
        prompt.push_str("\n\n");
    }

    if !ctx.tool_names.is_empty() {
        prompt.push_str("# 可用工具\n\n");
        prompt.push_str(&ctx.tool_names.join("、"));
        prompt.push_str(
            "\n\n工具调用规则：\n\
             - 优先使用专用工具（Read/Grep/Glob）而不是 `cat`、`grep` 等 shell 命令。\n\
             - 修改文件前先用 Read 确认内容；Edit 的 old_string 必须唯一。\n\
             - 工具调用会经过权限检查，被拒绝时不要原样重试，先说明原因或换方案。\n\
             - 路径默认相对于工作目录；不要访问工作目录以外的路径。\n",
        );
        prompt.push('\n');
    }

    prompt.push_str(
        "# 输出约定\n\n\
         - 使用中文回答，结论先行，代码/命令/路径保持原样。\n\
         - 不臆造文件内容或命令输出；不确定就调用工具确认。\n\
         - 引用代码位置时使用 `路径:行号`。\n\
         - 完成任务后简要说明改了什么、如何验证。\n",
    );

    if ctx.is_subagent {
        prompt.push_str(
            "\n# 子智能体约束\n\n\
             你是被派生的子智能体，只完成被指派的子任务，不要扩大范围，也不要询问用户。\n\
             最后用一段话给出结论与关键证据（路径、命令、输出），不要输出过程性闲聊。\n",
        );
    }
    prompt
}

/// Git 分支与状态（非 git 仓库时返回 None）。
fn git_section(cwd: &Path) -> Option<String> {
    let branch = process::run(
        "git",
        &["branch", "--show-current"],
        cwd,
        None,
        Duration::from_secs(2),
        None,
    )
    .ok()?;
    let branch = branch.stdout.trim();
    if branch.is_empty() {
        return None;
    }
    let status = process::run(
        "git",
        &["status", "--porcelain"],
        cwd,
        None,
        Duration::from_secs(2),
        None,
    )
    .ok()
    .map(|output| output.stdout)
    .unwrap_or_default();
    let changed = status.lines().count();
    let mut section = format!("- Git 分支：{branch}\n");
    if changed == 0 {
        section.push_str("- Git 状态：工作区干净\n");
    } else {
        section.push_str(&format!("- Git 状态：{changed} 个文件有改动\n"));
        let preview: Vec<&str> = status.lines().take(10).collect();
        for line in preview {
            section.push_str(&format!("  {line}\n"));
        }
    }
    Some(section)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{AgentDefinition, AgentSource};

    fn agent() -> AgentDefinition {
        AgentDefinition {
            name: "general-purpose".into(),
            display_name: "哪吒".into(),
            description: "测试".into(),
            prompt: "你是哪吒。".into(),
            tools: None,
            model: None,
            source: AgentSource::Builtin,
            path: None,
        }
    }

    fn ctx<'a>(memory: Option<&'a str>, tools: &'a [&'a str]) -> PromptContext<'a> {
        PromptContext {
            cwd: Path::new("/tmp"),
            memory_section: memory,
            tool_names: tools,
            session_summary: None,
            model: "deepseek-v4-pro",
            is_subagent: false,
        }
    }

    #[test]
    fn prompt_starts_with_agent_persona() {
        let prompt = build(&agent(), &ctx(None, &[]));
        assert!(prompt.starts_with("你是哪吒。"));
    }

    #[test]
    fn prompt_includes_environment() {
        let prompt = build(&agent(), &ctx(None, &[]));
        assert!(prompt.contains("# 运行环境"));
        assert!(prompt.contains("deepseek-v4-pro"));
        assert!(prompt.contains("工作目录"));
    }

    #[test]
    fn prompt_includes_memory() {
        let prompt = build(&agent(), &ctx(Some("先跑测试"), &[]));
        assert!(prompt.contains("项目记忆"));
        assert!(prompt.contains("先跑测试"));
    }

    #[test]
    fn prompt_lists_tools_and_rules() {
        let prompt = build(&agent(), &ctx(None, &["Read", "Bash"]));
        assert!(prompt.contains("Read、Bash"));
        assert!(prompt.contains("权限检查"));
    }

    #[test]
    fn prompt_always_has_output_convention() {
        let prompt = build(&agent(), &ctx(None, &[]));
        assert!(prompt.contains("输出约定"));
        assert!(prompt.contains("中文"));
    }

    #[test]
    fn subagent_gets_extra_constraints() {
        let mut context = ctx(None, &[]);
        context.is_subagent = true;
        let prompt = build(&agent(), &context);
        assert!(prompt.contains("子智能体约束"));
    }

    #[test]
    fn session_summary_is_included() {
        let mut context = ctx(None, &[]);
        context.session_summary = Some("已确认存在 SQL 注入");
        let prompt = build(&agent(), &context);
        assert!(prompt.contains("会话摘要"));
        assert!(prompt.contains("SQL 注入"));
    }

    #[test]
    fn empty_memory_is_skipped() {
        let prompt = build(&agent(), &ctx(Some("   "), &[]));
        assert!(!prompt.contains("# 项目记忆"));
    }
}
