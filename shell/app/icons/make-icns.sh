#!/bin/bash
# Makes shell/app/icons/icon.icns from the brand's app icon, with the Swift app's own recipe
# (scripts/build-mac-app.sh, AppIcon.icns): the same 1024 px source, every size from 16 to 512 at 1x
# and 2x. Tauri reads it at compile time (tauri.conf.json bundle.icon: the Dock icon of a debug build)
# and shell/dev-app.sh puts it in the dev bundle as AppIcon.icns. The release bundle takes AppIcon.icns
# from the Swift build's Resources. icon.png (256 px, RGBA as Tauri requires for the window icon) is the
# same picture and stays as it is. Run again when assets/brand/final/earendel-app-icon-1024.png changes.
set -euo pipefail
cd "$(dirname "$0")/../../.."
ICON_SRC="assets/brand/final/earendel-app-icon-1024.png"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
ICONSET="$TMP/AppIcon.iconset"
mkdir -p "$ICONSET"
for base in 16 32 128 256 512; do
  sips -z "$base" "$base" "$ICON_SRC" --out "$ICONSET/icon_${base}x${base}.png" >/dev/null
  sips -z $((base * 2)) $((base * 2)) "$ICON_SRC" --out "$ICONSET/icon_${base}x${base}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o shell/app/icons/icon.icns
echo shell/app/icons/icon.icns
