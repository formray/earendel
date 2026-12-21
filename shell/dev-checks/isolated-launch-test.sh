#!/bin/bash
# bash shell/dev-checks/isolated-launch-test.sh
# Exercise the launcher on a disposable plist and an EMPTY executable.
# No app, real LaunchServices, profile, process lookup or signals.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd -P)"
if [ "${1:-}" = --fixture ]; then
  shift
  dscl() { echo "NFSHomeDirectory: $HOME"; }
  id() { echo fixture; }
  find() { :; }
  defaults() { echo fixture; }
  lsof() {
    [ -f "$TMPDIR/running" ] || return 1
    if [ -x "${TMPDIR}/moved.app/Contents/MacOS/Earendel" ] ||
       { [ ! -e "$TMPDIR/moved.app" ] && [ -x "$exe" ]; }; then
      touch "$TMPDIR/unsafe-running"
    fi
    echo 42002
  }
  codesign() {
    [ -x "$exe" ] || return 1
    cp "$plist" "$TMPDIR/signed.plist"
    # Signing can replace the original inode.
    cp -p "$exe" "$exe.new" && mv "$exe.new" "$exe"
    [ -z "${FAIL_SIGN:-}" ]
  }
  open() {
    [ -x "$exe" ] || return 1
    printf '%s\n' "$@" > "$TMPDIR/open.args"
    touch "$TMPDIR/running" "$SUPPORT/task-loop.log"
    if [ "$0" = "$TMPDIR/edited-launcher.sh" ]; then
      # A checkout can rewrite a script in place while the test waits.
      # Replace the tail of our scratch file, never the tracked launcher.
      printf '%32768s\nexit 91\n' '' > "$TMPDIR/edited-launcher.sh"
    fi
    if [ -n "${MOVE_COPY:-}" ]; then
      mv "$APP" "$TMPDIR/moved.app"
      ln -s "$TMPDIR/other.app" "$APP"
    fi
  }
  pgrep() { echo 42001; }
  ps() {
    if [ "${!#}" = 42001 ]; then
      echo "$APP/Contents/MacOS/Earendel"
    else
      echo "$APP/Contents/Resources/earendel-host"
    fi
  }
  kill() {
    if [ "$1" = -TERM ]; then
      if [ -n "${MOVE_COPY:-}" ]; then
        [ ! -x "$TMPDIR/moved.app/Contents/MacOS/Earendel" ] || touch "$TMPDIR/unsafe-quit"
      else
        [ ! -x "$exe" ] || touch "$TMPDIR/unsafe-quit"
      fi
      rm -f "$TMPDIR/running"
    fi
    [ -e "$TMPDIR/running" ]
  }
  sleep() { :; }
  if [ -n "${EDIT_LAUNCHER:-}" ]; then
    {
      declare -f dscl id find defaults lsof codesign open pgrep ps kill sleep
      cat "$here/isolated-launch.sh"
    } > "$TMPDIR/edited-launcher.sh"
    exec bash "$TMPDIR/edited-launcher.sh" "$@"
  fi
  source "$here/isolated-launch.sh" "$@"
  exit 1
fi

scratch="$(mktemp -d "$here/../../isolated-launch-test.XXXXXXXX")"
scratch="$(cd "$scratch" && pwd -P)"
trap 'rm -rf "$scratch"' EXIT
export HOME="$scratch/user" TMPDIR="$scratch" ISOLATED_LAUNCH_VIA_OPEN=1
export ISOLATED_ENGINE_PORT=55432 ISOLATED_CHAT_PORT=55431 EARENDEL_SHELL_SKIP_SETUP=1
unset ISOLATED_REUSE_HOME ISOLATED_MODELS_DIR ISOLATED_LAUNCH_UNTIL
app="$scratch/Test Copy.app"
dir="$scratch/test home"
export exe="$app/Contents/MacOS/Earendel" plist="$app/Contents/Info.plist"
mkdir -p "$HOME" "$app/Contents/MacOS"
touch "$exe"
chmod u+x "$exe"
python3 -I -B - "$plist" <<'PY'
import plistlib, sys
with open(sys.argv[1], 'wb') as out:
    plistlib.dump(dict(CFBundleIdentifier="com.formray.earendel.shell", CFBundleExecutable="Earendel",
                       LSEnvironment=dict(HOME="/stale", EARENDEL_SHELL_PORT="47321")), out)
PY
launch() { bash "$here/isolated-launch-test.sh" --fixture "$app" "$1" "$2"; }
check() {
  [ "$(/usr/libexec/PlistBuddy -c 'Print :LSEnvironment:HOME' "$plist")" = "$dir/home" ]
  [ "$(/usr/libexec/PlistBuddy -c 'Print :LSEnvironment:EARENDEL_SHELL_PORT' "$plist")" = "$1" ]
  python3 -I -B - "$TMPDIR/signed.plist" "$TMPDIR/open.args" "$dir/home" "$1" "$exe" <<'PY'
import os, plistlib, sys
plist, args, home, port, exe = sys.argv[1:]
with open(plist, 'rb') as f:
    info = plistlib.load(f)
passed = open(args).read().splitlines()
bid = "com.formray.earendel.isolated-launch-" + port
assert info["CFBundleIdentifier"] == bid
for k, v in dict(HOME=home, CFFIXED_USER_HOME=home, EARENDEL_TEST_ISOLATION="1",
                 EARENDEL_SUPPORT_DIR=home+"/Library/Application Support/Earendel",
                 EARENDEL_SHELL_PORT=port, EARENDEL_SHELL_CHAT_PORT="55431",
                 EARENDEL_SHELL_SWIFT_DOMAIN=bid+".swift", EARENDEL_SHELL_SKIP_SETUP="1").items():
    assert info["LSEnvironment"].get(k) == v, k
    assert k+"="+v in passed, k
assert not os.access(exe, os.X_OK), "LaunchServices could still reopen the copy"
PY
  [ ! -e "$TMPDIR/unsafe-quit" ]
  [ ! -e "$TMPDIR/unsafe-running" ] || { echo 'copy still executable during run' >&2; exit 1; }
}
launch "$dir" 55430
check 55430
export ISOLATED_REUSE_HOME=1
launch "$dir" 55433
check 55433
EDIT_LAUNCHER=1 launch "$dir" 55434
check 55434
[ ! -e "$scratch/running" ]
refuse() {
  if launch "$1" "$2"; then echo "unexpected launch" >&2; exit 1; fi
  [ ! -x "$exe" ] && [ ! -e "$TMPDIR/running" ] || exit 1
}
refuse "$dir" 47321
refuse "$dir" 55431
mkdir "$scratch/alias"
ln -s "$HOME" "$scratch/alias/home"
refuse "$scratch/alias" 55430
mkdir -p "$scratch/nested/home"
ln -s "$HOME/Library" "$scratch/nested/home/Library"
refuse "$scratch/nested" 55430
refuse "$HOME" 55430
refuse "$HOME/Library" 55430
FAIL_SIGN=1 refuse "$dir" 55430
mkdir -p "$scratch/other.app/Contents/MacOS"
other="$scratch/other.app/Contents/MacOS/Earendel"
touch "$other"
chmod u+x "$other"
MOVE_COPY=1 launch "$dir" 55430
[ -x "$other" ] && [ ! -x "$scratch/moved.app/Contents/MacOS/Earendel" ] && [ ! -e "$scratch/unsafe-quit" ] || exit 1
if launch "$dir" 55430; then echo "accepted a symlink" >&2; exit 1; fi
[ -x "$other" ]
echo "ok: isolated environment, guarded quit, reuse and refusal paths"
