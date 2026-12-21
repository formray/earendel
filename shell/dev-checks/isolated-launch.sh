#!/bin/bash
# Opens a disposable app copy in a test folder on a test port. Compare sizes and
# modification times under the normal app's Library and support paths. Matching
# metadata alone cannot prove that the contents are identical.
#
#   bash shell/dev-checks/isolated-launch.sh <copy of Earendel.app> <empty test folder> [port]
#
# ISOLATED_LAUNCH_UNTIL=<file>: keep the app open, to try it by hand, until that file exists.
# EARENDEL_SHELL_SKIP_SETUP=1 (passed through): no setup, so no model is loaded; the host still starts.
# EARENDEL_TEST_OFFLINE_REGISTRIES=1: use only the local mirror for package installs. Choose Protected
# in the isolated copy for fenced commands. Other host traffic and the open terminal are unaffected.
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
# Once started the copy loses its execute bits. To run it again, use this launcher.
set -euo pipefail

# Parse through shutdown before starting. An edit during an hour-long run
# must not cause Bash to splice in a new tail and skip the cleanup below.
{
# LaunchServices can reopen a remembered bundle without the launcher's --env.
# Keep test-specific settings in the signed copy as a second line of defense.
# LaunchServices can override HOME, so prevent relaunch as soon as exec succeeds.
# Only this launcher re-arms a marked copy on a subsequent validated run.
APP="${1:?the copy of Earendel.app}"
DIR="${2:?an empty test folder}"
PORT="${3:-47421}"
ENGINE_PORT="${ISOLATED_ENGINE_PORT:-11434}"
REAL_HOME="$(dscl . -read "/Users/$(id -un)" NFSHomeDirectory | sed -n 's/^NFSHomeDirectory: //p')"
REAL_SUPPORT="${REAL_HOME}/Library/Application Support/Earendel"

port_ok() {
  [[ "$1" =~ ^[1-9][0-9]{0,4}$ ]] && [ "$1" -le 65535 ] && [ "$1" != 47321 ] && [ "$1" != 47322 ]
}
port_ok "$PORT" || { echo "refused: invalid test port" >&2; exit 2; }
CHAT_PORT="${ISOLATED_CHAT_PORT:-$((PORT + 1))}"
if ! port_ok "$CHAT_PORT" || ! port_ok "$ENGINE_PORT" || [ "$PORT" = "$CHAT_PORT" ] ||
   [ "$PORT" = "$ENGINE_PORT" ] || [ "$CHAT_PORT" = "$ENGINE_PORT" ]; then
  echo "refused: choose distinct test ports" >&2; exit 2
fi
TEST_ID="com.formray.earendel.isolated-launch-${PORT}"
# An occupied engine means the copy would attach to someone else's runtime.
# Reject that case before inspecting the bundle, even if it is incomplete.
if lsof -nP -iTCP:"$ENGINE_PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  echo "refused: an engine already listens on ${ENGINE_PORT}; the copy would use it instead of its own" >&2; exit 2
fi
paths="$(python3 -I -B - "$APP" "$DIR" "$REAL_HOME" "${ISOLATED_REUSE_HOME:-}" "${ISOLATED_MODELS_DIR:-}" <<'PYTHON'
import os, pathlib, plistlib, re, sys
P = pathlib.Path
def require(ok, message):
    if not ok:
        sys.exit("refused: " + message)
def physical(raw):
    require(raw and "\n" not in raw and "\r" not in raw and ".." not in P(raw).parts, "invalid path")
    path = P(os.path.abspath(raw))
    # macOS itself aliases /tmp and /var.
    if len(path.parts) > 1 and path.parts[1] in ("tmp", "var"):
        path = P("/private") / path.relative_to("/")
    require(path == path.resolve(), "use physical paths without symlinks")
    return path
raw_app, raw_dir, raw_home, reuse, models = sys.argv[1:]
require(P(raw_home).is_absolute() and raw_home != "/" and P(raw_home).is_dir(), "unknown account home")
real = P(raw_home).resolve()
app, folder = physical(raw_app), physical(raw_dir)
# Default macOS filesystems ignore case.
def folded(path):
    return str(path).casefold()
for path in (app, folder):
    require(folded(path) != folded(real) and all(folded(p) != folded(real / "Library") for p in (path, *path.parents)), "real profile")
    require(all(p.casefold() != "applications" for p in path.parts), "installed apps")
require(app.suffix == ".app" and app != folder and app not in folder.parents, "invalid test folders")
home = folder / "home"
require(folded(real) != folded(home) and folded(home) not in map(folded, real.parents), "real home")
for child in ("home", "home/Library", "home/Library/Application Support", "home/Library/Application Support/Earendel"):
    path = folder / child
    require(not path.is_symlink() and (not path.exists() or path.is_dir()), "unsafe test home")
for name in ("before.txt", "after.txt", "at-quit.txt", "changed-at-quit.txt", "changed-after.txt", "app.log"):
    path = folder / name
    require(not path.is_symlink() and (not path.exists() or (path.is_file() and path.stat().st_nlink == 1)), "unsafe log")
if reuse:
    require(home.is_dir(), "no test home to reuse")
else:
    require(not folder.exists() or (folder.is_dir() and not any(folder.iterdir())), "test folder must be empty")
    require(not models or P(models).is_dir(), "no models folder")
plist = app / "Contents/Info.plist"
exe = app / "Contents/MacOS/Earendel"
for path in (exe, plist):
    require(path.resolve() == path and path.is_file() and path.stat().st_uid == os.getuid() and path.stat().st_nlink == 1, "unsafe app file")
with plist.open("rb") as f:
    info = plistlib.load(f)
bid = info.get("CFBundleIdentifier", "")
marked = re.fullmatch(r"com\.formray\.earendel\.isolated-launch-[0-9]+", bid)
require(info.get("CFBundleExecutable") == "Earendel" and (marked or bid in ("com.formray.earendel.shell", "com.formray.earendel")), "not an Earendel copy")
require(os.access(exe, os.X_OK) or (marked and info.get("EarendelIsolatedLaunch") is True), "unmarked disabled executable")
print(app)
print(folder)
PYTHON
)" || exit 2
APP="${paths%%$'\n'*}"
DIR="${paths#*$'\n'}"
for p in "$PORT" "$CHAT_PORT" "$ENGINE_PORT"; do
  if lsof -nP -iTCP:"$p" -sTCP:LISTEN >/dev/null 2>&1; then
    echo "port ${p} is in use: choose another" >&2; exit 2
  fi
