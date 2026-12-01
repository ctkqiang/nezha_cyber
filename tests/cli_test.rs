//! CLI 冒烟测试 —— 直接运行编译好的二进制，不依赖网络。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};

/// 启动一个只回一条 SSE 文本的 mock 服务。
fn mock_server(text: &str) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = requests.clone();
    let text = text.to_string();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        // 读到请求头结束即可（无工具调用时 body 很短）
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => {
                    buffer.extend_from_slice(&chunk[..count]);
                    if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        captured
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(&buffer).to_string());
        let chunk = serde_json::json!({
            "id": "chatcmpl-cli",
            "object": "chat.completion.chunk",
            "created": 0,
            "model": "mock-model",
            "choices": [{ "index": 0, "delta": { "content": text }, "finish_reason": null }]
        });
        let usage = serde_json::json!({
            "id": "chatcmpl-cli",
            "object": "chat.completion.chunk",
            "created": 0,
            "model": "mock-model",
            "choices": [],
            "usage": { "prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5 }
        });
        let body = format!("data: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n");
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });
    (format!("http://127.0.0.1:{port}"), requests)
}

fn headless_command(base_url: &str, home: &std::path::Path) -> Command {
    let mut command = nezha();
    command
        .env("DEEPSEEK_TOKEN", "sk-test-token")
        .env("DEEPSEEK_API_BASE", base_url)
        .env("NEZHA_HOME", home)
        .current_dir(std::env::temp_dir());
    command
}

fn nezha() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nezha"))
}

fn run(args: &[&str]) -> (i32, String, String) {
    let output = nezha().args(args).output().expect("run nezha");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn version_prints_name_and_version() {
    let (code, stdout, _) = run(&["--version"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("nezha"), "stdout: {stdout}");
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_lists_key_flags() {
    let (code, stdout, _) = run(&["--help"]);
    assert_eq!(code, 0);
    for expected in [
        "--print",
        "--permission-mode",
        "--allowedTools",
        "NEZHA.md",
        ".nezha/commands",
    ] {
        assert!(stdout.contains(expected), "help missing {expected}");
    }
}

#[test]
fn doctor_runs_and_reports_checks() {
    let (code, stdout, _) = run(&["doctor"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("环境自检"));
    assert!(stdout.contains("API 密钥"));
}

#[test]
fn config_prints_effective_values() {
    let (code, stdout, _) = run(&["config"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("生效配置"));
    assert!(stdout.contains("接口"));
    assert!(stdout.contains(".nezha/settings.json"));
}

#[test]
fn unknown_flag_is_rejected() {
    let (code, _, stderr) = run(&["--definitely-not-a-flag"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("未知参数"), "stderr: {stderr}");
}

#[test]
fn print_mode_requires_prompt() {
    let mut child = nezha()
        .arg("-p")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"   \n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait");
    assert_ne!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("无头模式需要提示") || stderr.contains("stdin 为空"),
        "stderr: {stderr}"
    );
}

#[test]
fn print_mode_streams_model_text() {
    let (base_url, requests) = mock_server("你好，这是 mock 回复");
    let home = std::env::temp_dir().join(format!("nezha-cli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let output = headless_command(&base_url, &home)
        .args(["-p", "打个招呼"])
        .output()
        .expect("run");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("mock 回复"), "stdout: {stdout}");
    assert_eq!(requests.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn print_mode_json_output_is_parseable() {
    let (base_url, _requests) = mock_server("json 格式回复");
    let home = std::env::temp_dir().join(format!("nezha-cli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let output = headless_command(&base_url, &home)
        .args(["-p", "你好", "--output-format", "json"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("json output");
    assert!(value["result"]
        .as_str()
        .unwrap_or_default()
        .contains("json 格式回复"));
    assert_eq!(value["usage"]["total_tokens"], 5);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn interactive_mode_requires_terminal() {
    // ntest 的 stdin 不是终端；应该提示改用无头模式，而不是崩溃。
    let output = nezha().output().expect("run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr.contains("需要交互式终端") || stderr.contains("-p"),
        "stderr: {stderr}"
    );
}
