#!/bin/bash
# usage: release-chain.sh <commit> <prefix>   (coordinator, rc.5 on: the signed build runs beside check.sh)
# Settings: RC_CHECKOUT_B (and RC_CHECKOUT_A for the chain), RC_BUILDS, RC_HOST_TARGET (a warm cargo target),
# RC_LOGS, EARENDEL_SIGNING_IDENTITY, EARENDEL_NOTARY_PROFILE (chain only), RC_NO_NOTARIZE (build and check only). Session 6a used A=Earendel-targets/6a-rc3-build,
# B=Earendel-targets/6a-build-b, RC_HOST_TARGET=Earendel-targets/6a-060-release/host, RC_BUILDS=Earendel-builds on the SSD.
# check.sh runs in checkout A, the Developer ID build in checkout B (its own cargo targets, so neither waits on
# the other's lock). Notarized only when check.sh is green; a red check renames the build folder «discarded-…».
C="$1"; P="$2"
S="${RC_LOGS:-${TMPDIR:-/tmp}/earendel-rc}"; mkdir -p "$S"
A="${RC_CHECKOUT_A:?a detached worktree for check.sh}"; B="${RC_CHECKOUT_B:?a detached worktree for the build}"
LOCK="$S/build-b.lock"
(cd "$A" && git checkout -q --detach "$C") || exit 1
H=$(cd "$A" && git rev-parse --short HEAD); D="${RC_BUILDS:?the folder for builds}/$P-$H"
[ -e "$D" ] && { echo "exists $D"; exit 1; }
until mkdir "$LOCK" 2>/dev/null; do sleep 10; done
trap 'rmdir "$LOCK" 2>/dev/null' EXIT
(cd "$B" && git checkout -q --detach "$C") || exit 1
echo "start $(date +%T) $H"
# A script's background job ignores SIGINT and SIGQUIT, and bash cannot undo that; check.sh's terminal tests
# send ^C to what they run, so it starts with both at their defaults (perl resets them, then execs).
( cd "$A" && nice -n 10 perl -e '$SIG{INT}=$SIG{QUIT}="DEFAULT"; exec @ARGV' bash scripts/check.sh > "$S/check-$P-$H.log" 2>&1; echo $? > "$S/check-$P-$H.code" ) &
CHECK=$!
mkdir -p "$D"
( cd "$B" && (cd chat-ui && nice -n 10 npm run build > "$D/chat-ui-build.log" 2>&1) && \
  CARGO_TARGET_DIR="${RC_HOST_TARGET:-$B/host/target}" EARENDEL_SHELL_DIST="$D" \
  EARENDEL_SIGNING_IDENTITY="${EARENDEL_SIGNING_IDENTITY:?}" \
  EARENDEL_CHAT_UI_DIST="$B/chat-ui/dist" nice -n 5 bash shell/build-app.sh > "$D/build.log" 2>&1 )
BUILD=$?
echo "build $([ $BUILD = 0 ] && echo done || echo FAILED) $(date +%T)"
wait $CHECK; CODE=$(cat "$S/check-$P-$H.code")
if [ "$CODE" != 0 ]; then
  echo "check RED $(date +%T)"; grep -E "^FAIL|FAILED|error\[" "$S/check-$P-$H.log" | head -20
  mv "$D" "$(dirname "$D")/discarded-$(basename "$D")"; exit 1
fi
echo "check green $(date +%T)"
[ $BUILD = 0 ] || { tail -8 "$D/build.log"; exit 1; }
# Not to be notarized: RC_NO_NOTARIZE=1 at start, or `touch "$D/no-notarize"` while the chain runs (instead of killing
# it: a kill aimed at the wrong one of its PIDs let a chain go on to notarize a build, 2026-12-06).
if [ -n "$RC_NO_NOTARIZE" ] || [ -e "$D/no-notarize" ]; then
  echo "not notarized (asked) $(date +%T)"; mv "$D" "$(dirname "$D")/walk-$(basename "$D")-unnotarized"; exit 0
fi
EARENDEL_NOTARY_PROFILE="${EARENDEL_NOTARY_PROFILE:?}" bash "$B/scripts/notarize-mac-app.sh" "$D" > "$D/notarize.log" 2>&1 || { echo "notarize failed"; tail -8 "$D/notarize.log"; exit 1; }
echo "notarized $(date +%T)"; tail -4 "$D/notarize.log"; ls "$D"
