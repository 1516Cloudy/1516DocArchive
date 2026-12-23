#!/bin/bash
# Compile into a staging directory only. No installation, registration or hardware access.
set -eu
if [ "$#" != 1 ]; then echo '用法：bash build.sh <暂存目录>' >&2; exit 2; fi
out="$1/Contents"
base="$(cd "$(dirname "$0")" && pwd)"
name=cloud.1516.docarchive.fan
mkdir -p "$out/MacOS" "$out/Library/LaunchDaemons"
plutil -lint "$base/$name.plist"
xcrun clang -mmacosx-version-min=13 -fobjc-arc -fblocks -Wall -Wextra -Werror -O2 \
  -framework Foundation -framework IOKit -framework Security \
  "$base/main.m" "$base/Lease.m" "$base/../sensors.m" -o "$out/MacOS/$name"
install -m 644 "$base/$name.plist" "$out/Library/LaunchDaemons/$name.plist"
