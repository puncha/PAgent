#!/usr/bin/env bash
# 构建 PAgent 的发布包（在 Apple Silicon Mac 上运行）：
#   macOS arm64 → dist/pagent-v<ver>-macos-arm64.tar.gz（本机原生编译）
#   Windows x64 → dist/pagent-v<ver>-windows-x64.zip（cargo xwin 交叉编译）
#
# 用法：
#   scripts/release.sh [--only mac|windows] [--publish]
#
#   --only mac        只构建 macOS arm64 包
#   --only windows    只用 cargo xwin 交叉编译 Windows x64 包
#   --publish         构建后调用 gh 发布（release 已存在则 upload --clobber）
#
# 依赖：Rust（rustup）、Node.js / npm、cargo-xwin（cargo install cargo-xwin）、
#       打包用 zip（或 python3）、发布用 gh（GitHub CLI）。
# 交叉编译出来的 pagent.exe 无法在 Mac 上运行，发布前请在 Windows 上冒烟测试。
set -euo pipefail

usage() {
  cat <<'EOF'
用法：scripts/release.sh [--only mac|windows] [--publish]

  --only mac|windows  只构建指定平台的产物（默认两个平台都构建）
  --publish           构建后调用 gh 发布 GitHub Release
  -h, --help          显示本帮助
EOF
}

ONLY=""
PUBLISH=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --only)
      if [[ $# -lt 2 ]]; then
        echo "error: --only 需要参数 mac 或 windows" >&2
        exit 2
      fi
      ONLY="$2"
      shift 2
      ;;
    --only=*)
      ONLY="${1#--only=}"
      shift
      ;;
    --publish)
      PUBLISH=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: 未知参数：$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$ONLY" in
  ""|mac|windows) ;;
  *)
    echo "error: --only 只接受 mac 或 windows（收到：$ONLY）" >&2
    exit 2
    ;;
esac

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$VERSION" ]]; then
  echo "error: 无法从 Cargo.toml 读取 [workspace.package] 的版本号" >&2
  exit 1
fi
echo "PAgent 版本：$VERSION"

# 1. 前端（必须先于 cargo 构建：前端产物通过 rust-embed 编进二进制）
echo "==> 构建前端（npm --prefix web run build）"
npm --prefix web run build

if [[ ! -f web/dist/index.html ]]; then
  echo "error: 缺少 web/dist/index.html：前端构建没有产出 index.html，无法继续打包" >&2
  exit 1
fi
if ! grep -q 'assets/' web/dist/index.html || ! grep -q 'id="app"' web/dist/index.html; then
  echo "error: web/dist/index.html 看起来不是有效的 Vite 构建产物（缺少 assets/ 或 #app）" >&2
  exit 1
fi

if [[ "${SKIP_TESTS:-0}" != "1" ]]; then
  echo "==> 运行测试（cargo test --workspace）"
  cargo test --workspace --quiet
  echo "==> 运行前端测试（npm --prefix web test）"
  npm --prefix web test
fi

DIST="$REPO_ROOT/dist"
mkdir -p "$DIST"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

MAC_ARTIFACT=""
WIN_ARTIFACT=""

build_mac() {
  if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "error: macOS 包需要在 Apple Silicon Mac 上构建（当前系统：$(uname -s)）" >&2
    exit 1
  fi
  echo "==> 编译 macOS arm64（cargo build --release --target aarch64-apple-darwin -p pagent）"
  if ! rustup target list --installed 2>/dev/null | grep -qx 'aarch64-apple-darwin'; then
    rustup target add aarch64-apple-darwin
  fi
  cargo build --release --target aarch64-apple-darwin -p pagent

  local bin="target/aarch64-apple-darwin/release/pagent"
  if [[ ! -f "$bin" ]]; then
    echo "error: 未找到构建产物 $bin" >&2
    exit 1
  fi

  local stage="$STAGE/mac"
  mkdir -p "$stage"
  cp "$bin" "$stage/pagent"
  chmod +x "$stage/pagent"
  cp README.md "$stage/README.md"

  MAC_ARTIFACT="$DIST/pagent-v$VERSION-macos-arm64.tar.gz"
  rm -f "$MAC_ARTIFACT"
  tar -czf "$MAC_ARTIFACT" -C "$stage" pagent README.md
  echo "    已生成 $MAC_ARTIFACT"
}

