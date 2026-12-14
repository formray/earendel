#!/bin/bash
# Opens a copy of the 0.6 app on a test folder and a test port, and proves the person's real profile
# did not change: the files under ~/Library that macOS files by the app's id, and Earendel's real
# support folder, have the same size and time before and after.
#
#   bash shell/dev-checks/isolated-launch.sh <copy of Earendel.app> <empty test folder> [port]
#
# ISOLATED_LAUNCH_UNTIL=<file>: keep the app open, to try it by hand, until that file exists.
# EARENDEL_SHELL_SKIP_SETUP=1 (passed through): no setup, so no model is loaded; the host still starts.
# ISOLATED_MODELS_DIR=<folder>: setup takes the weights from there (see below).
# ISOLATED_REUSE_HOME=1: the test folder already holds a test home from an earlier run (for example one made by an
# older build), and the copy starts on it as an upgrade would; nothing in it is reset.
# ISOLATED_ENGINE_PORT (default 11434): refused when something already listens there, because the copy's host would
# use that engine instead of starting its own (rc.20 walk, 2026-12-11: a copy's jobs ran on the person's engine).
# ISOLATED_LAUNCH_VIA_OPEN=1: start the copy through `open`, so macOS's permissions (Accessibility, Screen
# Recording) are asked for and held by the copy itself, not by the app that runs this script.
#
# The copy is an APFS clone outside /Applications (cp -c -R). It is given its own bundle id and an
# ad hoc signature here: cfprefsd writes a domain's real ~/Library/Preferences plist whatever
# CFFIXED_USER_HOME says, and WebKit and Caches follow the id (S7, coordinator, 2026-12-05). So never
# pass the notarized delivery folder itself. The test folder gets the test home, whose
# support folder links the real `models` folder (read only, so setup finds the weights). Setup loads a
# model: run it when no other session uses the engine. Another app of Earendel running at the same
# time changes the real files too: the diff then names its files, and the run is not a proof.
set -euo pipefail

APP="${1:?the copy of Earendel.app}"
APP="$(cd "$(dirname "$APP")" && pwd)/$(basename "$APP")"
DIR="${2:?an empty test folder}"
PORT="${3:-47421}"
REAL_HOME="$(dscl . -read "/Users/$(id -un)" NFSHomeDirectory | awk '{print $2}')"
REAL_SUPPORT="${REAL_HOME}/Library/Application Support/Earendel"

case "$APP" in
  /Applications*) echo "refused: never the installed app" >&2; exit 2 ;;
esac
[ -x "${APP}/Contents/MacOS/Earendel" ] || { echo "not an app: ${APP}" >&2; exit 2; }
ENGINE_PORT="${ISOLATED_ENGINE_PORT:-11434}"
if lsof -nP -iTCP:"$ENGINE_PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  echo "refused: an engine already listens on ${ENGINE_PORT}; the copy would use it instead of its own" >&2; exit 2
fi
if [ -n "${ISOLATED_REUSE_HOME:-}" ]; then
  [ -d "${DIR}/home" ] || { echo "no test home to reuse in ${DIR}" >&2; exit 2; }
else
  mkdir -p "$DIR"
  [ -z "$(ls -A "$DIR")" ] || { echo "the test folder must be empty: ${DIR}" >&2; exit 2; }
fi
# The copy's own Open WebUI port, never the person's 47322 (rc.12 walk, 2026-12-08: a copy's Open WebUI took
# 47322 and the real app's host refused jobs until it was quit). The shell passes it to the host only
# under EARENDEL_TEST_ISOLATION (shell/core/src/host.rs `chat_port`).
CHAT_PORT="${ISOLATED_CHAT_PORT:-$((PORT + 1))}"
for p in "$PORT" "$CHAT_PORT"; do
  if lsof -nP -iTCP:"$p" -sTCP:LISTEN >/dev/null 2>&1; then
    echo "port ${p} is in use: choose another" >&2; exit 2
  fi
