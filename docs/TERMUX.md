# Termux（Android）支持

`nezha` 可以在 [Termux](https://termux.dev) 中编译运行：纯 Rust 依赖、无 OpenSSL、
单二进制，TUI 与工具都能用。需要 Rust 1.88+（Termux 仓库当前提供 1.100.1）。

## 安装依赖

```bash
pkg update
pkg install -y rust clang make pkg-config git
```

可选（按需）：

```bash
pkg install -y curl nmap python dnsutils termux-api
```

- `nmap` 在未 root 的 Android 上只能做 TCP connect 扫描，请用 `-sT`，
  不要用需要 raw socket 的 `-sS`。
- `termux-api` 提供 `termux-clipboard-get` 等命令，可配合 `Bash` 使用。

## 安装

### 方式一：下载预编译包（推荐）

每个 release 附带 `aarch64-linux-android` 构建（Android 7+，仅依赖
`libc`/`libm`/`libdl`）：

```bash
pkg install -y curl tar
curl -LO https://github.com/ctkqiang/nezha_cyber/releases/latest/download/nezha-android-arm64.tar.gz
tar -xzf nezha-android-arm64.tar.gz
chmod +x nezha
./nezha
```

### 方式二：在 Termux 内编译

```bash
git clone https://github.com/ctkqiang/nezha_cyber.git
cd nezha_cyber
bash scripts/termux-build.sh
```

Termux 的 Rust 默认目标就是 `aarch64-linux-android`，通常不需要额外配置。
如果链接阶段报错，显式指定 Clang：

```bash
export CC="$PREFIX/bin/clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$PREFIX/bin/clang"
cargo build --release
```

也可以直接运行仓库里的脚本：

```bash
bash scripts/termux-setup.sh   # 安装依赖
bash scripts/termux-build.sh   # 编译并打印二进制路径
```

## 运行

```bash
export DEEPSEEK_TOKEN=sk-xxx
./nezha            # 预编译包
# 或 ./target/release/nezha   # 本地编译
```

- **鼠标捕获默认关闭**：触摸屏选中文本比鼠标事件更重要。
  需要点击时按 `F2` 或在启动时加 `--mouse`。
- 横屏 + 等宽中文字体体验最好。字体可通过 `Termux:Styling` 安装
  （Sarasa Mono、Noto Sans Mono CJK 等）。
- Termux 的额外按键栏可以发送 `Esc`、`Ctrl`、`Alt`、`Tab`、`←/→` 等。
- 权限模式在手机上不方便按 `Shift+Tab` 时，用隐藏扩展 `/mode <模式>`
  （不在 `/` 菜单显示，完整输入即可执行）：

```text
/mode plan              # 只读审计
/mode acceptEdits       # 自动接受编辑
/mode default           # 每次编辑/执行都询问
```

## 访问共享存储

```bash
termux-setup-storage
```

然后把目录加入配置（`examples/settings/settings-termux.json` 已给出示例）：

```json
{
  "permissions": {
    "additionalDirectories": ["/sdcard/Download", "/sdcard/Documents"]
  }
}
```

复制到 `.nezha/settings.local.json` 或 `~/.nezha/settings.json` 后，
`Read` / `Glob` / `Grep` 就能访问这些目录（`Bash` 本来就不做路径限制）。

## 移动端建议

| 场景 | 建议 |
| --- | --- |
| 网络不稳定 | 用 `-p` 无头模式配合 `--max-turns`，避免长时间交互 |
| 会话中断 | Termux 后台会被系统回收；重要结论及时 `/export` |
| 网络与出口 | 手机常连公共网络，注意出口 IP、流量归属与操作安全 |
| 扫描器 | `nmap -sT`、`curl` 等只读工具优先；避免暴力破解 |
| 电量 | 长时间扫描会耗电，建议插电并关闭省电限制 |
| 剪贴板 | 用 `termux-clipboard-get/set` 配合 `Bash` 工具 |

## 已知限制

- 未 root 时 `nmap` 不能做 SYN / OS 检测；`masscan` 等需要 raw socket 的工具不可用。
- 没有系统通知；权限弹窗只在 TUI 内显示。
- Termux 后台进程可能被 Android 杀死，长任务请分步执行。
- 预编译包只提供 `aarch64`（绝大多数现代设备）；armv7 / x86_64 设备请本地编译。

## 故障排查

| 现象 | 处理 |
| --- | --- |
| `openssl` 链接错误 | 0.2.1 起已移除 OpenSSL（改用 rustls），请确认代码是最新版 |
| `error: linker 'cc' not found` | `pkg install clang`，并设置上面的 `CC` / `CARGO_TARGET_..._LINKER` |
| 中文错位 / 方块 | 安装等宽中文字体；在 `Termux:Styling` 中切换 |
| 方向键或 Esc 无效 | 使用 Termux 额外按键栏，或外接键盘 |
| 无法写 `~/.nezha` | `echo $HOME` 应为 Termux home；检查磁盘空间 |
| 编译时内存不足 / 进程被杀 | 脚本已限制 `CARGO_BUILD_JOBS=2`；仍失败时加 `CARGO_PROFILE_RELEASE_LTO=false bash scripts/termux-build.sh -j 1` |
| API 请求失败 | `pkg install ca-certificates`；`nezha doctor` 自检 |
| 企业代理 / 自签 CA | 使用内置 Mozilla 根证书；需要系统根证书时把 `rustls-tls` 换成 `rustls-tls-native-roots` 重新编译 |
| 屏幕太窄 | 横屏；窄屏下状态栏会自动隐藏词元/费用等次要信息 |
