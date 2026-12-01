//! 子进程执行工具 —— 带超时与取消的 shell 命令。

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// 子进程执行结果。
#[derive(Debug, Clone)]
pub struct ProcessOutput {
    /// 退出码（被信号杀死时为 None）。
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// 是否因超时被终止。
    pub timed_out: bool,
}

/// 通过系统 shell 执行命令。
///
/// - Unix 使用 `sh -c`，Windows 使用 `cmd /C`
/// - `stdin` 会写入子进程标准输入（用于钩子的 JSON 负载）
/// - 超时或取消时终止子进程
pub fn run_shell(
    command: &str,
    cwd: &Path,
    stdin: Option<&str>,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<ProcessOutput, String> {
    #[cfg(windows)]
    let (program, args) = ("cmd", vec!["/C", command]);
    #[cfg(not(windows))]
    let (program, args) = ("sh", vec!["-c", command]);

    run(program, &args, cwd, stdin, timeout, cancel)
}

/// 直接执行程序（不经 shell）。
pub fn run(
    program: &str,
    args: &[&str],
    cwd: &Path,
    stdin: Option<&str>,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<ProcessOutput, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 {program}: {error}"))?;

    if let Some(input) = stdin {
        if let Some(mut pipe) = child.stdin.take() {
            let data = input.as_bytes().to_vec();
            // 写入线程：子进程提前退出时写失败，线程自然结束。
            std::thread::spawn(move || {
                let _ = pipe.write_all(&data);
            });
        }
    }

    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取 stdout".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法读取 stderr".to_string())?;

    let stdout_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buffer);
        buffer
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buffer);
        buffer
    });

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if cancel
            .map(|flag| flag.load(Ordering::Relaxed))
            .unwrap_or(false)
        {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            return Err("已取消".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(error) => {
                let _ = child.kill();
                return Err(format!("等待进程结束失败：{error}"));
            }
        }
    };

    let stdout = stdout_reader
        .join()
        .map(|buffer| String::from_utf8_lossy(&buffer).to_string())
        .unwrap_or_default();
    let stderr = stderr_reader
        .join()
        .map(|buffer| String::from_utf8_lossy(&buffer).to_string())
        .unwrap_or_default();

    Ok(ProcessOutput {
        status: status.and_then(|status| status.code()),
        stdout,
        stderr,
        timed_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cwd() -> std::path::PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn captures_stdout() {
        let output = run_shell("echo hi", &cwd(), None, Duration::from_secs(10), None).unwrap();
        assert_eq!(output.stdout.trim(), "hi");
        assert_eq!(output.status, Some(0));
    }

    #[test]
    fn writes_stdin() {
        let output = run_shell(
            "cat",
            &cwd(),
            Some("payload"),
            Duration::from_secs(10),
            None,
        )
        .unwrap();
        assert_eq!(output.stdout, "payload");
    }

    #[test]
    fn reports_exit_code() {
        let output = run_shell("exit 7", &cwd(), None, Duration::from_secs(10), None).unwrap();
        assert_eq!(output.status, Some(7));
    }

    #[test]
    fn timeout_sets_flag() {
        let output = run_shell("sleep 5", &cwd(), None, Duration::from_millis(80), None).unwrap();
        assert!(output.timed_out);
    }

    #[test]
    fn cancel_returns_error() {
        let flag = AtomicBool::new(true);
        assert!(run_shell("sleep 5", &cwd(), None, Duration::from_secs(5), Some(&flag)).is_err());
    }

    #[test]
    fn spawn_failure_is_error() {
        assert!(run(
            "definitely-not-a-real-binary-xyz",
            &[],
            &cwd(),
            None,
            Duration::from_secs(1),
            None
        )
        .is_err());
    }
}
