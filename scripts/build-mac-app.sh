#!/bin/bash
# Builds the zip you send. It contains Earendel.app and INSTRUCTIONS.txt.
set -euo pipefail

cd "$(dirname "$0")/.."
VERSION="$(tr -d '[:space:]' < VERSION)"
# Never package an unfinished merge (live 2026-11-30: a loader.js with «<<<<<<< HEAD» did not parse and
# none of Earendel's page sections ran). Checked before anything is built.
UNMERGED="$(git diff --name-only --diff-filter=U 2>/dev/null || true)"
if [ -n "$UNMERGED" ] || [ -f "$(git rev-parse --git-path MERGE_HEAD 2>/dev/null || echo /nonexistent)" ]; then
  echo "A merge is not finished (${UNMERGED:-MERGE_HEAD present}); finish or abort it before building." >&2
  exit 1
fi
if ! node --check packaging/loader.js || ! node --check packaging/chat-cards.js || ! node --check packaging/composer.js; then
  echo "The chat page's script does not parse (above); no package was created." >&2
  exit 1
fi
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
DIST="${EARENDEL_DIST_DIR:-dist}"
mkdir -p "$DIST"
BUILD="$(mktemp -d "${DIST}/.build-XXXXXX")"
trap 'rm -rf "$BUILD"' EXIT
APP="${BUILD}/Earendel.app"
STAGE="${BUILD}/Earendel-${VERSION}"
mkdir -p "${APP}/Contents/MacOS" "${APP}/Contents/Resources"

