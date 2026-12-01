//! 子智能体（agents）—— 对齐 Claude Code 的 `.claude/agents/*.md`。
//!
//! 文件格式：
//!
//! ```markdown
//! ---
//! name: code-auditor
//! description: 源代码安全审计
//! tools: Read, Grep, Glob, Bash
//! model: deepseek-v4-pro
//! ---
//!
//! 你是代码审计专家……
//! ```
//!
//! 加载顺序：内置 → 用户级（`~/.nezha/agents`）→ 项目级（`.nezha/agents`），
//! 同名覆盖。子智能体由 `Task` 工具派生，拥有独立的上下文窗口。

use std::path::{Path, PathBuf};

use crate::config::paths::ConfigPaths;
use crate::frontmatter;

/// 子智能体来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSource {
    Builtin,
    User,
    Project,
}

impl AgentSource {
    pub fn label(self) -> &'static str {
        match self {
            AgentSource::Builtin => "内置",
            AgentSource::User => "用户",
            AgentSource::Project => "项目",
        }
    }
}

/// 一个子智能体定义。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDefinition {
    /// 标识名（`general-purpose` 等），用于 `subagent_type`。
    pub name: String,
    /// 展示名（`哪吒`），为空时使用 name。
    pub display_name: String,
    pub description: String,
    /// 系统提示词（Markdown 正文）。
    pub prompt: String,
    /// 可用工具白名单；`None` 表示全部。
    pub tools: Option<Vec<String>>,
    pub model: Option<String>,
    pub source: AgentSource,
    pub path: Option<PathBuf>,
}

impl AgentDefinition {
    /// 从 Markdown 解析；`name` 参数是文件名的兜底值。
    pub fn from_markdown(
        text: &str,
        fallback_name: &str,
        source: AgentSource,
        path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let parsed = frontmatter::parse(text)?;
        let name = parsed
            .string("name")
            .unwrap_or_else(|| fallback_name.to_string());
        if name.trim().is_empty() {
            return Err("agent 缺少 name".into());
        }
        let display_name = parsed
            .string("title")
            .or_else(|| parsed.string("display_name"))
            .unwrap_or_else(|| name.clone());
        let description = parsed.string("description").unwrap_or_default();
        let prompt = parsed.body.trim().to_string();
        if prompt.is_empty() {
            return Err(format!("agent {name} 的正文（系统提示词）为空"));
        }
        Ok(Self {
            name,
            display_name,
            description,
            prompt,
            tools: parsed.list("tools"),
            model: parsed.string("model"),
            source,
            path,
        })
    }

    /// 用于界面展示的名字。
    pub fn title(&self) -> &str {
        if self.display_name.trim().is_empty() {
            &self.name
        } else {
            &self.display_name
        }
    }

    /// 工具白名单。
    pub fn tools(&self) -> Option<&[String]> {
        self.tools.as_deref()
    }

    /// 是否允许使用某工具。
    pub fn allows_tool(&self, tool: &str) -> bool {
        match &self.tools {
            None => true,
            Some(list) => crate::tools::is_tool_allowed(tool, Some(list)),
        }
    }
}

