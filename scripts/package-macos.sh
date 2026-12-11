#!/bin/bash
# 把 release 版可执行文件打包成可直接双击的 岛仔.app。
#
# 做法与 Windows 侧的 installer 对应：Windows 用 NSIS 生成安装包，macOS 用
# 标准的 .app bundle —— 有 Info.plist 与图标，双击即开，也能拖进「应用程序」。
#
# 用法：
#   scripts/package-macos.sh            打包到 dist/岛仔.app
#   scripts/package-macos.sh --open     打包后立刻打开
set -euo pipefail

cd "$(dirname "$0")/.."

BIN="target/release/daozai"
APP="dist/岛仔.app"
BUNDLE_ID="asia.redbrick.daozai"
VERSION="$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"(.*)".*/\1/')"

if [ ! -x "$BIN" ]; then
    echo "找不到 ${BIN}，先跑：cargo build --release" >&2
    exit 1
fi

rm -rf "${APP}"
mkdir -p "${APP}/Contents/MacOS" "${APP}/Contents/Resources"

cp "$BIN" "${APP}/Contents/MacOS/daozai"

# 图标：从 1024 的原始 logo 生成 .icns，供访达与「应用程序」显示。
ICONSET="$(mktemp -d)/daozai.iconset"
mkdir -p "$ICONSET"
for size in 16 32 64 128 256 512; do
    sips -z $size $size assets/daozai-logo.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z $double $double assets/daozai-logo.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "${APP}/Contents/Resources/daozai.icns"
rm -rf "$(dirname "$ICONSET")"

cat > "${APP}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>岛仔</string>
    <key>CFBundleDisplayName</key><string>岛仔</string>
    <key>CFBundleExecutable</key><string>daozai</string>
    <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
    <key>CFBundleVersion</key><string>${VERSION}</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>daozai</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <!-- 岛仔是菜单栏 + 悬浮窗工具，不需要 Dock 图标与常规窗口菜单。 -->
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>MIT License</string>
</dict>
</plist>
PLIST

# 签名：这决定钥匙串授权能不能跨重新构建保留。
#
# macOS 钥匙串的「始终允许」记录的是程序的**代码签名身份**（cdhash）。ad-hoc 签名
# 每次重建都产生新的 cdhash，系统就把新版当成另一个程序，已记录的授权全部失效，
# 于是每改一次代码就要重新输一遍登录密码、重新点一次「始终允许」——表现正是
# 「输入密码点始终允许之后还是反复出现」。
#
# 用稳定的开发者证书签名后，cdhash 之外的授权依据（证书 + bundle id）不变，
# 授权记录可以一直复用。优先用本机 Apple Development 证书；没有证书才退回 ad-hoc，
# 并提示用户这会导致每次重建都要重新授权。
IDENTITY="${DAOZAI_CODESIGN_IDENTITY:-}"
if [ -z "$IDENTITY" ]; then
    IDENTITY="$(security find-identity -v -p codesigning 2>/dev/null \
        | sed -n 's/.*"\(Apple Development: .*\)"/\1/p' | head -1)"
fi

if [ -n "$IDENTITY" ]; then
    # --options runtime 与本机自用无关，但保留 entitlements 缺失时的最小签名即可。
    if codesign --force --deep --sign "$IDENTITY" "${APP}" >/dev/null 2>&1; then
        echo "已用证书签名：${IDENTITY}"
        echo "提示：首次读取钥匙串仍需授权一次，此后重新构建不会再反复弹窗。"
    else
        echo "提示：证书签名失败，退回临时签名（重建后可能需要重新授权钥匙串）。" >&2
        codesign --force --deep --sign - "${APP}" >/dev/null 2>&1 || true
    fi
else
    codesign --force --deep --sign - "${APP}" >/dev/null 2>&1 || \
        echo "提示：本机无法临时签名，首次打开可能需要在「系统设置 → 隐私与安全性」里放行。" >&2
    echo "提示：本机没有开发者证书，使用临时签名——每次重新构建都会改变签名身份，" >&2
    echo "      导致密钥串「始终允许」反复失效。设置 DAOZAI_CODESIGN_IDENTITY=… 可避免。" >&2
fi

echo "已生成：${APP}（版本 ${VERSION}）"

if [ "${1:-}" = "--open" ]; then
    open "${APP}"
fi