cp scripts/mac-setup.sh "${APP}/Contents/Resources/mac-setup.sh"
cp assets/brand/final/earendel-symbol-white-1024.png "${APP}/Contents/Resources/SetupSymbol.png"
bash scripts/bundle-python.sh "${APP}/Contents/Resources" "$IDENTITY"
# The chat without Docker (Open WebUI 0.11.4, its dependencies, signed): earendel-host runs it.
bash scripts/bundle-open-webui.sh "${APP}/Contents/Resources" "$IDENTITY"
cp scripts/write_file_tool.py "${APP}/Contents/Resources/write_file_tool.py"
cp scripts/see_image_filter.py "${APP}/Contents/Resources/see_image_filter.py"
cp scripts/earendel_bridge.py "${APP}/Contents/Resources/earendel_bridge.py"
cp -R scripts/verification-fixtures "${APP}/Contents/Resources/verification-fixtures"
cp packaging/heavy-discovery.js "${APP}/Contents/Resources/heavy-discovery.js"
# The Files panel's editor: CodeMirror 6, prebuilt and pinned by packaging/code-editor/build.sh
# (never npm here); CodeEditor.swift loads editor.html from this folder, offline.
mkdir -p "${APP}/Contents/Resources/code-editor"
cp packaging/code-editor/editor.html packaging/code-editor/code-editor.js "${APP}/Contents/Resources/code-editor/"
cp scripts/context_budget.py "${APP}/Contents/Resources/context_budget.py"
cp scripts/calculator.py "${APP}/Contents/Resources/calculator.py"
cp scripts/frontend_prototype.py "${APP}/Contents/Resources/frontend_prototype.py"
cp scripts/developer_intent.py "${APP}/Contents/Resources/developer_intent.py"
cp scripts/rea_intent.py "${APP}/Contents/Resources/rea_intent.py"
mkdir -p "${APP}/Contents/Resources/skills/rea-static"
cp docs/skills/rea-static/SKILL.md "${APP}/Contents/Resources/skills/rea-static/SKILL.md"
mkdir -p "${APP}/Contents/Resources/licenses"
cp scripts/licenses/*.txt "${APP}/Contents/Resources/licenses/"
# Catalog and upstream notices for the signed distribution, including native and browser dependencies.
cp -R docs/third-party/release "${APP}/Contents/Resources/licenses/release"
# Learned skills refuse bench task text; the app carries only hashes of it (M1.24).
"${PYTHON:-python3}" -I -B scripts/bench_shingles.py > "${APP}/Contents/Resources/bench_shingles.json"
cp -R scripts/developer-skills "${APP}/Contents/Resources/developer-skills"
cp -R scripts/developer-support "${APP}/Contents/Resources/developer-support"
# Page and screen checks without Apple's command line tools: the Swift helpers, precompiled for
# their exact source (swift_tool looks for developer-support/bin/<name>-<sha256[:16]>).
mkdir -p "${APP}/Contents/Resources/developer-support/bin"
for helper in web_check screen_pattern; do
  src="scripts/developer-support/${helper}.swift"
  out="${APP}/Contents/Resources/developer-support/bin/${helper}-$(shasum -a 256 "$src" | cut -c1-16)"
  swiftc -O -target arm64-apple-macosx14.0 -o "$out" "$src"
  codesign --force --timestamp --options runtime --sign "$IDENTITY" "$out"
done
# The offline package mirror inside the app only when asked (EARENDEL_BUNDLE_MIRROR=1): Apple's
# notary refuses it (2026-11-26, submission 499f0589: 374 unsigned Mach-O files inside twelve
# wheels, 12 native binaries inside npm's content-addressed cache). The mirror is fetched at first start.
if [ "${EARENDEL_BUNDLE_MIRROR:-0}" = "1" ]; then
  bash scripts/offline-packages-bundle.sh "${APP}/Contents/Resources/offline-packages"
fi
cp scripts/file_contract.py "${APP}/Contents/Resources/file_contract.py"
cp scripts/reasoning.py "${APP}/Contents/Resources/reasoning.py"
cp scripts/install-ollama-limits.sh "${APP}/Contents/Resources/install-ollama-limits.sh"
cp packaging/loader.js "${APP}/Contents/Resources/loader.js"
cp packaging/composer.js "${APP}/Contents/Resources/composer.js"
cp packaging/chat-cards.js "${APP}/Contents/Resources/chat-cards.js"
# English (docs/i18n.md): texts keyed by their Italian. English is the development region (the
# fallback on a Mac in another language); it.lproj marks the app as Italian too and holds the
# Italian Info.plist texts.
mkdir -p "${APP}/Contents/Resources/en.lproj" "${APP}/Contents/Resources/it.lproj"
cp packaging/en.lproj/*.strings "${APP}/Contents/Resources/en.lproj/"
cp packaging/it.lproj/*.strings "${APP}/Contents/Resources/it.lproj/"
# The terminal's font (OFL 1.1, packaging/fonts/SOURCE.md), registered by the app for itself only.
mkdir -p "${APP}/Contents/Resources/fonts"
cp packaging/fonts/*.ttf packaging/fonts/OFL.txt "${APP}/Contents/Resources/fonts/"
mkdir -p "${APP}/Contents/Resources/brand"
cp packaging/brand/* "${APP}/Contents/Resources/brand/"
sed "s/VERSION_PLACEHOLDER/${VERSION}/g" packaging/Info.plist > "${APP}/Contents/Info.plist"
printf 'APPL????' > "${APP}/Contents/PkgInfo"

ICON_SRC="assets/brand/final/earendel-app-icon-1024.png"
ICONSET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET"
sips -z 16 16 "$ICON_SRC" --out "$ICONSET/icon_16x16.png" >/dev/null
sips -z 32 32 "$ICON_SRC" --out "$ICONSET/icon_16x16@2x.png" >/dev/null
sips -z 32 32 "$ICON_SRC" --out "$ICONSET/icon_32x32.png" >/dev/null
sips -z 64 64 "$ICON_SRC" --out "$ICONSET/icon_32x32@2x.png" >/dev/null
sips -z 128 128 "$ICON_SRC" --out "$ICONSET/icon_128x128.png" >/dev/null
sips -z 256 256 "$ICON_SRC" --out "$ICONSET/icon_128x128@2x.png" >/dev/null
sips -z 256 256 "$ICON_SRC" --out "$ICONSET/icon_256x256.png" >/dev/null
sips -z 512 512 "$ICON_SRC" --out "$ICONSET/icon_256x256@2x.png" >/dev/null
sips -z 512 512 "$ICON_SRC" --out "$ICONSET/icon_512x512.png" >/dev/null
sips -z 1024 1024 "$ICON_SRC" --out "$ICONSET/icon_512x512@2x.png" >/dev/null
iconutil -c icns "$ICONSET" -o "${APP}/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$ICONSET")"

swiftc -O -parse-as-library -target arm64-apple-macosx13.0 \
  -o "${APP}/Contents/MacOS/Earendel" \
  packaging/L10n.swift \
  packaging/EngineAddress.swift \
  packaging/ChatTyping.swift \
  packaging/Relaunch.swift \
  packaging/ChatPolicy.swift \
  packaging/Dictation.swift \
  packaging/QuickEntryDictation.swift \
  packaging/VoiceLog.swift \
  packaging/ArcActivity.swift \
  packaging/ChatCards.swift \
  packaging/ConnectedApps.swift \
  packaging/ConnectedAppsView.swift \
  packaging/WindowChrome.swift \
  packaging/Palette.swift \
  packaging/SetupModel.swift \
  packaging/SetupBackdrop.swift \
  packaging/SetupControls.swift \
  packaging/SetupView.swift \
  packaging/VerificationWindow.swift \
  packaging/DeveloperWindow.swift \
  packaging/UndoJob.swift \
  packaging/Workspace.swift \
  packaging/CloudModels.swift \
  packaging/CloudSettingsView.swift \
  packaging/ProviderAccounts.swift \
  packaging/ProvidersPage.swift \
  packaging/Downloads.swift \
  packaging/SidebarControls.swift \
  packaging/CapabilitiesPage.swift \
  packaging/Avatars.swift \
  packaging/WorkspaceLocal.swift \
  packaging/ConnectorsPage.swift \
  packaging/CodeEditor.swift \
  packaging/ChatPanelHost.swift \
  packaging/WorkspaceViews.swift \
  packaging/SettingsSections.swift \
  packaging/AppearanceSettings.swift \
  packaging/SettingsControls.swift \
  packaging/SettingsKit.swift \
  packaging/SettingsList.swift \
  packaging/LocalModelLibrary.swift \
  packaging/SettingsWindow.swift \
  packaging/MemoryPage.swift \
  packaging/LayoutPresets.swift \
  packaging/Onboarding.swift \
  packaging/OnboardingApps.swift \
  packaging/OnboardingView.swift \
  packaging/OnboardingAppearance.swift \
  packaging/TerminalPage.swift \
  packaging/AgentsPanel.swift \
  packaging/ArtifactsPage.swift \
  packaging/ChatBrowser.swift \
  packaging/RoutinesView.swift \
  packaging/WorkspacePages.swift \
  packaging/TerminalScreen.swift \
  packaging/TerminalFont.swift \
  packaging/HelpWindow.swift \
  packaging/ShellTerminal.swift \
  packaging/ProjectPanel.swift \
  packaging/QuickEntry.swift \
  packaging/AppShortcuts.swift \
  packaging/ArcSettings.swift \
  packaging/SettingsArcPages.swift \
  packaging/VoicePreview.swift \
  packaging/ModelSearch.swift \
  packaging/EarendelWindow.swift \
  -framework Cocoa -framework WebKit -framework UserNotifications -framework Metal -framework MetalKit -framework Carbon

# Rust host: earendel-host serves 47321 (mac-setup.sh ensure_task_loop) and finds earendel-migrate
# (data migrations) and earendel-documents beside itself. The Python host is not shipped any more
# (2026-10-30): the only Python left in Resources is the chat's (Open WebUI and the plug-in sources
# the host pins into it); the Docker stack's backup scripts call earendel-setup. EARENDEL_HOST_BIN_DIR takes
# all three from a release build made elsewhere (for example from a pinned commit); otherwise cargo
# builds them here, into CARGO_TARGET_DIR when set.
HOST_BIN_DIR="${EARENDEL_HOST_BIN_DIR:-}"
if [ -z "$HOST_BIN_DIR" ]; then
  HOST_TARGET="${CARGO_TARGET_DIR:-$PWD/host/target}"
  # Cargo's encoded form preserves paths with spaces. Later, more-specific mappings take priority.
  encoded="${CARGO_ENCODED_RUSTFLAGS:-}"
  if [ -z "$encoded" ] && [ -n "${RUSTFLAGS:-}" ]; then
    encoded="$(printf '%s' "$RUSTFLAGS" | tr -s '[:space:]' '\037')"
  fi
  c_path_flags=""
  for mapping in "$HOME=/home/build" "${CARGO_HOME:-$HOME/.cargo}=/cargo" \
      "${RUSTUP_HOME:-$HOME/.rustup}=/rustup" "$(rustc --print sysroot)=/rust" \
      "$(pwd -P)=/sources/earendel" "$HOST_TARGET=/build"; do
    encoded="${encoded:+$encoded$'\x1f'}--remap-path-prefix=$mapping"
    printf -v escaped '%q' "-ffile-prefix-map=$mapping"
    c_path_flags="${c_path_flags:+$c_path_flags }$escaped"
  done
  # C and C++ in crates such as DuckDB also compile __FILE__ and choose system APIs by deployment target.
  mac_min="$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' packaging/Info.plist)"
  # Stripping build-only proc macros makes dyld reject their LINKEDIT when targeting macOS 14.
  (cd host && MACOSX_DEPLOYMENT_TARGET="$mac_min" CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP=none CC_SHELL_ESCAPED_FLAGS=1 \
    CFLAGS="${CFLAGS:+$CFLAGS }$c_path_flags" CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }$c_path_flags" \
    CARGO_ENCODED_RUSTFLAGS="$encoded" CARGO_TARGET_DIR="$HOST_TARGET" cargo build --release --locked -q \
    -p earendel-verify --bin earendel-host -p earendel-data --bin earendel-migrate \
    -p earendel-engine --bin earendel-engine --bin earendel-tts -p earendel-setup --bin earendel-setup \
    -p earendel-documents --bin earendel-documents)
  HOST_BIN_DIR="${HOST_TARGET}/release"
fi
# earendel-documents reads attached PDF/Office/notebook files for the job, in a process of its own.
for name in earendel-host earendel-migrate earendel-engine earendel-setup earendel-documents; do
  cp "${HOST_BIN_DIR}/${name}" "${APP}/Contents/Resources/${name}"
  chmod 755 "${APP}/Contents/Resources/${name}"
  codesign --force --timestamp --options runtime --sign "$IDENTITY" "${APP}/Contents/Resources/${name}"
done

# earendel-media reads attached recordings, videos and scanned pages with macOS's own AVFoundation,
# Vision and PDFKit (docs/design/file-readers.md); the host and the job run it beside themselves.
swiftc -O -parse-as-library -target arm64-apple-macosx13.0 \
  -o "${APP}/Contents/Resources/earendel-media" host/crates/media/swift/earendel-media.swift
codesign --force --timestamp --options runtime --sign "$IDENTITY" "${APP}/Contents/Resources/earendel-media"

# Embedded model engine, the default where it is shipped (mac-setup.sh default_model_engine;
# model-engine.json {"engine": "ollama"} goes back to Ollama). earendel-setup prepares its models:
# earendel-engine serves Ollama's API on 11434 and supervises llama.cpp's llama-server beside it.
bash scripts/bundle-llama-cpp.sh "${APP}/Contents/Resources" "$IDENTITY"
# The job's use_app tool (host/crates/job/src/app_use.rs): Cua's cua-driver, pinned, re-signed, beside
# earendel-host, which finds it in Resources/cua-driver.
bash scripts/bundle-cua-driver.sh "${APP}/Contents/Resources" "$IDENTITY"
# Dictation and voice conversation: whisper.cpp and Kokoro, started by the engine when used
# (docs/voice-comparison.md); voice.json tells the engine and the chat what is there.
bash scripts/bundle-voice.sh "${APP}/Contents/Resources" "$IDENTITY" "${HOST_BIN_DIR}/earendel-tts"

required=(
  earendel-host
  earendel-migrate
  earendel-engine
  earendel-setup
  llama.cpp/llama-server
  llama.cpp/PROVENANCE.txt
  voice/voice.json
  voice/bin/whisper-server
  voice/bin/earendel-tts
  voice/lib/libsherpa-onnx-c-api.dylib
  licenses/release/components.tsv
  licenses/release/files.tsv
  licenses/release/notices.zip
  licenses/voice-NOTICE.txt
  licenses/llama.cpp-MIT.txt
  cua-driver/cua-driver
  cua-driver/PROVENANCE.txt
  licenses/cua-driver-MIT.txt
  licenses/cua-driver-THIRD_PARTY_NOTICES.md
  earendel-documents
  earendel-media
  heavy-discovery.js
  code-editor/editor.html
  code-editor/code-editor.js
  licenses/codemirror-6-MIT.txt
  context_budget.py
  calculator.py
  reasoning.py
  file_contract.py
  frontend_prototype.py
  developer_intent.py
  rea_intent.py
  skills/rea-static/SKILL.md
  licenses/hermes-agent-MIT.txt
  licenses/pdf-extract-MIT.txt
  licenses/lopdf-MIT.txt
  licenses/calamine-MIT.txt
  licenses/zip-MIT.txt
  licenses/quick-xml-MIT.txt
  licenses/flate2-MIT.txt
  licenses/sentencepiece-Apache-2.0.txt
  licenses/fpdf2-LGPL-3.0.txt
  licenses/fonttools-MIT.txt
  bench_shingles.json
  developer-support/earendel_macos.rs
  developer-support/screen_pattern.swift
  developer-support/web_check.swift
  developer-support/leggi_dati.py
  developer-support/leggi_dati.js
  verification-fixtures/quick-v1.json
  verification-fixtures/extended-v1.json
  mac-setup.sh
  write_file_tool.py
  see_image_filter.py
  earendel_bridge.py
  loader.js
  chat-cards.js
  composer.js
  SetupSymbol.png
  python/bin/python3
  open-webui/serve.py
  open-webui/site-packages/earendel_project_reply.py
  open-webui/site-packages/open_webui/__init__.py
  open-webui/site-packages/open_webui/frontend/index.html
  open-webui/MANIFEST.tsv
  open-webui/PROVENANCE.txt
  AppIcon.icns
)
# The voice's weights are in the app unless they download after the first chat (bundle-voice.sh).
if [ "${EARENDEL_VOICE_WEIGHTS:-inside}" = inside ]; then
  required+=(voice/kokoro/model.onnx voice/ggml-large-v3-turbo-encoder.mlmodelc/model.mil)
fi
for name in "${required[@]}"; do
  if [ ! -f "${APP}/Contents/Resources/${name}" ]; then
    printf '%s\n' "Manca ${name} nel pacchetto." >&2
    exit 1
  fi
done

# Bytecode shipped in the signed app: without it every Python start compiles its sources (the chat
# and its plug-ins; docs/research/rust-migration measured 0.37 s against 0.07 s). unchecked-hash: the app
# is sealed and the launchers keep -B / PYTHONDONTWRITEBYTECODE, so nothing is written at run time;
# the tool refuses a missing, timestamp or stale .pyc.
RES_PY="${APP}/Contents/Resources/python/bin/python3"
"$RES_PY" -I -B scripts/bundle_bytecode.py "${APP}/Contents/Resources" "python/lib/python3.12"

chmod 755 "${APP}/Contents/MacOS/Earendel" \
  "${APP}/Contents/Resources/mac-setup.sh" \
  "${APP}/Contents/Resources/install-ollama-limits.sh"

codesign --force --timestamp --options runtime --entitlements packaging/Earendel.entitlements --sign "$IDENTITY" "${APP}"
codesign --verify --deep --strict "$APP"

mkdir -p "$STAGE"
cp -R "$APP" "${STAGE}/Earendel.app"
sed "1s/@VERSION@/${VERSION}/" packaging/INSTRUCTIONS.txt > "${STAGE}/INSTRUCTIONS.txt"
ditto -c -k --keepParent "$STAGE" "${BUILD}/Earendel-${VERSION}.zip"
rm -rf "$STAGE"

if [ -d "${DIST}/Earendel.app" ]; then
  mv "${DIST}/Earendel.app" "${DIST}/Earendel-previous-$(date +%Y%m%d-%H%M%S).app"
fi
mv "$APP" "${DIST}/Earendel.app"
mv "${BUILD}/Earendel-${VERSION}.zip" "${DIST}/Earendel-${VERSION}.zip"
printf '%s\n' "${DIST}/Earendel-${VERSION}.zip"
