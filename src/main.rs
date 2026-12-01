//! 程序入口 —— 解析命令行、分发 TUI / 无头模式 / 子命令。

use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use crossterm::{
    cursor::SetCursorStyle,
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind,
    },
    execute,
    terminal::{
        disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen, SetTitle,
    },
};
use nezha_cyber::cli::{self, Cli, InteractiveArgs};
use nezha_cyber::config::{Config, ConfigPaths};
use nezha_cyber::permissions::PermissionMode;
use nezha_cyber::platform::Platform;
use nezha_cyber::ui::{self, App, AppOptions};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    dotenvy::dotenv().ok();

    let parsed = cli::parse(&args).map_err(|error| anyhow!(error))?;
    match parsed {
        Cli::Help => {
            print!("{}", cli::HELP);
            Ok(())
        }
        Cli::Version => {
            println!("nezha {}（nezha_cyber）", nezha_cyber::VERSION);
            Ok(())
        }
        Cli::Doctor => {
            run_doctor();
            Ok(())
        }
        Cli::Config => {
            run_config();
            Ok(())
        }
        Cli::Hooks => {
            run_hooks();
            Ok(())
        }
        Cli::Print(args) => {
            let config = Config::load();
            let runtime = tokio::runtime::Runtime::new()?;
            runtime
                .block_on(nezha_cyber::headless::run(config, args))
                .map_err(|error| anyhow!(error))
        }
        Cli::Interactive(args) => run_tui(args),
    }
}

/// 把命令行参数叠加到配置上。
fn apply_cli(config: &mut Config, args: &InteractiveArgs) {
    let common = &args.common;
    if let Some(model) = &common.model {
        config.settings.model = Some(model.clone());
    }
    if let Some(agent) = &common.agent {
        config.settings.agent = Some(agent.clone());
    }
    if let Some(mode) = common.permission_mode {
        config.settings.permissions.default_mode = Some(mode);
    }
    if common.dangerously_skip_permissions {
        config.settings.permissions.default_mode = Some(PermissionMode::BypassPermissions);
    }
    if let Some(tools) = &common.allowed_tools {
        config
            .settings
            .permissions
            .allow
            .extend(tools.iter().cloned());
    }
    if let Some(tools) = &common.disallowed_tools {
        config
            .settings
            .permissions
            .deny
            .extend(tools.iter().cloned());
    }
    if let Some(turns) = common.max_turns {
        config.settings.max_turns = Some(turns);
    }
    if common.no_hooks {
        config.settings.hooks.clear();
    }
}

fn run_tui(args: InteractiveArgs) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        return Err(anyhow!(
            "需要交互式终端。非交互环境请使用无头模式：nezha -p \"你的问题\""
        ));
    }

    let mut config = Config::load();
    apply_cli(&mut config, &args);

    let platform = Platform::detect();
    let no_mouse = args.common.no_mouse || (platform.default_no_mouse() && !args.common.mouse);
    let options = AppOptions {
        no_mouse,
        verbose: args.common.verbose,
        agent: args.common.agent.clone(),
    };
    let mut app = App::new(config, args.common.resume.clone(), options);
    if let Some(tip) = platform.startup_tip() {
        app.push_system(tip);
    }

    install_panic_hook();
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
    if app.mouse_capture {
        let _ = execute!(stdout, EnableMouseCapture);
    }
    let _ = execute!(
        stdout,
        SetTitle("nezha · 哪吒网络安全"),
        SetCursorStyle::SteadyBar
    );

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let runtime = tokio::runtime::Runtime::new()?;
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<ui::UiEvent>();

    let initial_prompt = args.initial_prompt.clone();

    let result = runtime.block_on(async {
        if let Some(prompt) = initial_prompt {
            if !prompt.trim().is_empty() {
                app.submit(prompt, &ui_tx);
            }
        }
        let mut dirty = true;
        let mut last_tick = Instant::now();
        loop {
            // 后台任务事件
            while let Ok(event) = ui_rx.try_recv() {
                app.on_ui_event(event);
                dirty = true;
            }
            if app.should_quit {
                app.shutdown();
                break;
            }
            if dirty {
                terminal.draw(|frame| ui::render(frame, &mut app))?;
                dirty = false;
            }

            if event::poll(Duration::from_millis(30))? {
                match event::read()? {
                    Event::Key(key) => {
                        if key.kind != KeyEventKind::Release
                            && key.code == KeyCode::F(2)
                            && key.modifiers.is_empty()
                        {
                            app.mouse_capture = !app.mouse_capture;
                            let mut stdout = std::io::stdout();
                            if app.mouse_capture {
                                let _ = execute!(stdout, EnableMouseCapture);
                            } else {
                                let _ = execute!(stdout, DisableMouseCapture);
                            }
                            app.status.set(
                                ui::StatusLevel::Info,
                                if app.mouse_capture {
                                    "鼠标捕获已开启（F2 关闭以选择文本）"
                                } else {
                                    "鼠标捕获已关闭（可用鼠标选择文本）"
                                },
                            );
                            dirty = true;
                            continue;
                        }
                        if app.handle_key(key, &ui_tx) {
                            dirty = true;
                        }
                    }
                    Event::Paste(text) => {
                        app.paste(&text);
                        dirty = true;
                    }
                    Event::Resize(_, _) => dirty = true,
                    Event::Mouse(mouse) => match mouse.kind {
                        MouseEventKind::ScrollUp => {
                            app.scroll_wheel(true);
                            dirty = true;
                        }
                        MouseEventKind::ScrollDown => {
                            app.scroll_wheel(false);
                            dirty = true;
                        }
                        MouseEventKind::Down(MouseButton::Left) => {}
                        _ => {}
                    },
                    _ => {}
                }
            }

            if last_tick.elapsed() >= Duration::from_millis(100) {
                app.tick();
                if app.needs_animation() {
                    dirty = true;
                }
                last_tick = Instant::now();
            }
        }
        Ok::<(), anyhow::Error>(())
    });

    restore_terminal()?;
    // 退出前刷新一次状态提示（例如最后的 token 统计在 alternate screen 中不可见）
    let _ = writeln!(std::io::stdout());
    result
}