done
TEST_HOME="${DIR}/home"
SUPPORT="${TEST_HOME}/Library/Application Support/Earendel"
mkdir -p "$DIR"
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

# Persist only this launch's isolation and explicit test switches. Never
# inherit a prior run's ports, stale support directory or unrelated environment.
exe="${APP}/Contents/MacOS/Earendel"
plist="${APP}/Contents/Info.plist"
python3 -I -B - "$plist" "$TEST_ID" "$TEST_HOME" "$SUPPORT" "$PORT" "$CHAT_PORT" <<'PYTHON'
import os, plistlib, sys
path, bid, home, support, port, chat = sys.argv[1:]
with open(path, "rb") as f:
    info = plistlib.load(f)
env = dict(HOME=home, CFFIXED_USER_HOME=home, EARENDEL_SUPPORT_DIR=support,
           EARENDEL_SHELL_SWIFT_DOMAIN=bid+".swift", EARENDEL_SHELL_PORT=port,
           EARENDEL_TEST_ISOLATION="1", EARENDEL_SHELL_CHAT_PORT=chat)
for key in ("EARENDEL_SHELL_SKIP_SETUP", "EARENDEL_USE_APP", "EARENDEL_TEST_OFFLINE_REGISTRIES"):
    if os.environ.get(key):
        env[key] = os.environ[key]
info.update(CFBundleIdentifier=bid, EarendelIsolatedLaunch=True, LSEnvironment=env)
with open(path, "wb") as f:
    plistlib.dump(info, f)
PYTHON

# codesign can replace the binary, so pin the signed file again before launch.
# Never chmod by path on exit: the test copy may have moved or been replaced.
pin_copy() {
  exec 8< "$exe" || return 1
  python3 -I -B - "$exe" "$plist" "$TEST_ID" <<'PYTHON' || return 1
import os, plistlib, stat, sys
exe, plist, bid = sys.argv[1:]
st = os.fstat(8)
if (os.path.realpath(exe) != exe or not os.path.samestat(st, os.lstat(exe))
        or not stat.S_ISREG(st.st_mode) or st.st_uid != os.getuid() or st.st_nlink != 1
        or os.path.realpath(plist) != plist):
    sys.exit("refused: unsafe executable")
with open(plist, "rb") as f:
    info = plistlib.load(f)
if info.get("CFBundleIdentifier") != bid or info.get("EarendelIsolatedLaunch") is not True:
    sys.exit("refused: unexpected copy")
PYTHON
  # Only replace the previous trusted descriptor after successful validation.
  exec 9<&8 8<&-
}
disarm() {
  python3 -I -B -c 'import os; os.fchmod(9, os.fstat(9).st_mode & 0o666)'
}
pin_copy
trap 'disarm' EXIT
trap 'exit 1' HUP INT TERM
python3 -I -B -c 'import os; os.fchmod(9, (os.fstat(9).st_mode & 0o666) | 0o100)'
if ! codesign --force --deep -s - "$APP" >/dev/null 2>&1; then
  pin_copy || true
  echo "could not sign the copy ad hoc" >&2; exit 2
