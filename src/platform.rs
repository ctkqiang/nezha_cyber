//! 平台检测 —— 桌面 / Termux（Android）差异。
//!
//! Termux 的特点：
//! - 默认目标 `aarch64-linux-android`，没有 `/usr` 前缀，所有工具在 `$PREFIX/bin`；
//! - 触摸屏上开启鼠标捕获会干扰文本选择，因此默认关闭（`--mouse` 可强制开启）；
//! - 共享存储需要 `termux-setup-storage`，路径形如 `/sdcard/Download`；
//! - 没有 systemd / 桌面环境，配置全部来自文件与环境变量。

/// 运行平台信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// 是否运行在 Termux。
    pub termux: bool,
    /// 是否运行在 Android（Termux 之外也可能是 Android 上的其他终端）。
    pub android: bool,
    /// `std::env::consts::OS`。
    pub os: &'static str,
    /// `std::env::consts::ARCH`。
    pub arch: &'static str,
}

impl Platform {
    /// 从当前进程环境检测。
    pub fn detect() -> Self {
        Self::from_values(
            std::env::var("TERMUX_VERSION").ok(),
            std::env::var("PREFIX").ok(),
            std::env::consts::OS,
        )
    }

    /// 从给定值检测（测试友好）。
    pub fn from_values(
        termux_version: Option<String>,
        prefix: Option<String>,
        os: &'static str,
    ) -> Self {
        let termux = termux_version
            .as_deref()
            .map(|version| !version.trim().is_empty())
            .unwrap_or(false)
            || prefix
                .as_deref()
                .map(|prefix| prefix.contains("com.termux"))
                .unwrap_or(false);
        Self {
            termux,
            android: os == "android" || termux,
            os,
            arch: std::env::consts::ARCH,
        }
    }

    /// 是否 Termux。
    pub fn is_termux(&self) -> bool {
        self.termux
    }

    /// 是否 Android（含 Termux）。
    pub fn is_android(&self) -> bool {
        self.android
    }

    /// Termux 下默认关闭鼠标捕获（触摸屏选择文本更自然）。
    pub fn default_no_mouse(&self) -> bool {
        self.termux
    }

    /// 平台标签，展示在 `/status`。
    pub fn label(&self) -> String {
        let arch = match self.arch {
            "aarch64" => "ARM64",
            "x86_64" => "x86_64",
            "x86" => "x86",
            "arm" => "ARM",
            other => other,
        };
        if self.termux {
            format!("Termux（Android / {arch}）")
        } else {
            let os = match self.os {
                "macos" => "macOS",
                "linux" => "Linux",
                "windows" => "Windows",
                "android" => "Android",
                other => other,
            };
            format!("{os}（{arch}）")
        }
    }

    /// 启动提示（只显示一次）。
    pub fn startup_tip(&self) -> Option<&'static str> {
        if self.termux {
            Some(
                "检测到 Termux：已默认关闭鼠标捕获（F2/--mouse 开启）；横屏 + 等宽中文字体体验更好；/mode 可切换权限模式。",
            )
        } else {
            None
        }
    }

    /// Termux 下共享存储的推荐目录。
    pub fn shared_storage_paths(&self) -> Vec<&'static str> {
        if self.is_android() {
            vec!["/sdcard/Download", "/sdcard/Documents"]
        } else {
            Vec::new()
        }
    }
}

impl Default for Platform {
    fn default() -> Self {
        Self::detect()
    }
}

/// 便捷函数：当前是否 Termux。
pub fn is_termux() -> bool {
    Platform::detect().termux
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_termux_from_version() {
        let platform = Platform::from_values(Some("0.118.0".into()), None, "android");
        assert!(platform.termux);
        assert!(platform.android);
        assert!(platform.default_no_mouse());
        assert!(platform.startup_tip().is_some());
    }

    #[test]
    fn detects_termux_from_prefix() {
        let platform = Platform::from_values(
            None,
            Some("/data/data/com.termux/files/usr".into()),
            "android",
        );
        assert!(platform.termux);
    }

    #[test]
    fn desktop_is_not_termux() {
        let platform = Platform::from_values(None, Some("/usr".into()), "macos");
        assert!(!platform.termux);
        assert!(!platform.android);
        assert!(!platform.default_no_mouse());
        assert!(platform.startup_tip().is_none());
        assert!(platform.shared_storage_paths().is_empty());
    }

    #[test]
    fn empty_version_is_not_termux() {
        let platform = Platform::from_values(Some("  ".into()), None, "linux");
        assert!(!platform.termux);
    }

    #[test]
    fn android_without_termux_is_still_android() {
        let platform = Platform::from_values(None, None, "android");
        assert!(!platform.termux);
        assert!(platform.android);
        assert_eq!(platform.shared_storage_paths().len(), 2);
    }

    #[test]
    fn label_mentions_termux() {
        let platform = Platform::from_values(Some("1".into()), None, "android");
        assert!(platform.label().starts_with("Termux"));
    }

    #[test]
    fn detect_returns_platform() {
        let platform = Platform::detect();
        assert!(!platform.os.is_empty());
        assert_eq!(
            platform.is_android(),
            platform.termux || platform.os == "android"
        );
    }
}
