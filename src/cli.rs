//! 命令行解析 —— 对齐 Claude Code 的常用参数。
//!
//! ```text
//! nezha                       # 交互式 TUI
//! nezha "扫描这个仓库"         # 带初始提示启动 TUI
//! nezha -p "解释这段代码"      # 无头模式，输出结果
//! nezha doctor                # 环境自检
//! nezha -c                    # 继续最近的会话
//! nezha -r <session-id>       # 恢复指定会话
//! ```

use crate::permissions::PermissionMode;
use crate::ui::app::ResumeMode;

/// 输出格式（无头模式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
}

/// 所有子命令共用的参数。
#[derive(Debug, Clone)]
pub struct CommonArgs {
    pub resume: ResumeMode,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub permission_mode: Option<PermissionMode>,
    pub allowed_tools: Option<Vec<String>>,
    pub disallowed_tools: Option<Vec<String>>,
    pub max_turns: Option<u32>,
    pub no_mouse: bool,
    /// 强制开启鼠标捕获（覆盖 Termux 默认关闭）。
    pub mouse: bool,
    pub no_hooks: bool,
    pub verbose: bool,
    pub dangerously_skip_permissions: bool,
}

impl Default for CommonArgs {
    fn default() -> Self {
        Self {
            resume: ResumeMode::New,
            model: None,
            agent: None,
            permission_mode: None,
            allowed_tools: None,
            disallowed_tools: None,
            max_turns: None,
            no_mouse: false,
            mouse: false,
            no_hooks: false,
            verbose: false,
            dangerously_skip_permissions: false,
        }
    }
}

/// 交互模式参数。
#[derive(Debug, Clone, Default)]
pub struct InteractiveArgs {
    pub common: CommonArgs,
    /// 启动后立即提交的提示。
    pub initial_prompt: Option<String>,
}

/// 无头模式参数。
#[derive(Debug, Clone)]
pub struct PrintArgs {
    pub common: CommonArgs,
    pub prompt: String,
    pub output_format: OutputFormat,
}

/// 解析后的命令。
#[derive(Debug, Clone)]
pub enum Cli {
    Interactive(InteractiveArgs),
    Print(PrintArgs),
    Doctor,
    Config,
    Hooks,
    Help,
    Version,
}

/// 帮助文本。
pub const HELP: &str = "\
哪吒网络安全（nezha）—— DeepSeek 驱动的红队终端智能体

用法:
  nezha [选项] [初始提示]          交互式终端界面
  nezha -p \"提示\" [选项]          无头模式：执行一次并输出结果
  nezha doctor                    环境自检
  nezha config                    查看生效配置