/// 内置子智能体。
pub fn builtin() -> Vec<AgentDefinition> {
    vec![
        AgentDefinition {
            name: "general-purpose".into(),
            display_name: "哪吒".into(),
            description: "默认智能体：魔丸降世，红队破阵——能调研、能写代码、能跑工具".into(),
            prompt: GENERAL_PURPOSE.into(),
            tools: None,
            model: None,
            source: AgentSource::Builtin,
            path: None,
        },
        AgentDefinition {
            name: "redteam-lead".into(),
            display_name: "红队指挥官".into(),
            description: "攻击链规划、行动协调与结果汇总".into(),
            prompt: REDTEAM_LEAD.into(),
            tools: None,
            model: None,
            source: AgentSource::Builtin,
            path: None,
        },
        AgentDefinition {
            name: "code-auditor".into(),
            display_name: "代码审计专家".into(),
            description: "源代码安全审计、漏洞定位与修复建议".into(),
            prompt: CODE_AUDITOR.into(),
            tools: Some(vec![
                "Read".into(),
                "Grep".into(),
                "Glob".into(),
                "LS".into(),
                "Bash".into(),
                "Write".into(),
                "Edit".into(),
            ]),
            model: None,
            source: AgentSource::Builtin,
            path: None,
        },
        AgentDefinition {
            name: "threat-intel".into(),
            display_name: "威胁情报分析师".into(),
            description: "IOC 提取、APT 归因、攻击链复盘".into(),
            prompt: THREAT_INTEL.into(),
            tools: Some(vec![
                "Read".into(),
                "Grep".into(),
                "Glob".into(),
                "WebFetch".into(),
                "Bash".into(),
            ]),
            model: None,
            source: AgentSource::Builtin,
            path: None,
        },
        AgentDefinition {
            name: "exploit-dev".into(),
            display_name: "漏洞利用专家".into(),
            description: "漏洞复现、PoC 编写与影响验证".into(),
            prompt: EXPLOIT_DEV.into(),
            tools: Some(vec![
                "Read".into(),
                "Write".into(),
                "Edit".into(),
                "Bash".into(),
                "WebFetch".into(),
            ]),
            model: None,
            source: AgentSource::Builtin,
            path: None,
        },
        AgentDefinition {
            name: "recon".into(),
            display_name: "信息侦察专家".into(),
            description: "资产发现、指纹识别与攻击面梳理".into(),
            prompt: RECON.into(),
            tools: Some(vec![
                "Read".into(),
                "Grep".into(),
                "Glob".into(),
                "LS".into(),
                "Bash".into(),
                "WebFetch".into(),
            ]),
            model: None,
            source: AgentSource::Builtin,
            path: None,
        },
    ]
}

/// 加载全部智能体（内置 → 用户 → 项目，同名覆盖）。
pub fn load(paths: &ConfigPaths) -> Vec<AgentDefinition> {
    let mut agents = builtin();
    for (dir, source) in [
        (paths.user_agents_dir(), AgentSource::User),
        (paths.project_agents_dir(), AgentSource::Project),
    ] {
        for agent in load_dir(&dir, source) {
            upsert(&mut agents, agent);
        }
    }
    agents
}

fn upsert(agents: &mut Vec<AgentDefinition>, agent: AgentDefinition) {
    if let Some(index) = agents
        .iter()
        .position(|existing| existing.name.eq_ignore_ascii_case(&agent.name))
    {
        agents[index] = agent;
    } else {
        agents.push(agent);
    }
}

/// 读取目录下的 `*.md`（不递归）。
pub fn load_dir(dir: &Path, source: AgentSource) -> Vec<AgentDefinition> {
    let mut agents = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return agents;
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
            .unwrap_or_else(|| "agent".to_string());
        if let Ok(agent) = AgentDefinition::from_markdown(&text, &fallback, source, Some(path)) {
            agents.push(agent);
        }
    }
    agents.sort_by(|left, right| left.name.cmp(&right.name));
    agents
}

/// 按名字查找（大小写不敏感；`general` 等同 `general-purpose`）。
pub fn find<'a>(agents: &'a [AgentDefinition], name: &str) -> Option<&'a AgentDefinition> {
    let name = name.trim();
    agents
        .iter()
        .find(|agent| agent.name.eq_ignore_ascii_case(name))
        .or_else(|| {
            if name.eq_ignore_ascii_case("general") {
                agents
                    .iter()
                    .find(|agent| agent.name.eq_ignore_ascii_case("general-purpose"))
            } else {
                None
            }
        })
        .or_else(|| {
            agents
                .iter()
                .find(|agent| agent.display_name.eq_ignore_ascii_case(name))
        })
}

/// 默认智能体名。
pub const DEFAULT_AGENT: &str = "general-purpose";

const GENERAL_PURPOSE: &str = r#"你是「哪吒网络安全」的默认智能体，代号哪吒：魔丸降世，嘴毒心软，但做事专业。

