#!/bin/bash
# Builds the Tauri shell's Earendel.app beside the Swift one, never in its place: its own bundle
# identifier (com.formray.earendel.shell) and its own output folder (EARENDEL_SHELL_DIST, default
# dist-shell/). The executable is Contents/MacOS/Earendel and the helpers stay in Contents/Resources,
# because mac-setup.sh and the host's app watch (host/crates/host/src/app_watch.rs) look for exactly
# that layout.
#
# Contents/Resources is not assembled here: it is the Swift build's own, so nothing is duplicated.
#   EARENDEL_SHELL_RESOURCES_FROM=<a built Earendel.app>  take its Resources as they are (signed);
#   otherwise scripts/build-mac-app.sh builds one into <dist>/.swift-stage first.
#   EARENDEL_HOST_BIN_DIR=<dir>  replaces earendel-{host,migrate,engine,setup,documents} and optional voice/bin/earendel-tts in the copied
#   Resources (and re-signs them), e.g. a release build of a newer host than the source app's.
#   EARENDEL_CHAT_UI_DIST=<dir>  the built web chat (chat-ui/dist), copied to Resources/chat-ui.
#   EARENDEL_SHELL_TARGET_DIR=<absolute path>  override shell/target independently of the host.
#   EARENDEL_PREVIEW_MODELS_DIR=<absolute path>  private 0.8 build. Give it its own identity,
#   profile, preferences and Keychain services, using the existing models without automatic downloads.
# Then: notarize with scripts/notarize-mac-app.sh <dist> (it works on <dist>/Earendel.app).
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
VERSION="$(tr -d '[:space:]' < VERSION)"
DIST="${EARENDEL_SHELL_DIST:-dist-shell}"
IDENTITY="${EARENDEL_SIGNING_IDENTITY:-}"
identities="$(security find-identity -v -p codesigning | sed -n 's/^[^"]*"\(Developer ID Application: [^"]*\)".*/\1/p')"
if [ -z "$IDENTITY" ]; then
  if [ -z "$identities" ] || [ "$(printf '%s\n' "$identities" | wc -l)" -ne 1 ]; then
    echo "Set EARENDEL_SIGNING_IDENTITY to one available Developer ID Application identity." >&2
    exit 1
  fi
  IDENTITY="$identities"
elif ! grep -Fxq -- "$IDENTITY" <<< "$identities"; then
  echo "Configured Developer ID signing identity is unavailable." >&2
  exit 1
fi
mkdir -p "$DIST"
DIST="$(cd "$DIST" && pwd)"

SOURCE_APP="${EARENDEL_SHELL_RESOURCES_FROM:-}"
if [ -z "$SOURCE_APP" ]; then
  EARENDEL_DIST_DIR="$DIST/.swift-stage" EARENDEL_SIGNING_IDENTITY="$IDENTITY" bash scripts/build-mac-app.sh
  SOURCE_APP="$DIST/.swift-stage/Earendel.app"
fi
[ -f "$SOURCE_APP/Contents/Resources/mac-setup.sh" ] || { echo "No Resources/mac-setup.sh in $SOURCE_APP." >&2; exit 1; }

