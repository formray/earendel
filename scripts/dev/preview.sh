#!/bin/bash
# usage: preview.sh <commit>   A quick build for Giuseppe to see a fix (about 10 min): no check.sh, no notarization.
# Settings: RC_CHECKOUT_B (and RC_CHECKOUT_A for the chain), RC_BUILDS, RC_HOST_TARGET (a warm cargo target),
# RC_LOGS, EARENDEL_SIGNING_IDENTITY, EARENDEL_NOTARY_PROFILE (chain only). Session 6a used A=Earendel-targets/6a-rc3-build,
# B=Earendel-targets/6a-build-b, RC_HOST_TARGET=Earendel-targets/6a-060-release/host, RC_BUILDS=Earendel-builds on the SSD.
# Signed locally (build-app.sh wants the Developer ID); opened only through isolated-launch.sh, which gives the copy
# its own bundle id and an ad hoc signature, and a test home.
C="$1"; S="${RC_LOGS:-${TMPDIR:-/tmp}/earendel-rc}"; mkdir -p "$S"
B="${RC_CHECKOUT_B:?a detached worktree for the build}"; LOCK="$S/build-b.lock"
until mkdir "$LOCK" 2>/dev/null; do sleep 10; done
trap 'rmdir "$LOCK" 2>/dev/null' EXIT
cd "$B" && git checkout -q --detach "$C" || exit 1
H=$(git rev-parse --short HEAD); D="${RC_BUILDS:?the folder for builds}/preview-$H"
[ -e "$D" ] && { echo "exists $D"; exit 1; }
mkdir -p "$D"; echo "preview start $(date +%T) $H"
(cd chat-ui && nice -n 5 npm run build > "$D/chat-ui-build.log" 2>&1) || { echo "chat-ui build failed"; exit 1; }
CARGO_TARGET_DIR="${RC_HOST_TARGET:-$B/host/target}" EARENDEL_SHELL_DIST="$D" \
  EARENDEL_SIGNING_IDENTITY="${EARENDEL_SIGNING_IDENTITY:?}" \
  EARENDEL_CHAT_UI_DIST="$B/chat-ui/dist" nice -n 5 bash shell/build-app.sh > "$D/build.log" 2>&1 || { echo "build failed"; tail -5 "$D/build.log"; exit 1; }
cat > "$D/OPEN.txt" <<TXT
Preview $H (not checked, not notarized). Open only an APFS copy, isolated:
  T="${RC_BUILDS:?the folder for builds}/try-preview-$H"; mkdir -p "\$T" && cp -c -R "$D/Earendel.app" "\$T/Earendel.app"
  bash "$B/shell/dev-checks/isolated-launch.sh" "\$T/Earendel.app" "\$T/home" 47431
TXT
echo "preview built $(date +%T): $D"