done
[ "$CHAT_PORT" != 47322 ] || { echo "refused: 47322 is the person's Open WebUI" >&2; exit 2; }

TEST_ID="com.formray.earendel.isolated-launch-${PORT}"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier ${TEST_ID}" "${APP}/Contents/Info.plist"
codesign --force --deep -s - "$APP" >/dev/null 2>&1 || { echo "could not sign the copy ad hoc" >&2; exit 2; }

TEST_HOME="${DIR}/home"
SUPPORT="${TEST_HOME}/Library/Application Support/Earendel"
if [ -z "${ISOLATED_REUSE_HOME:-}" ]; then
  mkdir -p "$SUPPORT"
  [ -d "${REAL_SUPPORT}/models" ] && ln -s "${REAL_SUPPORT}/models" "${SUPPORT}/models"
  # ISOLATED_MODELS_DIR=<folder>: the weights folder the person's model-engine.json names (an external disk),
  # so setup finds them there instead of downloading tens of GB into the test folder (2026-12-10).
  if [ -n "${ISOLATED_MODELS_DIR:-}" ]; then
    [ -d "$ISOLATED_MODELS_DIR" ] || { echo "no models folder: ${ISOLATED_MODELS_DIR}" >&2; exit 2; }
    python3 -c 'import json,sys; json.dump({"models_dir": sys.argv[1]}, open(sys.argv[2], "w"), indent=2)' "$ISOLATED_MODELS_DIR" "${SUPPORT}/model-engine.json"
  fi
fi

snapshot() {
  {
    for area in Preferences WebKit Caches HTTPStorages "Saved Application State"; do
      # Only the two real apps' ids: another session's test copy (its own id) may run meanwhile.
      find "${REAL_HOME}/Library/${area}" -maxdepth 1 \( -name 'com.formray.earendel' -o -name 'com.formray.earendel.plist' -o -name 'com.formray.earendel.savedState' \
           -o -name 'com.formray.earendel.shell' -o -name 'com.formray.earendel.shell.plist' -o -name 'com.formray.earendel.shell.savedState' \) -print0 2>/dev/null \
        | xargs -0 -I{} find {} -print0 2>/dev/null
    done
    # The real support folder, without the model weights (read, never written, and large).
    find "$REAL_SUPPORT" -path "${REAL_SUPPORT}/models" -prune -o -print0 2>/dev/null
  } | xargs -0 stat -f '%m %z %N' 2>/dev/null | sort -k3
  # The preferences as cfprefsd holds them: a copy can change the real domain through cfprefsd even
  # with CFFIXED_USER_HOME (coordinator, 2026-12-05: the 0.5 rc.1 copy rewrote com.formray.earendel).
  for domain in com.formray.earendel com.formray.earendel.shell; do
    printf 'defaults %s %s\n' "$domain" "$(defaults export "$domain" - 2>/dev/null | shasum -a 256 | cut -c1-16)"
  done
}

snapshot > "${DIR}/before.txt"
echo "launching on port ${PORT} (Open WebUI ${CHAT_PORT}), support ${SUPPORT}"
if [ -n "${ISOLATED_LAUNCH_VIA_OPEN:-}" ]; then
  # Through LaunchServices, so the copy is its own responsible app: macOS asks Accessibility and Screen
  # Recording in its name (started from a shell, it would inherit the shell's app's grants, 2026-12-10).
  passed=()
  for var in EARENDEL_SHELL_SKIP_SETUP EARENDEL_USE_APP; do
    [ -n "${!var:-}" ] && passed+=(--env "${var}=${!var}")
  done
  open -n -o "${DIR}/app.log" --stderr "${DIR}/app.log" ${passed[@]+"${passed[@]}"} \
    --env HOME="$TEST_HOME" --env CFFIXED_USER_HOME="$TEST_HOME" --env EARENDEL_SUPPORT_DIR="$SUPPORT" \
    --env EARENDEL_SHELL_SWIFT_DOMAIN="${TEST_ID}.swift" --env EARENDEL_SHELL_PORT="$PORT" \
    --env EARENDEL_TEST_ISOLATION=1 --env EARENDEL_SHELL_CHAT_PORT="$CHAT_PORT" "$APP"
  APP_PID=""
  for _ in $(seq 1 30); do
    APP_PID="$(pgrep -nf "^${APP}/Contents/MacOS/Earendel" || true)"
    [ -n "$APP_PID" ] && break
    sleep 1
  done
  [ -n "$APP_PID" ] || { echo "FAIL: the copy did not start through open" >&2; exit 1; }
