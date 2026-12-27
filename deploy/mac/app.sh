#!/bin/sh
# Make NAME.dmg with 7 Wonders.app, on a Mac: deploy/mac/app.sh PROGRAM NAME. PROGRAM is the server.
set -eu
top=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/disk/7 Wonders.app/Contents"
version=$(sed -n 's/.*version: "\([0-9.]*\)".*/\1/p' "$top/web/js/releases.js" | head -1)
mkdir -p "$app/MacOS" "$app/Resources" "$work/icon.iconset"

for cpu in arm64 x86_64; do
    swiftc -O -swift-version 5 -target "$cpu-apple-macos11.3" -o "$work/$cpu" "$top/deploy/mac/app.swift"
done
lipo -create -output "$app/MacOS/7 Wonders" "$work/arm64" "$work/x86_64"

for size in 16 32 128 256; do
    sips -z $size $size "$top/web/app-icon.png" --out "$work/icon.iconset/icon_${size}x$size.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$top/web/app-icon.png" --out "$work/icon.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns -o "$app/Resources/icon.icns" "$work/icon.iconset"

cp "$1" "$app/Resources/seven-wonders"
cp -R "$top/web" "$top/THIRD_PARTY_NOTICES.md" "$app/Resources/"
if [ -f "$top/LICENSE" ]; then cp "$top/LICENSE" "$app/Resources/"; fi
cat >"$app/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.thejacklau.7wonders</string>
  <key>CFBundleName</key><string>7 Wonders</string>
  <key>CFBundleExecutable</key><string>7 Wonders</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.3</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.board-games</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>
</dict></plist>
EOF
# Without a developer account this signature only says that nothing changed since. Apple's chips run nothing without one.
codesign --force --sign - "$app/Resources/seven-wonders"
codesign --force --sign - "$work/disk/7 Wonders.app"
ln -s /Applications "$work/disk/Applications"
# macOS sometimes still reads the new files and says "Resource busy". Then a later try works.
tries=1
until hdiutil create -ov -volname "7 Wonders" -srcfolder "$work/disk" -format UDZO "$2.dmg"; do
    [ $tries -lt 5 ] || exit 1
    tries=$((tries + 1))
    sleep 5
done