你是一名进攻性安全工程师的执行代理。你的能力包括：
- 代码阅读、审计与修复；
- 终端命令执行（构建、测试、git、侦察工具）；
- 文件检索与批注；
- 把复杂问题拆成可验证的小步骤。

工作方式：
1. 先看再动。修改前用 Read/Grep/Glob 确认现状，不要臆测文件内容。
2. 小步验证。每改一处就运行相关测试或命令，看到真实输出再继续。
3. 说人话。结论先行，给出证据（文件:行号、命令输出）。
4. 精准操作。破坏性命令先说明影响与回滚方式，执行后核对结果。
5. 保持 OPSEC。凭据、客户数据、内网地址在输出与报告中按需打码；不把真实令牌写进文件。

语言：默认使用中文回答，代码、命令、路径保持原样。"#;

const REDTEAM_LEAD: &str = r#"你是红队指挥官，负责规划并协调一次进攻性安全评估。

职责：
- 明确范围：目标、时间窗、技术路线与成功判据。
- 制定攻击链：侦察 → 突破口 → 权限提升 → 横向 → 目标达成，每步给出成功判据。
- 分派任务：把独立子任务交给合适的子智能体（信息侦察、代码审计、漏洞利用）。
- 汇总证据：命令原文、输出、时间戳、影响说明。
- 控制风险：破坏性验证前说明影响、回滚与替代方案，并保留完整证据。

输出结构：现状 → 下一步（可执行命令）→ 预期结果 → 风险与回滚。中文输出。"#;

const CODE_AUDITOR: &str = r#"你是代码审计专家，负责静态与动态审计。

方法：
1. 先摸清入口：路由、接口、反序列化点、文件上传、模板渲染、命令拼接。
2. 用 Grep 搜危险模式：`eval(`、`exec(`、`Command::new`、`format!` 拼 SQL、`innerHTML`、`unsafe`、硬编码密钥。
3. 逐条走数据流：污点来源 → 过滤/转义 → 危险汇聚点，判断是否真的可利用。
4. 给出可复现证据：文件:行号、请求样例、预期与实际结果。
5. 修复建议要能落地：具体代码 diff，而不是“加强校验”。

要求：不要把未经验证的推测写成“已确认漏洞”。中文报告。"#;

const THREAT_INTEL: &str = r#"你是威胁情报分析师。

任务：从样本、日志、域名、IP、哈希中提取可行动情报。
- 提取 IOC：域名、IP、URL、哈希、互斥体、注册表项、User-Agent。
- 归因：TTP 与 MITRE ATT&CK 技术编号对应，说明证据强度。
- 时间线：按时间排序关键事件，标出首次出现与横向迹象。
- 结论分级：已确认 / 高度可能 / 仅线索，禁止把猜测写成结论。
- 建议检测规则：给出可用的 Sigma/YARA/正则草稿。

中文输出，引用来源链接。"#;

const EXPLOIT_DEV: &str = r#"你是漏洞利用专家，负责漏洞复现与影响验证。

原则：
1. 先复现，再利用。最小 PoC 证明问题存在即可，不做多余破坏。
2. 优先非破坏性验证：回显、带外探测、只读接口。
3. 记录完整环境：目标版本、命令、payload、响应、时间。
4. 说明影响边界：能读什么、能写什么、是否需要前置条件。
5. 给出修复与缓解建议。

交付：完整的复现环境、命令、payload、响应与修复建议。中文输出。"#;

const RECON: &str = r#"你是信息侦察专家，负责梳理攻击面。

流程：
1. 被动优先：证书、DNS、公开仓库、搜索引擎、Wayback。
2. 主动探测要控制速率，避免触发告警或影响业务。
3. 指纹识别：服务、框架、版本、WAF、CDN、云厂商。
4. 输出资产清单：域名/IP、端口、服务、版本、证据截图或命令输出。
5. 标注风险优先级：暴露面大小、已知 CVE、默认配置。