else
  HOME="$TEST_HOME" CFFIXED_USER_HOME="$TEST_HOME" EARENDEL_SUPPORT_DIR="$SUPPORT" \
    EARENDEL_SHELL_SWIFT_DOMAIN="${TEST_ID}.swift" EARENDEL_SHELL_PORT="$PORT" \
    EARENDEL_TEST_ISOLATION=1 EARENDEL_SHELL_CHAT_PORT="$CHAT_PORT" \
    "${APP}/Contents/MacOS/Earendel" > "${DIR}/app.log" 2>&1 &
  APP_PID=$!
fi

listening=""
for _ in $(seq 1 600); do
  pid="$(lsof -nP -t -iTCP:"$PORT" -sTCP:LISTEN 2>/dev/null | head -1 || true)"
  if [ -n "$pid" ]; then listening="$pid"; break; fi
  kill -0 "$APP_PID" 2>/dev/null || break
  sleep 1
done
status=0
if [ -z "$listening" ]; then
  echo "FAIL: nothing listened on ${PORT} (app log: ${DIR}/app.log)"; status=1
else
  exe="$(ps -o comm= -p "$listening")"
  case "$exe" in
    "${APP}"/*) echo "ok: the copy's own host listens on ${PORT} (pid ${listening})" ;;
    *) echo "FAIL: ${PORT} is held by ${exe}, not the copy"; status=1 ;;
  esac
  [ -f "${SUPPORT}/task-loop.log" ] && echo "ok: the host writes in the test support folder" \
    || { echo "FAIL: no task-loop.log in the test support folder"; status=1; }
fi

if [ -n "${ISOLATED_LAUNCH_UNTIL:-}" ] && [ -n "$listening" ]; then
  echo "open until ${ISOLATED_LAUNCH_UNTIL} exists"
  while [ ! -e "$ISOLATED_LAUNCH_UNTIL" ] && kill -0 "$APP_PID" 2>/dev/null; do sleep 2; done
fi

# Quit only the process started here (another copy may share the bundle id).
kill -TERM "$APP_PID" 2>/dev/null || true
for _ in $(seq 1 60); do kill -0 "$APP_PID" 2>/dev/null || break; sleep 1; done
for p in "$PORT" "$CHAT_PORT"; do
  for _ in $(seq 1 30); do lsof -nP -iTCP:"$p" -sTCP:LISTEN >/dev/null 2>&1 || break; sleep 1; done
  if lsof -nP -iTCP:"$p" -sTCP:LISTEN >/dev/null 2>&1; then echo "FAIL: port ${p} still held after quit"; status=1; fi
done

# At quit, then again once cfprefsd has written its plists (a little after the app has gone).
snapshot > "${DIR}/at-quit.txt"
sleep 8
snapshot > "${DIR}/after.txt"
for when in at-quit after; do
  if diff "${DIR}/before.txt" "${DIR}/${when}.txt" > "${DIR}/changed-${when}.txt"; then
    echo "ok: the real profile did not change (${when})"
  else
    echo "FAIL: the real profile changed (${when}, ${DIR}/changed-${when}.txt):"; head -20 "${DIR}/changed-${when}.txt"; status=1
  fi
done
# The copy's own id is expected to leave its preferences in the real Library; named, not counted.
find "${REAL_HOME}/Library" -maxdepth 2 -name "${TEST_ID}*" 2>/dev/null | sed 's/^/the copy'"'"'s own (expected): /'
exit "$status"