fn restore_terminal() -> Result<()> {
    let _ = disable_raw_mode();
    let mut stdout = std::io::stdout();
    let _ = execute!(
        stdout,
        DisableBracketedPaste,
        DisableMouseCapture,
        SetCursorStyle::DefaultUserShape,
        LeaveAlternateScreen
    );
    Ok(())
}

fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        original(info);
    }));
}

fn run_doctor() {
    let config = Config::load();
    let paths = ConfigPaths::discover();
    println!("nezha {} · 环境自检\n", nezha_cyber::VERSION);

    let checks: Vec<(bool, &str, String)> = vec![
        (
            !config.api_key().trim().is_empty(),
            "API 密钥",
            if config.api_key().trim().is_empty() {
                "未设置（DEEPSEEK_TOKEN 或 .env）".into()
            } else {
                "已配置".into()
            },
        ),
        (
            !config.sources.is_empty(),
            "配置文件",
            format!("{} 个", config.sources.len()),
        ),
        (
            command_exists("git"),
            "git",
            if command_exists("git") {
                "可用".into()
            } else {
                "未安装（可选）".into()
            },
        ),
        (
            command_exists("curl"),
            "curl",
            if command_exists("curl") {
                "可用".into()
            } else {
                "未安装（可选）".into()
            },
        ),
        (
            command_exists("nmap"),
            "nmap",
            if command_exists("nmap") {
                "可用".into()
            } else {
                "未安装（可选，红队常用）".into()
            },
        ),
        (true, "工作目录", paths.cwd.display().to_string()),
        (
            true,
            "用户配置",
            paths.user_settings_path().display().to_string(),
        ),
        (
            true,
            "转录目录",
            paths.transcript_dir().display().to_string(),
        ),
    ];

    let mut failed = 0;
    for (ok, label, detail) in checks {
        if !ok {
            failed += 1;
        }
        println!("  {} {:<10} {}", if ok { "✓" } else { "✗" }, label, detail);
    }
    println!("\n端点：{}", config.api_base());
    println!("模型：{}", config.model());
    if !config.warnings.is_empty() {
        println!("\n配置警告：");
        for warning in &config.warnings {
            println!("  - {warning}");
        }
    }
    if failed > 0 {
        println!("\n有 {failed} 项需要处理。");
    } else {
        println!("\n一切就绪。");
    }
}

fn run_config() {
    let config = Config::load();
    println!("生效配置：");
    println!("  模型     = {}", config.model());
    println!("  接口     = {}", config.api_base());
    let key = config.api_key();
    println!(
        "  密钥     = {}",
        if key.trim().is_empty() {
            "(未设置)".to_string()
        } else if key.chars().count() <= 8 {
            "****".to_string()
        } else {
            format!("{}…（已隐藏）", key.chars().take(6).collect::<String>())
        }
    );
    println!("  主题     = {}", config.theme());
    println!("  最大轮数 = {}", config.settings.max_turns());
    println!(
        "  权限模式 = {}",
        config.settings.permissions.mode().as_str()
    );
    println!("\n配置文件（按覆盖顺序）：");
    if config.sources.is_empty() {
        println!("  （未找到，使用默认值）");
    } else {
        for source in &config.sources {
            println!("  - {}", source.display());
        }
    }
    let paths = config.paths.clone();
    println!("\n可能的位置：");
    println!("  用户：{}", paths.user_settings_path().display());
    println!("  项目：{}", paths.project_settings_path().display());
    println!("  覆盖：{}", paths.local_settings_path().display());
    println!("  记忆：{}", paths.project_memory_path().display());
}

fn run_hooks() {
    let config = Config::load();
    if config.settings.hooks.is_empty() {
        println!("没有配置钩子。");
        println!("在 settings.json 的 hooks 字段添加 PreToolUse / PostToolUse 等事件即可。");
        return;
    }
    println!("生命周期钩子：");
    for (event, matchers) in &config.settings.hooks {
        println!("\n{event}:");
        for matcher in matchers {
            let tool = matcher.matcher.clone().unwrap_or_else(|| "*".into());
            for hook in &matcher.hooks {
                println!(
                    "  [{tool}] {}{}",
                    hook.command,
                    hook.timeout
                        .map(|timeout| format!("（超时 {timeout} 秒）"))
                        .unwrap_or_default()
                );
            }
        }
    }
}

fn command_exists(program: &str) -> bool {
    #[cfg(windows)]
    let shell = ("cmd", vec!["/C", "where"]);
    #[cfg(not(windows))]
    let shell = ("sh", vec!["-c"]);

    let output = if shell.0 == "sh" {
        std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("command -v {program} >/dev/null 2>&1"))
            .status()
    } else {
        std::process::Command::new("cmd")
            .arg("/C")
            .arg(format!("where {program} >nul 2>&1"))
            .status()
    };
    output.map(|status| status.success()).unwrap_or(false)
}
