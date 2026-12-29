#!/usr/bin/env bash
#
# OpenLiterature 本地测试套件 —— 代码与功能验证的唯一入口。
#
# GitHub Actions 只做流程编排（版本 PR、发布构建、站点部署），不再跑任何代码
# 或功能测试；PR 合并前必须在本机跑通本脚本。
#
# 用法：
#   scripts/test.sh                 全量：格式 + clippy + 单元测试 + release 构建
#                                   + Windows 交叉检查 + web 构建#   scripts/test.sh --quick         开发循环：格式 + clippy + 单元测试
#   scripts/test.sh --skip-windows  跳过 Windows 交叉检查（没装 cargo-xwin 时）
#   scripts/test.sh --skip-web      跳过 web 构建
#
# 依赖：
#   - Rust stable；Windows 检查需要 `rustup target add x86_64-pc-windows-msvc`
#   - cargo-xwin：`cargo install --locked cargo-xwin`
#   - llvm-rc（Windows 资源编译，gpui 的 build script 需要），任一即可：
#       conda create -y -n xwin -c conda-forge llvm-tools lld
#       brew install llvm
#     首次运行会自动下载 Windows SDK/CRT 到 ~/Library/Caches/cargo-xwin
#   - web 构建：Node 22+ + npm
#
set -euo pipefail

cd "$(dirname "$0")/.."

# macOS 上 CommandLineTools 的 clang/xcrun 需要显式指定 developer dir。
if [[ -z "${DEVELOPER_DIR:-}" && -d /Library/Developer/CommandLineTools ]]; then
  export DEVELOPER_DIR=/Library/Developer/CommandLineTools
fi

QUICK=0
SKIP_WINDOWS=0
SKIP_WEB=0
for arg in "$@"; do
  case "$arg" in
    --quick) QUICK=1 ;;
    --skip-windows) SKIP_WINDOWS=1 ;;
    --skip-web) SKIP_WEB=1 ;;
    -h | --help)
      awk 'NR == 1 { next } /^set -euo pipefail$/ { exit } { sub(/^# ?/, ""); print }' "$0"
      exit 0
      ;;
    *)
      echo "未知参数：$arg（--quick / --skip-windows / --skip-web）" >&2
      exit 2
      ;;
  esac
done

# GPUI 默认在构建期用 `xcrun metal` 编译着色器；只有 CommandLineTools 时没有
# metal 工具，改用 runtime_shaders 特性，在运行期编译。装了完整 Xcode 的机器
# 走默认路径，与发布构建一致。
FEATURES=()
if [[ "$(uname -s)" == "Darwin" ]] && ! xcrun --find metal >/dev/null 2>&1; then
  FEATURES=(--features gpui_platform/runtime_shaders)
fi

step() {
  printf '\n\033[1;34m==> %s\033[0m\n' "$1"
  shift
  "$@"
}

step "格式检查 cargo fmt --check" cargo fmt --all -- --check
# 存量代码有 200+ 条 clippy 告警，暂时只报告不阻断；清干净后再加 `-- -D warnings`。
step "Clippy" cargo clippy --locked --all-targets ${FEATURES[@]+"${FEATURES[@]}"}
step "单元测试" cargo test --locked ${FEATURES[@]+"${FEATURES[@]}"}

if [[ $QUICK -eq 0 ]]; then
  step "Release 构建" cargo build --release --locked ${FEATURES[@]+"${FEATURES[@]}"}
fi

if [[ $QUICK -eq 0 && $SKIP_WINDOWS -eq 0 ]]; then
  if ! command -v cargo-xwin >/dev/null 2>&1; then
    echo "缺少 cargo-xwin，无法验证 Windows 目标。" >&2
    echo "安装：cargo install --locked cargo-xwin" >&2
    exit 1
  fi
  # Windows 目标要编译 gpui 的资源脚本，需要 llvm-rc / llvm-lib / lld-link。
  # 依次尝试 conda 环境和 Homebrew LLVM（keg-only）。
  for llvm_bin in /opt/miniconda3/envs/xwin/bin "${CONDA_PREFIX:+$CONDA_PREFIX/bin}" /opt/homebrew/opt/llvm/bin; do
    if [[ -n "$llvm_bin" && -x "$llvm_bin/llvm-rc" ]]; then
      export PATH="$llvm_bin:$PATH"
      break
    fi
  done
  if ! command -v llvm-rc >/dev/null 2>&1; then
    echo "缺少 llvm-rc，无法编译 Windows 资源。" >&2
    echo "安装：conda create -y -n xwin -c conda-forge llvm-tools lld" >&2
    echo "或：  brew install llvm" >&2
    exit 1
  fi
  step "Windows 目标检查 cargo xwin check" \
    cargo xwin check --locked --bin openliterature --target x86_64-pc-windows-msvc
fi

if [[ $QUICK -eq 0 && $SKIP_WEB -eq 0 ]]; then
  step "web 构建" bash -c 'npm ci --prefix web && npm run build --prefix web'
fi

printf '\n\033[1;32m全部通过\033[0m\n'