# The shell: release, UI embedded (custom-protocol), its own target folder.
SHELL_TARGET="${EARENDEL_SHELL_TARGET_DIR:-$ROOT/shell/target}"
[[ "$SHELL_TARGET" = /* ]] || { echo "Use an absolute EARENDEL_SHELL_TARGET_DIR." >&2; exit 1; }
BUNDLE_ID=com.formray.earendel.shell
if [ -n "${EARENDEL_PREVIEW_MODELS_DIR:-}" ]; then
  [[ "$EARENDEL_PREVIEW_MODELS_DIR" = /* && -d "$EARENDEL_PREVIEW_MODELS_DIR/offers" ]] || {
    echo "The preview needs an existing absolute models directory." >&2; exit 1;
  }
  BUNDLE_ID=com.formray.earendel.preview080
fi
(
  source scripts/release-paths.sh
  earendel_release_paths "$SHELL_TARGET"
  cd shell
  export TAURI_CONFIG="{\"identifier\":\"$BUNDLE_ID\"}"
  CARGO_TARGET_DIR="$SHELL_TARGET" MACOSX_DEPLOYMENT_TARGET=14.0 \
    cargo build --release --locked -p earendel-shell --features custom-protocol
)

BUILD="$(mktemp -d "$DIST/.build-XXXXXX")"
trap 'rm -rf "$BUILD"' EXIT
APP="$BUILD/Earendel.app"
mkdir -p "$APP/Contents/MacOS"
# ditto keeps the inner signatures, symlinks and extended attributes of the signed Resources.
ditto "$SOURCE_APP/Contents/Resources" "$APP/Contents/Resources"
# A resource donor can predate the native PDF reader. Build its companion
# from this checkout, just as scripts/build-mac-app.sh does for a fresh stage.
if [ -n "${EARENDEL_SHELL_RESOURCES_FROM:-}" ]; then
  xcrun swiftc -O -parse-as-library -target arm64-apple-macosx13.0 \
    -o "$BUILD/earendel-media" host/crates/media/swift/earendel-media.swift
  cp "$BUILD/earendel-media" "$APP/Contents/Resources/earendel-media"
  codesign --force --timestamp --options runtime --sign "$IDENTITY" "$APP/Contents/Resources/earendel-media"
fi
# Direct, embedded cua-driver has no AppKit loop for a cursor overlay.
# Keep the visual helper beside its host and sign it before the outer bundle.
pointer="$APP/Contents/Resources/earendel-pointer"
MACOSX_DEPLOYMENT_TARGET=14.0 xcrun swiftc -O shell/arc-pointer.swift -o "$BUILD/earendel-pointer"
cp "$BUILD/earendel-pointer" "$pointer"
codesign --force --timestamp --options runtime --sign "$IDENTITY" "$pointer"
# A __pycache__ written beside the scripts after signing is not part of any build.
rm -rf "$APP/Contents/Resources/__pycache__"
if [ -n "${EARENDEL_HOST_BIN_DIR:-}" ]; then
  for name in earendel-host earendel-migrate earendel-engine earendel-setup earendel-documents; do
    cp "$EARENDEL_HOST_BIN_DIR/$name" "$APP/Contents/Resources/$name"
    chmod 755 "$APP/Contents/Resources/$name"
    codesign --force --timestamp --options runtime --sign "$IDENTITY" "$APP/Contents/Resources/$name"
  done
  # A partial host build can omit TTS. A complete one must not ship the previous voice helper.
  tts="$APP/Contents/Resources/voice/bin/earendel-tts"
  if [ -f "$EARENDEL_HOST_BIN_DIR/earendel-tts" ] && [ -f "$tts" ]; then
    cp "$EARENDEL_HOST_BIN_DIR/earendel-tts" "$tts"
    chmod 755 "$tts"
    codesign --force --timestamp --options runtime --sign "$IDENTITY" "$tts"
  fi
fi
# The web chat's built page (session 6's chat-ui/dist), which the host serves at /earendel/chat/ from
# chat-ui beside its binary (contract 1.1.0 §2.1). Without it the shell shows its placeholder.
if [ -n "${EARENDEL_CHAT_UI_DIST:-}" ]; then
  [ -f "$EARENDEL_CHAT_UI_DIST/index.html" ] || { echo "No index.html in $EARENDEL_CHAT_UI_DIST." >&2; exit 1; }
  rm -rf "$APP/Contents/Resources/chat-ui"
  ditto "$EARENDEL_CHAT_UI_DIST" "$APP/Contents/Resources/chat-ui"
fi
if [ -n "${EARENDEL_PREVIEW_MODELS_DIR:-}" ]; then
  # Refuse stale helpers from a reused release bundle. They would consult
  # the release's Keychain service despite the separate profile.
  for pair in "earendel-host:connector" "earendel-engine:cloud"; do
    LC_ALL=C grep -aqF "it.formray.earendel.${pair#*:}.preview080" "$APP/Contents/Resources/${pair%:*}" || {
      echo "Rebuild ${pair%:*} with preview support." >&2; exit 1;
    }
  done
fi
cp "$SHELL_TARGET/release/earendel-shell" "$APP/Contents/MacOS/Earendel"
chmod 755 "$APP/Contents/MacOS/Earendel"
# The Swift app's Info.plist (localizations, ATS for 127.0.0.1, microphone text, macOS 14) with the
# shell's own identifier, so both apps can sit side by side.
sed "s/VERSION_PLACEHOLDER/${VERSION}/g; s#<string>com.formray.earendel</string>#<string>${BUNDLE_ID}</string>#" \
  packaging/Info.plist > "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$APP/Contents/Info.plist" | grep -Fxq "$BUNDLE_ID"
printf 'APPL????' > "$APP/Contents/PkgInfo"

codesign --force --timestamp --options runtime --entitlements packaging/Earendel.entitlements --sign "$IDENTITY" "$APP"
codesign --verify --deep --strict "$APP"
# The icon Finder, the Dock, ⌘-Tab and About show: AppIcon.icns from the Swift build's Resources.
bash shell/check-bundle-icon.sh "$APP"

if [ -d "$DIST/Earendel.app" ]; then
  mv "$DIST/Earendel.app" "$DIST/Earendel-previous-$(date +%Y%m%d-%H%M%S).app"
fi
mv "$APP" "$DIST/Earendel.app"
echo "$DIST/Earendel.app"
