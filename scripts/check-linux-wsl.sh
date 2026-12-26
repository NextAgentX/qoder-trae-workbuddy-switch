#!/usr/bin/env bash
# Linux 一键验证脚本（Windows 上经 scripts/check-linux-wsl.ps1 进 WSL Ubuntu；
# 也可在 Linux CI / 容器里直接 `bash scripts/check-linux-wsl.sh`）。
#
# 覆盖「Windows 上 `--target x86_64-unknown-linux-gnu` 交叉 check 会被
# buddy-switch-vault 的 vendored OpenSSL build script（缺 perl/make）卡住」之外
# 的真实 Linux 编译与运行路径：
#   1. buddy-switch-gateway 全部 target（含 #[cfg(unix)] 测试）在 Linux 上 `cargo check`；
#   2. observer 进程组 killpg 实测（`kill_process_tree`）；
#   3. WB Ready 日志 / socket 字节统计单测（`attach_ready_log`）；
#   4. buddy-switch-core lib 在 Linux 上 `cargo check`（不拉 core dev-deps 的 SQLCipher/OpenSSL）。
#
# 说明：
#   - 默认 `--locked`，不修改 Cargo.lock；
#   - 在 WSL（仓库位于 /mnt/<drive>/...）默认把 target 放到 WSL 的 /tmp，避免与 Windows
#     的 target 目录互相污染；Linux CI 未设 CARGO_TARGET_DIR 时仍用仓库内 target 以复用缓存；
#   - 可用环境变量 CARGO_TARGET_DIR 覆盖；WB_LINUX_SKIP_READY_TESTS=1 可跳过第 3 步。
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if ! command -v cargo >/dev/null 2>&1; then
  # 非登录 shell 下 rustup 环境可能没注入。
  if [ -f "$HOME/.cargo/env" ]; then
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  elif [ -x "$HOME/.cargo/bin/cargo" ]; then
    export PATH="$HOME/.cargo/bin:$PATH"
  fi
fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "check-linux-wsl: 找不到 cargo，请先在当前 Linux/WSL 环境安装 Rust 工具链（https://rustup.rs）。" >&2
  exit 127
fi

if [ -z "${CARGO_TARGET_DIR:-}" ] && [[ "$repo_root" == /mnt/* ]]; then
  export CARGO_TARGET_DIR="/tmp/wb-switch-linux-target"
fi

echo "== check-linux-wsl =="
echo "repo      : $repo_root"
echo "cargo     : $(cargo --version)"
echo "rustc     : $(rustc --version)"
echo "target dir: ${CARGO_TARGET_DIR:-$repo_root/target}"
echo "kernel    : $(uname -srm)"
echo

echo "[1/4] cargo check -p buddy-switch-gateway --all-targets --locked"
cargo check -p buddy-switch-gateway --all-targets --locked

echo
echo "[2/4] cargo test -p buddy-switch-gateway --lib --locked kill_process_tree -- --test-threads=1 --nocapture"
cargo test -p buddy-switch-gateway --lib --locked kill_process_tree -- --test-threads=1 --nocapture

if [ "${WB_LINUX_SKIP_READY_TESTS:-0}" != "1" ]; then
  echo
  echo "[3/4] cargo test -p buddy-switch-gateway --lib --locked attach_ready_log -- --test-threads=1 --nocapture"
  cargo test -p buddy-switch-gateway --lib --locked attach_ready_log -- --test-threads=1 --nocapture
else
  echo
  echo "[3/4] 已按 WB_LINUX_SKIP_READY_TESTS=1 跳过 attach_ready_log 单测"
fi

echo
echo "[4/4] cargo check -p buddy-switch-core --lib --locked"
cargo check -p buddy-switch-core --lib --locked

echo
echo "check-linux-wsl: 全部通过（gateway all-targets / killpg / ready 日志单测 / core lib）。"