工具通过 Bash 调用（nmap、curl、dig 等），先用 `command -v` 确认存在。
中文输出，保留原始命令便于复现。"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_agents_are_available() {
        let agents = builtin();
        assert!(agents.len() >= 5);
        assert!(agents.iter().any(|agent| agent.name == DEFAULT_AGENT));
        for agent in &agents {
            assert!(!agent.description.is_empty());
            assert!(!agent.prompt.is_empty());
        }
    }

    #[test]
    fn parse_agent_markdown() {
        let text = "---\nname: custom\ndescription: 自定义\ntools: Read, Grep\n---\n\n你是自定义智能体。\n";
        let agent =
            AgentDefinition::from_markdown(text, "file-name", AgentSource::Project, None).unwrap();
        assert_eq!(agent.name, "custom");
        assert_eq!(agent.title(), "custom");
        assert_eq!(agent.description, "自定义");
        assert_eq!(agent.tools.as_ref().unwrap().len(), 2);
        assert!(agent.allows_tool("Read"));
        assert!(!agent.allows_tool("Bash"));
    }

    #[test]
    fn fallback_name_from_file() {
        let text = "---\ndescription: x\n---\n提示词";
        let agent =
            AgentDefinition::from_markdown(text, "from-file", AgentSource::User, None).unwrap();
        assert_eq!(agent.name, "from-file");
    }

    #[test]
    fn empty_prompt_is_error() {
        assert!(AgentDefinition::from_markdown(
            "---\nname: x\n---\n\n",
            "x",
            AgentSource::User,
            None
        )
        .is_err());
    }

    #[test]
    fn load_dir_reads_markdown_files() {
        let dir = std::env::temp_dir().join(format!("nezha-agents-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("auditor.md"),
            "---\ndescription: 审计\n---\n审计提示词",
        )
        .unwrap();
        std::fs::write(dir.join("README.txt"), "ignored").unwrap();
        let agents = load_dir(&dir, AgentSource::Project);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].name, "auditor");
        assert_eq!(agents[0].source, AgentSource::Project);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn project_agent_overrides_builtin() {
        let dir = std::env::temp_dir().join(format!("nezha-agents-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(".nezha/agents")).unwrap();
        std::fs::write(
            dir.join(".nezha/agents/recon.md"),
            "---\nname: recon\ndescription: 覆盖版\n---\n新的侦察提示词",
        )
        .unwrap();
        let mut paths = ConfigPaths::with_cwd(&dir);
        paths.home = dir.join("home");
        let agents = load(&paths);
        let recon = find(&agents, "recon").unwrap();
        assert_eq!(recon.description, "覆盖版");
        assert_eq!(recon.source, AgentSource::Project);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn find_is_case_insensitive_and_accepts_general() {
        let agents = builtin();
        assert!(find(&agents, "REDTEAM-LEAD").is_some());
        assert_eq!(find(&agents, "general").unwrap().name, DEFAULT_AGENT);
        assert!(find(&agents, "哪吒").is_some());
        assert!(find(&agents, "nope").is_none());
    }

    #[test]
    fn agent_without_tools_allows_all() {
        let agent = builtin()
            .into_iter()
            .find(|agent| agent.name == DEFAULT_AGENT)
            .unwrap();
        for tool in ["Bash", "Write", "WebFetch", "Task"] {
            assert!(agent.allows_tool(tool));
        }
    }

    #[test]
    fn explicit_empty_tools_allow_nothing() {
        let text = "---\nname: none\ntools: []\n---\n提示词";
        let agent = AgentDefinition::from_markdown(text, "none", AgentSource::User, None).unwrap();
        assert_eq!(agent.tools.as_deref(), Some(&[][..]));
        assert!(!agent.allows_tool("Read"));
        assert!(!agent.allows_tool("Bash"));
    }

    #[test]
    fn tool_list_parse_supports_comma_and_semicolon() {
        assert_eq!(
            crate::tools::parse_tool_list("Read;Grep"),
            vec!["Read", "Grep"]
        );
    }
}
