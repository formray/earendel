#!/bin/bash
# Checks that an Earendel .app carries its icon the way Finder, the Dock, ⌘-Tab and About read it:
# Info.plist names CFBundleIconFile, Contents/Resources holds that .icns, and the .icns has every size
# of a macOS icon set (16 to 512 at 1x and 2x, so up to 1024 px), each with the pixels its name says.
# Without it macOS shows the generic app icon (Giuseppe, 2026-12-04, «Earendel Shell Dev.app»).
#   shell/check-bundle-icon.sh <path to the .app>
set -euo pipefail
APP="${1:?usage: check-bundle-icon.sh <path to the .app>}"
fail() { echo "check-bundle-icon: $*" >&2; exit 1; }
PLIST="$APP/Contents/Info.plist"
[ -f "$PLIST" ] || fail "no Info.plist in $APP"
NAME="$(/usr/libexec/PlistBuddy -c "Print :CFBundleIconFile" "$PLIST" 2>/dev/null)" || fail "Info.plist has no CFBundleIconFile"
case "$NAME" in *.icns) ;; *) NAME="$NAME.icns" ;; esac
ICNS="$APP/Contents/Resources/$NAME"
[ -f "$ICNS" ] || fail "CFBundleIconFile names $NAME, but Contents/Resources has no such file"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
iconutil -c iconset "$ICNS" -o "$OUT/i.iconset" 2>/dev/null || fail "$NAME is not a readable .icns"
for base in 16 32 128 256 512; do
  for scale in 1 2; do
    suffix=""
    [ "$scale" = 1 ] || suffix="@2x"
    file="icon_${base}x${base}${suffix}.png"
    [ -f "$OUT/i.iconset/$file" ] || fail "$NAME has no $file"
    want=$((base * scale))
    got="$(sips -g pixelWidth "$OUT/i.iconset/$file" | awk '/pixelWidth/ {print $2}')"
    [ "$got" = "$want" ] || fail "$NAME's $file is $got px wide, not $want"
  done
done
echo "check-bundle-icon: $APP carries $NAME with every size up to 1024 px"
