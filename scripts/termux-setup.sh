#!/data/data/com.termux/files/usr/bin/bash
# Termux 依赖安装脚本（在 Termux 内运行）
#
#   bash scripts/termux-setup.sh
#
# 只安装编译与运行所需的最小依赖；扫描工具另见 docs/TERMUX.md。

set -euo pipefail

if [ -z "${TERMUX_VERSION:-}" ] && ! printf '%s' "${PREFIX:-}" | grep -q 'com.termux'; then
    echo "这个脚本用于 Termux（Android）。桌面环境请按 README 安装 Rust。" >&2
    exit 1
fi

echo "==> 更新包索引"
pkg update -y

echo "==> 安装编译依赖"
pkg install -y rust clang make pkg-config git ca-certificates

echo
echo "==> 版本检查"
cargo --version
rustc --version
clang --version | head -n 1

echo
echo "完成。下一步："
echo "  bash scripts/termux-build.sh"
echo
echo "扫描工具（可选）："
echo "  pkg install -y curl nmap python dnsutils"
echo "  # nmap 在未 root 的设备上用 -sT（TCP connect）"