fi
pin_copy

snapshot > "${DIR}/before.txt"
echo "launching on port ${PORT} (Open WebUI ${CHAT_PORT}), support ${SUPPORT}"
if [ -n "${ISOLATED_LAUNCH_VIA_OPEN:-}" ]; then
  # Through LaunchServices, so the copy is its own responsible app: macOS asks Accessibility and Screen
  # Recording in its name (started from a shell, it would inherit the shell's app's grants, 2026-12-10).
  passed=()
  for var in EARENDEL_SHELL_SKIP_SETUP EARENDEL_USE_APP EARENDEL_TEST_OFFLINE_REGISTRIES; do
    [ -n "${!var:-}" ] && passed+=(--env "${var}=${!var}")
  done
  open -n -o "${DIR}/app.log" --stderr "${DIR}/app.log" ${passed[@]+"${passed[@]}"} \
    --env HOME="$TEST_HOME" --env CFFIXED_USER_HOME="$TEST_HOME" --env EARENDEL_SUPPORT_DIR="$SUPPORT" \
    --env EARENDEL_SHELL_SWIFT_DOMAIN="${TEST_ID}.swift" --env EARENDEL_SHELL_PORT="$PORT" \
    --env EARENDEL_TEST_ISOLATION=1 --env EARENDEL_SHELL_CHAT_PORT="$CHAT_PORT" "$APP" 9<&-
  APP_PID=""
  # pgrep treats the path as a regular expression. Quote its metacharacters
  # and verify the actual executable before using the PID.
  pattern="$(python3 -I -B -c 'import re,sys; print(re.escape(sys.argv[1]))' "$exe")"
  for _ in $(seq 1 30); do
    pid="$(pgrep -nf "^${pattern}([[:space:]]|$)" || true)"
    if [ -n "$pid" ] && [ "$(ps -o comm= -p "$pid" || true)" = "$exe" ]; then APP_PID="$pid"; break; fi
    sleep 1
  done
  [ -n "$APP_PID" ] || { echo "FAIL: the copy did not start through open" >&2; exit 1; }
else
  HOME="$TEST_HOME" CFFIXED_USER_HOME="$TEST_HOME" EARENDEL_SUPPORT_DIR="$SUPPORT" \
    EARENDEL_SHELL_SWIFT_DOMAIN="${TEST_ID}.swift" EARENDEL_SHELL_PORT="$PORT" \
    EARENDEL_TEST_ISOLATION=1 EARENDEL_SHELL_CHAT_PORT="$CHAT_PORT" \
    "${APP}/Contents/MacOS/Earendel" 9<&- > "${DIR}/app.log" 2>&1 &
  APP_PID=$!
  # With a shell background job the fork can precede exec. Do not remove
  # execution permission from the application until it has actually started.
  for _ in $(seq 1 100); do
    [ "$(ps -o comm= -p "$APP_PID" || true)" != "$exe" ] || break
    kill -0 "$APP_PID" 2>/dev/null || break
    sleep 0.05
  done
fi
disarm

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
  listener_exe="$(ps -o comm= -p "$listening")"
  case "$listener_exe" in
    "${APP}"/*) echo "ok: the copy's own host listens on ${PORT} (pid ${listening})" ;;
    *) echo "FAIL: ${PORT} is held by ${listener_exe}, not the copy"; status=1 ;;
  esac
  [ -f "${SUPPORT}/task-loop.log" ] && echo "ok: the host writes in the test support folder" \
    || { echo "FAIL: no task-loop.log in the test support folder"; status=1; }
fi

if [ -n "${ISOLATED_LAUNCH_UNTIL:-}" ] && [ -n "$listening" ]; then
  echo "open until ${ISOLATED_LAUNCH_UNTIL} exists"
  while [ ! -e "$ISOLATED_LAUNCH_UNTIL" ] && kill -0 "$APP_PID" 2>/dev/null; do sleep 2; done
fi

# Quit only the process started here (another copy may share the bundle id).
if [ "$(ps -o comm= -p "$APP_PID" || true)" = "$exe" ]; then
  kill -TERM "$APP_PID" 2>/dev/null || true
fi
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
}