选项:
  -p, --print                      无头模式
  --output-format <text|json>      无头模式输出格式（默认 text）
  -m, --model <模型>                本次会话使用的模型
  --agent <名称>                    主智能体（内置或 .nezha/agents/*.md）
  --permission-mode <模式>          default | acceptEdits | plan | bypassPermissions
  --allowedTools <列表>             逗号分隔的工具白名单（如 Read,Grep,Bash）
  --disallowedTools <列表>          逗号分隔的工具黑名单
  --dangerously-skip-permissions   跳过权限检查（仅限受控环境）
  -c, --continue                   继续当前目录最近的会话
  -r, --resume [id]                恢复会话（不给 id 时取最近一个）
  --max-turns <N>                  单轮最大工具往返次数
  --no-mouse                       关闭鼠标捕获（F2 可在运行时切换）
  --mouse                          强制开启鼠标捕获（Termux 默认关闭）
  --no-hooks                       禁用生命周期钩子
  --verbose                        输出更多运行信息
  -h, --help                       显示本帮助
  -V, --version                    显示版本

配置:
  ~/.nezha/settings.json           用户级配置
  .nezha/settings.json             项目配置（可提交）
  .nezha/settings.local.json       本地覆盖（不提交）
  .nezha/commands/*.md             自定义斜杠命令
  .nezha/agents/*.md               子智能体定义
  NEZHA.md                         项目记忆，自动注入系统提示词

环境变量:
  DEEPSEEK_TOKEN                   必填，DeepSeek API 密钥（也可写在 .env）
  DEEPSEEK_API_BASE                可选，默认 https://api.deepseek.com
  NEZHA_MODEL                      可选，默认模型
  NEZHA_HOME                       可选，用户配置目录（默认 ~/.nezha）

Termux（Android）:
  pkg install rust clang make pkg-config git
  cargo build --release
  鼠标捕获默认关闭，避免触摸选择文本时误触发；用 --mouse 或 F2 开启。
  详见 docs/TERMUX.md。
";

/// 解析命令行参数。
pub fn parse(args: &[String]) -> Result<Cli, String> {
    if args.is_empty() {
        return Ok(Cli::Interactive(InteractiveArgs::default()));
    }

    let mut common = CommonArgs::default();
    let mut output_format = OutputFormat::Text;
    let mut print_mode = false;
    let mut positionals: Vec<String> = Vec::new();
    let mut index = 0;

    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-h" | "--help" => return Ok(Cli::Help),
            "-V" | "--version" => return Ok(Cli::Version),
            "doctor" => return Ok(Cli::Doctor),
            "config" | "settings" => return Ok(Cli::Config),
            "hooks" => return Ok(Cli::Hooks),
            "-p" | "--print" => {
                print_mode = true;
                // `-p` 后面紧跟的内容视为提示（允许空）。
                if let Some(next) = args.get(index + 1) {
                    if !next.starts_with('-') {
                        positionals.push(next.clone());
                        index += 1;
                    }
                }
            }
            "-m" | "--model" => {
                common.model = Some(take_value(args, &mut index, arg)?);
            }
            "--agent" => {
                common.agent = Some(take_value(args, &mut index, arg)?);
            }
            "--permission-mode" => {
                let value = take_value(args, &mut index, arg)?;
                common.permission_mode = Some(PermissionMode::parse(&value).ok_or_else(|| {
                    format!(
                        "未知权限模式：{value}（可选 default/acceptEdits/plan/bypassPermissions）"
                    )
                })?);
            }
            "--allowedTools" | "--allowed-tools" => {
                common.allowed_tools = Some(split_list(&take_value(args, &mut index, arg)?));
            }
            "--disallowedTools" | "--disallowed-tools" => {
                common.disallowed_tools = Some(split_list(&take_value(args, &mut index, arg)?));
            }
            "--dangerously-skip-permissions" => {
                common.dangerously_skip_permissions = true;
            }
            "--output-format" => {
                let value = take_value(args, &mut index, arg)?;
                output_format = match value.as_str() {
                    "text" => OutputFormat::Text,
                    "json" => OutputFormat::Json,
                    other => {
                        return Err(format!("未知输出格式：{other}（可选 text/json）"));
                    }
                };
            }
            "--max-turns" => {
                let value = take_value(args, &mut index, arg)?;
                let turns: u32 = value
                    .parse()
                    .map_err(|_| format!("--max-turns 需要数字，收到：{value}"))?;
                common.max_turns = Some(turns);
            }
            "-c" | "--continue" => {
                common.resume = ResumeMode::Continue;
            }
            "-r" | "--resume" => match args.get(index + 1) {
                Some(value) if !value.starts_with('-') => {
                    common.resume = ResumeMode::Session(value.clone());
                    index += 1;
                }
                _ => common.resume = ResumeMode::Continue,
            },
            "--no-mouse" => common.no_mouse = true,
            "--mouse" => {
                common.mouse = true;
                common.no_mouse = false;
            }
            "--no-hooks" => common.no_hooks = true,
            "--verbose" | "--debug" => common.verbose = true,
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("未知参数：{other}（用 --help 查看用法）"));
            }
            other => positionals.push(other.to_string()),
        }
        index += 1;
    }

    if print_mode {
        let prompt = positionals.join(" ").trim().to_string();
        return Ok(Cli::Print(PrintArgs {
            common,
            prompt,
            output_format,
        }));
    }

    Ok(Cli::Interactive(InteractiveArgs {
        common,
        initial_prompt: if positionals.is_empty() {
            None
        } else {
            Some(positionals.join(" "))
        },
    }))
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    match args.get(*index + 1) {
        Some(value) if !value.starts_with('-') => {
            *index += 1;
            Ok(value.clone())
        }
        _ => Err(format!("{flag} 需要一个参数")),
    }
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split([',', ';'])
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(input: &str) -> Result<Cli, String> {
        let args: Vec<String> = input.split_whitespace().map(str::to_string).collect();
        parse(&args)
    }

    #[test]
    fn no_args_is_interactive() {
        assert!(matches!(parse_str("").unwrap(), Cli::Interactive(_)));
    }

    #[test]
    fn help_and_version() {
        assert!(matches!(parse_str("--help").unwrap(), Cli::Help));
        assert!(matches!(parse_str("-h").unwrap(), Cli::Help));
        assert!(matches!(parse_str("--version").unwrap(), Cli::Version));
        assert!(matches!(parse_str("-V").unwrap(), Cli::Version));
    }

    #[test]
    fn subcommands() {
        assert!(matches!(parse_str("doctor").unwrap(), Cli::Doctor));
        assert!(matches!(parse_str("config").unwrap(), Cli::Config));
        assert!(matches!(parse_str("hooks").unwrap(), Cli::Hooks));
    }

    #[test]
    fn print_mode_with_prompt() {
        match parse_str("-p 扫描这个仓库").unwrap() {
            Cli::Print(args) => {
                assert_eq!(args.prompt, "扫描这个仓库");
                assert_eq!(args.output_format, OutputFormat::Text);
            }
            other => panic!("expected print, got {other:?}"),
        }
    }

    #[test]
    fn print_mode_accepts_flag_after_prompt_style() {
        match parse_str("--print").unwrap() {
            Cli::Print(args) => assert!(args.prompt.is_empty()),
            other => panic!("expected print, got {other:?}"),
        }
    }

    #[test]
    fn initial_prompt_for_interactive() {
        match parse_str("审计一下这个仓库").unwrap() {
            Cli::Interactive(args) => {
                assert_eq!(args.initial_prompt.as_deref(), Some("审计一下这个仓库"))
            }
            other => panic!("expected interactive, got {other:?}"),
        }
    }

    #[test]
    fn model_and_agent_flags() {
        match parse_str("--model deepseek-chat --agent recon").unwrap() {
            Cli::Interactive(args) => {
                assert_eq!(args.common.model.as_deref(), Some("deepseek-chat"));
                assert_eq!(args.common.agent.as_deref(), Some("recon"));
            }
            other => panic!("expected interactive, got {other:?}"),
        }
    }

    #[test]
    fn permission_mode_flag() {
        match parse_str("--permission-mode acceptEdits").unwrap() {
            Cli::Interactive(args) => assert_eq!(
                args.common.permission_mode,
                Some(PermissionMode::AcceptEdits)
            ),
            other => panic!("expected interactive, got {other:?}"),
        }
        assert!(parse_str("--permission-mode nonsense").is_err());
    }

    #[test]
    fn allowed_tools_are_split() {
        match parse_str("--allowedTools Read,Grep,Bash --disallowedTools Write").unwrap() {
            Cli::Interactive(args) => {
                assert_eq!(args.common.allowed_tools.unwrap().len(), 3);
                assert_eq!(args.common.disallowed_tools.unwrap(), vec!["Write"]);
            }
            other => panic!("expected interactive, got {other:?}"),
        }
    }

    #[test]
    fn continue_and_resume() {
        match parse_str("--continue").unwrap() {
            Cli::Interactive(args) => {
                assert!(matches!(args.common.resume, ResumeMode::Continue))
            }
            other => panic!("expected interactive, got {other:?}"),
        }
        match parse_str("--resume abc123").unwrap() {
            Cli::Interactive(args) => match args.common.resume {
                ResumeMode::Session(id) => assert_eq!(id, "abc123"),
                other => panic!("expected session, got {other:?}"),
            },
            other => panic!("expected interactive, got {other:?}"),
        }
        match parse_str("-r").unwrap() {
            Cli::Interactive(args) => {
                assert!(matches!(args.common.resume, ResumeMode::Continue))
            }
            other => panic!("expected interactive, got {other:?}"),
        }
    }

    #[test]
    fn output_format_json() {
        match parse_str("-p hi --output-format json").unwrap() {
            Cli::Print(args) => assert_eq!(args.output_format, OutputFormat::Json),
            other => panic!("expected print, got {other:?}"),
        }
        assert!(parse_str("-p hi --output-format xml").is_err());
    }

    #[test]
    fn unknown_flag_is_error() {
        assert!(parse_str("--nope").is_err());
    }

    #[test]
    fn flag_without_value_is_error() {
        assert!(parse_str("--model").is_err());
        assert!(parse_str("--permission-mode").is_err());
    }

    #[test]
    fn max_turns_parses_number() {
        match parse_str("--max-turns 5").unwrap() {
            Cli::Interactive(args) => assert_eq!(args.common.max_turns, Some(5)),
            other => panic!("expected interactive, got {other:?}"),
        }
        assert!(parse_str("--max-turns many").is_err());
    }

    #[test]
    fn mouse_flags_are_mutually_exclusive_last_wins() {
        match parse_str("--no-mouse --mouse").unwrap() {
            Cli::Interactive(args) => {
                assert!(args.common.mouse);
                assert!(!args.common.no_mouse);
            }
            other => panic!("expected interactive, got {other:?}"),
        }
        match parse_str("--mouse --no-mouse").unwrap() {
            Cli::Interactive(args) => {
                assert!(args.common.no_mouse);
            }
            other => panic!("expected interactive, got {other:?}"),
        }
    }

    #[test]
    fn help_mentions_termux() {
        assert!(HELP.contains("Termux"));
        assert!(HELP.contains("docs/TERMUX.md"));
    }

    #[test]
    fn danger_flag_and_no_hooks() {
        match parse_str("--dangerously-skip-permissions --no-hooks").unwrap() {
            Cli::Interactive(args) => {
                assert!(args.common.dangerously_skip_permissions);
                assert!(args.common.no_hooks);
            }
            other => panic!("expected interactive, got {other:?}"),
        }
    }

    #[test]
    fn help_text_mentions_key_flags() {
        for expected in ["--print", "--permission-mode", "NEZHA.md", ".nezha/agents"] {
            assert!(HELP.contains(expected), "help missing {expected}");
        }
    }
}
