#!/usr/bin/env bash
# One app for Apple silicon and Intel, in a disk image: packaging/macos.sh 0.6.0
set -euo pipefail
version=$1
cd "$(dirname "$0")/.."
app="target/pack/C.A.S.A.K.app"
rm -rf target/pack && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist

lipo -create -output "$app/Contents/MacOS/casak" \
  target/aarch64-apple-darwin/release/casak target/x86_64-apple-darwin/release/casak

set=target/pack/casak.iconset
mkdir "$set"
for s in 16 32 128 256; do
  sips -z $s $s packaging/casak.png --out "$set/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) packaging/casak.png --out "$set/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Contents/Resources/casak.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>C.A.S.A.K.</string>
  <key>CFBundleDisplayName</key><string>C.A.S.A.K.</string>
  <key>CFBundleIdentifier</key><string>io.github.gnolnos.casak</string>
  <key>CFBundleExecutable</key><string>casak</string>
  <key>CFBundleIconFile</key><string>casak</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

# Signed for this file only, not with an Apple developer account: macOS asks before the first start.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

mkdir target/pack/image
cp -R "$app" LICENSE-MIT LICENSE-APACHE target/pack/image/
ln -s /Applications target/pack/image/Applications
hdiutil create -volname "C.A.S.A.K." -srcfolder target/pack/image -ov -format UDZO "dist/casak-$version-macos-universal.dmg"
