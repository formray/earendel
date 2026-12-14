#!/bin/bash
# Development only: wraps the debug shell in an .app (its own bundle id) so it runs as a Mac app
# can be driven and screenshotted. Resources holds only the app icon (AppIcon.icns, the Swift app's, from
# app/icons/make-icns.sh): without mac-setup.sh there, setup is skipped and the shell waits for a host
# started by hand (EARENDEL_SHELL_PORT, EARENDEL_SUPPORT_DIR). Output: shell/target/dev/.
set -euo pipefail
cd "$(dirname "$0")"
CARGO_TARGET_DIR="$PWD/target" cargo build -p earendel-shell --offline -q
APP="$PWD/target/dev/Earendel Shell Dev.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/debug/earendel-shell "$APP/Contents/MacOS/Earendel"
cp app/icons/icon.icns "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Earendel</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleIdentifier</key><string>com.formray.earendel.shell.dev</string>
<key>CFBundleName</key><string>Earendel Shell Dev</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.5.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>
</dict></plist>
PLIST
codesign --force --sign - "$APP" >/dev/null 2>&1
bash check-bundle-icon.sh "$APP" >/dev/null
echo "$APP"
