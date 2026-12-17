#!/bin/sh
# Builds "stepbro terminal.app" from the release binary: scripts/bundle-mac.sh [out-dir]
set -eu
cd "$(dirname "$0")/.."
out="${1:-target/release/bundle}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release
app="$out/stepbro terminal.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/stepbro-terminal "$app/Contents/MacOS/stepbro-terminal"

iconset=$(mktemp -d)/icon.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size ../build/icon-mac.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) ../build/icon-mac.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/icon.icns"

# Release builds answer step:// links; a development bundle leaves them to the installed app.
url_types=""
if [ "${STEPBRO_URL_SCHEME:-}" = "1" ]; then
  url_types='  <key>CFBundleURLTypes</key><array><dict><key>CFBundleURLName</key><string>stepbro workspace</string><key>CFBundleURLSchemes</key><array><string>step</string></array></dict></array>'
fi

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>stepbro terminal</string>
  <key>CFBundleDisplayName</key><string>stepbro terminal</string>
  <key>CFBundleIdentifier</key><string>com.stepbro.terminal.native</string>
  <key>CFBundleExecutable</key><string>stepbro-terminal</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
$url_types
</dict>
</plist>
PLIST
codesign --force --sign - "$app" >/dev/null 2>&1 || true
echo "$app"
