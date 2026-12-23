#!/bin/bash
# 用法：./scripts/package-macos.sh [--debug]
# 在本机打包并临时签名，不使用开发者证书，也不上传公证。
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
  echo '用法：./scripts/package-macos.sh [--debug]'
  echo '默认输出 target/release/1516归档助手.app，加 --debug 输出到 target/debug。'
}
if (( $# > 1 )); then usage >&2; exit 2; fi
case "${1:-}" in
  '') profile=release ;;
  --debug) profile=debug ;;
  -h|--help) usage; exit 0 ;;
  *) usage >&2; exit 2 ;;
esac
if [[ $(uname -s) != Darwin ]]; then
  echo '请在安装了 Xcode 命令行工具和 Rust 的 macOS 上运行。' >&2
  exit 1
fi

config=desktop/tauri.conf.json
name=$(plutil -extract productName raw -o - "$config")
identifier=$(plutil -extract identifier raw -o - "$config")
version=$(plutil -extract version raw -o - "$config")
binary=doc-archive-desktop
export CARGO_TARGET_DIR="$PWD/target"
export MACOSX_DEPLOYMENT_TARGET=13.0
if [[ $profile == release ]]; then
  cargo build --locked --release -p "$binary"
else
  cargo build --locked -p "$binary"
fi

output="$CARGO_TARGET_DIR/$profile"
app="$output/$name.app"
contents="$app/Contents"
plist="$contents/Info.plist"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 "$output/$binary" "$contents/MacOS/$binary"
install -m 644 desktop/icons/icon.icns "$contents/Resources/icon.icns"
plutil -create xml1 "$plist"
plutil -insert CFBundleName -string "$name" "$plist"
plutil -insert CFBundleDisplayName -string "$name" "$plist"
plutil -insert CFBundleIdentifier -string "$identifier" "$plist"
plutil -insert CFBundleExecutable -string "$binary" "$plist"
plutil -insert CFBundleIconFile -string icon.icns "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"
plutil -insert LSMinimumSystemVersion -string "$MACOSX_DEPLOYMENT_TARGET" "$plist"
plutil -insert CFBundleDevelopmentRegion -string zh_CN "$plist"
plutil -insert LSApplicationCategoryType -string public.app-category.productivity "$plist"
plutil -insert NSHighResolutionCapable -bool true "$plist"
plutil -lint "$plist"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"
printf '已生成 %s\n' "$app"
