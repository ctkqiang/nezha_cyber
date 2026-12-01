#!/data/data/com.termux/files/usr/bin/bash
# 在 Termux 中编译 nezha
#
#   bash scripts/termux-build.sh             # release
#   bash scripts/termux-build.sh --offline   # 透传额外参数给 cargo

set -euo pipefail

PREFIX="${PREFIX:-/data/data/com.termux/files/usr}"
export PATH="$PREFIX/bin:$PATH"

# 手机内存有限，默认并行度降到 2（可用 CARGO_BUILD_JOBS 覆盖）
if [ -z "${CARGO_BUILD_JOBS:-}" ]; then
    export CARGO_BUILD_JOBS=2
fi

if [ ! -x "$PREFIX/bin/clang" ]; then
    echo "缺少 clang，请先运行：bash scripts/termux-setup.sh" >&2
    exit 1
fi

# Termux 的 Rust 默认目标就是 aarch64-linux-android；显式指定链接器更稳。
export CC="${CC:-$PREFIX/bin/clang}"
export AR="${AR:-$PREFIX/bin/llvm-ar}"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="${CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER:-$CC}"
export CC_aarch64_linux_android="${CC_aarch64_linux_android:-$CC}"
export AR_aarch64_linux_android="${AR_aarch64_linux_android:-$AR}"

echo "==> cargo build --release $*"
cargo build --release "$@"

BINARY="target/release/nezha"
if [ -x "$BINARY" ]; then
    echo
    echo "构建完成：$PWD/$BINARY"
    ls -lh "$BINARY"
    echo
    echo "运行："
    echo "  export DEEPSEEK_TOKEN=sk-xxx"
    echo "  $BINARY --no-mouse"
else
    echo "未找到 $BINARY，请检查上面的编译输出。" >&2
    exit 1
fi