build_windows() {
  echo "==> 交叉编译 Windows x64（cargo xwin build --release --target x86_64-pc-windows-msvc -p pagent）"
  if ! command -v cargo >/dev/null 2>&1 || ! cargo xwin --version >/dev/null 2>&1; then
    echo "error: 未找到 cargo-xwin。请先安装：cargo install cargo-xwin" >&2
    exit 1
  fi
  if ! rustup target list --installed 2>/dev/null | grep -qx 'x86_64-pc-windows-msvc'; then
    rustup target add x86_64-pc-windows-msvc
  fi
  cargo xwin build --release --target x86_64-pc-windows-msvc -p pagent

  local bin="target/x86_64-pc-windows-msvc/release/pagent.exe"
  if [[ ! -f "$bin" ]]; then
    echo "error: 未找到构建产物 $bin" >&2
    exit 1
  fi

  local stage="$STAGE/win"
  mkdir -p "$stage"
  cp "$bin" "$stage/pagent.exe"
  cp README.md "$stage/README.md"

  WIN_ARTIFACT="$DIST/pagent-v$VERSION-windows-x64.zip"
  rm -f "$WIN_ARTIFACT"
  if command -v zip >/dev/null 2>&1; then
    (cd "$stage" && zip -q -X "$WIN_ARTIFACT" pagent.exe README.md)
  else
    python3 - "$stage" "$WIN_ARTIFACT" <<'PY'
import os
import sys
import zipfile

stage, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zf:
    for name in ("pagent.exe", "README.md"):
        zf.write(os.path.join(stage, name), name)
PY
  fi
  echo "    已生成 $WIN_ARTIFACT"
}

case "$ONLY" in
  mac)
    build_mac
    ;;
  windows)
    build_windows
    ;;
  "")
    build_mac
    build_windows
    ;;
esac

# 校验和：覆盖 dist/ 下所有平台的发布产物
echo "==> 生成 dist/SHA256SUMS.txt"
SUMS="$DIST/SHA256SUMS.txt"
TMP_SUMS="$STAGE/SHA256SUMS.txt"
: > "$TMP_SUMS"
for f in "$DIST"/pagent-v*-macos-arm64.tar.gz "$DIST"/pagent-v*-windows-x64.zip; do
  [[ -f "$f" ]] || continue
  base="$(basename "$f")"
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$DIST" && sha256sum "$base") >> "$TMP_SUMS"
  else
    (cd "$DIST" && shasum -a 256 "$base") >> "$TMP_SUMS"
  fi
done
mv "$TMP_SUMS" "$SUMS"
cat "$SUMS"

if [[ "$PUBLISH" -eq 1 ]]; then
  TAG="v$VERSION"
  if ! command -v gh >/dev/null 2>&1; then
    echo "error: 未找到 gh（GitHub CLI），无法发布" >&2
    exit 1
  fi

  FILES=()
  if [[ -n "$MAC_ARTIFACT" && -f "$MAC_ARTIFACT" ]]; then
    FILES+=("$MAC_ARTIFACT")
  fi
  if [[ -n "$WIN_ARTIFACT" && -f "$WIN_ARTIFACT" ]]; then
    FILES+=("$WIN_ARTIFACT")
  fi
  if [[ ${#FILES[@]} -eq 0 ]]; then
    echo "error: 没有可发布的本次构建产物" >&2
    exit 1
  fi

  echo "==> 发布到 GitHub Release $TAG（gh）"
  if gh release view "$TAG" >/dev/null 2>&1; then
    echo "    release $TAG 已存在，上传并覆盖"
    gh release upload "$TAG" "${FILES[@]}" --clobber
  else
    echo "    创建 release $TAG"
    gh release create "$TAG" "${FILES[@]}" --title "PAgent $TAG" --generate-notes
  fi
fi

echo ""
echo "完成。产物："
[[ -n "$MAC_ARTIFACT" ]] && echo "  $MAC_ARTIFACT"
[[ -n "$WIN_ARTIFACT" ]] && echo "  $WIN_ARTIFACT"
echo "  $SUMS"
