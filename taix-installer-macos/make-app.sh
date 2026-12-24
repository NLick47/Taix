#!/bin/bash
# 组装 TaixSetup.app（首次启动设置助手）：SwiftUI 助手 + LZMA 压缩的 TaixTools payload + 图标 + 签名
#
# 用法：taix-installer-macos/make-app.sh <payload_dir> <output_dir> <version>
#   <payload_dir> 需包含 TaixTools/
#   → <output_dir>/TaixSetup.app
#
# 环境变量：
#   CODESIGN_IDENTITY  "-"（默认，ad-hoc）或 Developer ID Application 证书名
set -euo pipefail

PAYLOAD_DIR="${1:?用法: make-app.sh <payload_dir> <output_dir> <version>}"
OUTPUT_DIR="${2:?用法: make-app.sh <payload_dir> <output_dir> <version>}"
VERSION="${3:?用法: make-app.sh <payload_dir> <output_dir> <version>}"

PROJECT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "$PROJECT_DIR/.." && pwd)"
IDENTITY="${CODESIGN_IDENTITY:--}"

if [ ! -d "$PAYLOAD_DIR/TaixTools" ]; then
    echo "ERROR: payload 目录必须包含 TaixTools：$PAYLOAD_DIR" >&2
    exit 1
fi

mkdir -p "$OUTPUT_DIR"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd)"
APP="$OUTPUT_DIR/TaixSetup.app"
RESOURCES="$APP/Contents/Resources"
MACOS="$APP/Contents/MacOS"

echo "[setup] 构建 SwiftUI 设置助手..."
swift build -c release --package-path "$PROJECT_DIR" -Xswiftc -Osize -Xlinker -dead_strip 2>&1 | tail -3
BIN_PATH="$(swift build -c release --show-bin-path --package-path "$PROJECT_DIR")/TaixSetup"
if [ ! -f "$BIN_PATH" ]; then
    echo "ERROR: 未找到编译产物：$BIN_PATH" >&2
    exit 1
fi

rm -rf "$APP"
mkdir -p "$MACOS" "$RESOURCES"

cp "$BIN_PATH" "$MACOS/TaixSetup"
chmod 755 "$MACOS/TaixSetup"
strip "$MACOS/TaixSetup" 2>/dev/null || true

ICON_SRC="$ROOT_DIR/taix-shell/resources/icons/taix.icns"
if [ -f "$ICON_SRC" ]; then
    cp "$ICON_SRC" "$RESOURCES/AppIcon.icns"
else
    echo "WARN: 未找到图标 $ICON_SRC" >&2
fi

# 找系统自带的 Apple Archive 工具（macOS 11+）
AA_BIN=""
for candidate in /usr/bin/aa /usr/bin/yaa "$(command -v aa 2>/dev/null || true)" "$(command -v yaa 2>/dev/null || true)"; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
        AA_BIN="$candidate"
        break
    fi
done
if [ -z "$AA_BIN" ]; then
    echo "ERROR: 未找到 Apple Archive 工具（aa / yaa）" >&2
    exit 1
fi

echo "[setup] 压缩后台组件（LZMA / Apple Archive）..."
ARCHIVE_NAME="payload.aar"
ARCHIVE_PATH="$RESOURCES/$ARCHIVE_NAME"
# 以 payload 目录为根打包：归档内顶层为 TaixTools/
"$AA_BIN" archive -a lzma -b 8m -d "$PAYLOAD_DIR" -o "$ARCHIVE_PATH"

COMPRESSED_BYTES="$(stat -f%z "$ARCHIVE_PATH")"
UNCOMPRESSED_BYTES="$(find "$PAYLOAD_DIR" -type f -exec stat -f%z {} + | awk '{s+=$1} END {printf "%d", s+0}')"
SHA256="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"

cat > "$RESOURCES/payload.json" <<EOF
{
  "version": "$VERSION",
  "archive": "$ARCHIVE_NAME",
  "compression": "lzma",
  "compressedBytes": $COMPRESSED_BYTES,
  "uncompressedBytes": $UNCOMPRESSED_BYTES,
  "sha256": "$SHA256"
}
EOF

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Taix Setup</string>
    <key>CFBundleExecutable</key>
    <string>TaixSetup</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.taix.setup</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Taix Setup</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>MIT License · https://github.com/NLick47/Taix</string>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
</dict>
</plist>
EOF

mkdir -p "$RESOURCES/zh-Hans.lproj" "$RESOURCES/en.lproj"
cat > "$RESOURCES/zh-Hans.lproj/InfoPlist.strings" <<'EOF'
"CFBundleDisplayName" = "Taix 设置助手";
"CFBundleName" = "Taix 设置助手";
EOF
cat > "$RESOURCES/en.lproj/InfoPlist.strings" <<'EOF'
"CFBundleDisplayName" = "Taix Setup";
"CFBundleName" = "Taix Setup";
EOF

echo "[setup] 签名（identity: ${IDENTITY}）..."
if [ "$IDENTITY" != "-" ]; then
    codesign --force --options runtime --timestamp --sign "$IDENTITY" "$APP"
else
    codesign --force --sign - "$APP"
fi

if codesign --verify --strict "$APP" >/dev/null 2>&1; then
    echo "[setup] 签名校验通过"
else
    echo "WARN: codesign --verify 未通过：$APP" >&2
fi

RAW_MB="$(awk -v b="$UNCOMPRESSED_BYTES" 'BEGIN { printf "%.1f", b/1048576 }')"
COMP_MB="$(awk -v b="$COMPRESSED_BYTES" 'BEGIN { printf "%.1f", b/1048576 }')"
echo "[setup] 完成：${APP}（payload ${COMP_MB} MB / 未压缩 ${RAW_MB} MB）"
