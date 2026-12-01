//! 离屏渲染示例 —— 生成演示截图用的屏幕内容。
//!
//! ```bash
//! cargo run --example screen_preview            # 纯文本
//! cargo run --example screen_preview -- --json  # 带颜色的 JSON（供截图脚本使用）
//! ```

use nezha_cyber::api::types::{Message, ToolCall, ToolFunction};
use nezha_cyber::config::{Config, ConfigPaths};
use nezha_cyber::ui::{render_screen, App, AppOptions, Dialog, PickerKind, ResumeMode};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_mode = args.iter().any(|arg| arg == "--json");
    let menu_mode = args.iter().any(|arg| arg == "--menu");
    let models_mode = args.iter().any(|arg| arg == "--models");

    let dir = std::env::temp_dir().join(format!("nezha-preview-{}", std::process::id()));
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("create home");
    // 截图演示用的展示路径（工具不会真正执行，不影响本机）
    let display_cwd = std::env::var("NEZHA_PREVIEW_CWD")
        .unwrap_or_else(|_| "/Users/ctkqiang/engagements/acme-web".to_string());
    let mut paths = ConfigPaths::with_cwd(display_cwd);
    paths.home = home;
    let config = Config::load_from(paths);

    let mut app = App::new(config, ResumeMode::New, AppOptions::default());
    app.status = Default::default();
    {
        let mut session = app.session_lock();
        session.messages.clear();
        session.model = "deepseek-v4-pro".into();
        session.usage = nezha_cyber::api::types::Usage {
            prompt_tokens: 12_340,
            completion_tokens: 2_180,
            total_tokens: 14_520,
        };
        session.push(Message::user("审计 src/main.rs 的权限绕过后门"));
        session.push(Message::assistant(
            "先定位鉴权入口，再看有没有可以跳过的分支。",
        ));
        let mut assistant = Message::assistant("");
        assistant.tool_calls = Some(vec![ToolCall {
            id: "call_1".into(),
            call_type: "function".into(),
            function: ToolFunction {
                name: "Grep".into(),
                arguments: r#"{"pattern":"is_admin|bypass","output_mode":"content"}"#.into(),
            },
        }]);
        session.push(assistant);
        session.push(Message::tool(
            "call_1",
            "src/auth.rs:42:    if user.is_admin || bypass {\n\
             src/auth.rs:88:    // FIXME: 内网直接放行\n",
        ));
        session.push(Message::assistant(
            "找到两处可疑逻辑：\n\n\
             ## 结论\n\
             - `src/auth.rs:42` 的 `bypass` 变量来自请求参数，未校验来源\n\
             - `src/auth.rs:88` 对内部 IP 直接放行，可被 `X-Forwarded-For` 伪造\n\n\
             下一步建议：读取 `src/auth.rs` 确认数据流，再写最小复现。",
        ));
        let mut edit = Message::assistant("");
        edit.tool_calls = Some(vec![ToolCall {
            id: "call_2".into(),
            call_type: "function".into(),
            function: ToolFunction {
                name: "Edit".into(),
                arguments: r#"{"file_path":"src/auth.rs","old_string":"if user.is_admin || bypass {","new_string":"if user.is_admin && trusted_source(&req) {"}"#.into(),
            },
        }]);
        session.push(edit);
        session.push(Message::tool(
            "call_2",
            "已修改 src/auth.rs（+1 -1，替换 1 处）",
        ));
        session.tool_meta.insert(
            "call_2".into(),
            nezha_cyber::tools::ToolDisplay::Diff(
                "--- 修改前\n+++ 修改后\n@@ -42 +42 @@\n-if user.is_admin || bypass {\n+if user.is_admin && trusted_source(&req) {\n"
                    .into(),
            ),
        );
        let mut todos = Message::assistant("");
        todos.tool_calls = Some(vec![ToolCall {
            id: "call_3".into(),
            call_type: "function".into(),
            function: ToolFunction {
                name: "TodoWrite".into(),
                arguments: r#"{"todos":[{"content":"定位鉴权入口","status":"completed"},{"content":"修复绕过逻辑","status":"completed"},{"content":"补充回归测试","status":"in_progress"}]}"#.into(),
            },
        }]);
        session.push(todos);
        session.push(Message::tool(
            "call_3",
            "☒ 定位鉴权入口\n☒ 修复绕过逻辑\n◐ 补充回归测试",
        ));
        let mut tests = Message::assistant("");
        tests.tool_calls = Some(vec![ToolCall {
            id: "call_4".into(),
            call_type: "function".into(),
            function: ToolFunction {
                name: "Bash".into(),
                arguments: r#"{"command":"cargo test --quiet","description":"跑测试"}"#.into(),
            },
        }]);
        session.push(tests);
        session.push(Message::tool(
            "call_4",
            "test result: ok. 386 passed; 0 failed; 0 ignored",
        ));
        session.push(Message::assistant(
            "修复已通过全部测试。下一步：为 `src/auth.rs:88` 的内部 IP 分支补一个伪造 `X-Forwarded-For` 的回归用例。",
        ));
    }
    app.permissions
        .set_mode(nezha_cyber::permissions::PermissionMode::AcceptEdits);
    app.status
        .set(nezha_cyber::ui::StatusLevel::Success, "完成 · 14,520 词元");

    if menu_mode {
        // 斜杠命令菜单截图：只有欢迎语 + `/` 菜单
        {
            let mut session = app.session_lock();
            session.messages.clear();
            session.usage = nezha_cyber::api::types::Usage::default();
        }
        app.input.buffer = "/".into();
        app.input.cursor = 1;
        app.completion = nezha_cyber::ui::completion::detect(
            &app.input.buffer,
            app.input.cursor,
            &app.commands,
            app.cwd(),
        );
        app.status = Default::default();
    }

    if models_mode {
        {
            let mut session = app.session_lock();
            session.messages.clear();
            session.usage = nezha_cyber::api::types::Usage::default();
        }
        let selected = app
            .picker_items(PickerKind::Model)
            .iter()
            .position(|item| item.detail.starts_with("（当前"))
            .unwrap_or(0);
        app.dialog = Some(Dialog::Picker {
            kind: PickerKind::Model,
            selected,
        });
        app.status = Default::default();
    }

    let width = 110u16;
    let height = if models_mode {
        33u16
    } else if menu_mode {
        44u16
    } else {
        36u16
    };
    let buffer = render_screen(&mut app, width, height);

    if json_mode {
        let mut rows = Vec::new();
        for y in 0..buffer.area.height {
            let mut spans: Vec<serde_json::Value> = Vec::new();
            let mut x = 0;
            while x < buffer.area.width {
                let cell = &buffer[(x, y)];
                let symbol = cell.symbol().to_string();
                let width = unicode_width::UnicodeWidthStr::width(symbol.as_str()).max(1) as u16;
                let color = cell.fg;
                let (r, g, b) = match color {
                    ratatui::style::Color::Rgb(r, g, b) => (r, g, b),
                    ratatui::style::Color::Reset => (230, 230, 230),
                    ratatui::style::Color::White => (255, 255, 255),
                    ratatui::style::Color::Black => (0, 0, 0),
                    ratatui::style::Color::Red => (224, 108, 117),
                    ratatui::style::Color::Green => (127, 200, 127),
                    ratatui::style::Color::Yellow => (229, 192, 123),
                    ratatui::style::Color::Blue => (122, 162, 247),
                    ratatui::style::Color::Magenta => (189, 147, 249),
                    ratatui::style::Color::Cyan => (86, 182, 194),
                    ratatui::style::Color::Gray => (168, 168, 168),
                    ratatui::style::Color::DarkGray => (110, 110, 110),
                    _ => (200, 200, 200),
                };
                spans.push(serde_json::json!({
                    "text": symbol,
                    "fg": format!("#{r:02x}{g:02x}{b:02x}"),
                }));
                x += width;
            }
            rows.push(spans);
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "width": buffer.area.width,
                "height": buffer.area.height,
                "rows": rows,
            }))
            .expect("json")
        );
    } else {
        for y in 0..buffer.area.height {
            let mut line = String::new();
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                line.push_str(symbol);
                let width = unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                x += width;
            }
            println!("{}", line.trim_end());
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}
