#!/bin/bash
# The job's use_app tool sees and uses a window app the job built through Cua's cua-driver
# (github.com/trycua/cua, MIT): the official release, pinned by tag and SHA-256, only the command-line
# binary and its THIRD_PARTY_NOTICES.md (no CuaDriver.app, SDK library, Node module or cursor theme),
# thinned to arm64 and signed with
# the app's identity (hardened runtime, no entitlements: its own were Cua's team's). The host runs it
# embedded, so macOS asks for Accessibility and Screen Recording in Earendel's name, and always with
# no network (host/crates/job/src/app_use.rs NO_NETWORK): it would check GitHub for updates and send
# telemetry otherwise. The MIT licence of the tag goes with it.
# Usage: bundle-cua-driver.sh <Contents/Resources> <signing identity>
set -euo pipefail
destination="$1"
identity="$2"
version="0.73.7"
tag="cua-driver-rs-v${version}"
commit="fb3fb6b9a05ac64c9a3775e226814aab2718a0c9"
expected="6606a4c3fc9915f704f72d930ec4282851ebf0478a9ae786371d180e96e3f417"
notices_expected="5860ee54b73d3d84f8af8a3c3fc996739755297d91e259314416378548ee8f6d"
url="https://github.com/trycua/cua/releases/download/${tag}/cua-driver-rs-${version}-darwin-arm64.tar.gz"
licence="scripts/licenses/cua-driver-MIT.txt"
licence_expected="c0779290c1d4783169aa3dbfb55feb505e563ef8a004bbf55298ceffcfbda8d9"
archive="${HOME}/Library/Caches/Earendel/build/cua-driver-rs-${version}-darwin-arm64.tar.gz"
mkdir -p "$(dirname "$archive")"
if [ ! -f "$archive" ]; then
  curl -fL --retry 3 --connect-timeout 15 --max-time 600 "$url" -o "${archive}.partial"
  mv "${archive}.partial" "$archive"
fi
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
if [ "$actual" != "$expected" ]; then
  echo "cua-driver archive checksum mismatch: $archive" >&2
  exit 1
fi
# LICENSE.md of the tag's commit (the archive's LICENSE is the same text) (https://raw.githubusercontent.com/trycua/cua/${commit}/LICENSE.md).
[ "$(shasum -a 256 "$licence" | awk '{print $1}')" = "$licence_expected" ] || { echo "cua-driver licence text changed: $licence" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
tar -xzf "$archive" -C "$work"
src="${work}/cua-driver-rs-${version}-darwin-arm64/cua-driver"
notices="${work}/cua-driver-rs-${version}-darwin-arm64/THIRD_PARTY_NOTICES.md"
[ "$(shasum -a 256 "$notices" | awk '{print $1}')" = "$notices_expected" ] || { echo "cua-driver notices changed: $notices" >&2; exit 1; }
[ -f "$src" ] || { echo "no cua-driver in $archive" >&2; exit 1; }
out="${destination}/cua-driver"
rm -rf "$out"
mkdir -p "$out" "${destination}/licenses"
lipo "$src" -thin arm64 -output "${out}/cua-driver"
chmod 755 "${out}/cua-driver"
codesign --remove-signature "${out}/cua-driver"
codesign --force --timestamp --options runtime --sign "$identity" "${out}/cua-driver"
cp "$licence" "${destination}/licenses/cua-driver-MIT.txt"
cp "$notices" "${destination}/licenses/cua-driver-THIRD_PARTY_NOTICES.md"
printf '%s\ntag %s\ncommit %s\nSHA256 %s\nshipped: the arm64 slice of cua-driver, re-signed\n' "$url" "$tag" "$commit" "$expected" > "${out}/PROVENANCE.txt"
# Its version, asked with no network, a private home and telemetry off (never the person's home).
home="$(mktemp -d)"
reported="$(env -i HOME="$home" PATH=/usr/bin:/bin CUA_DRIVER_RS_TELEMETRY_ENABLED=0 CUA_TELEMETRY_ENABLED=0 CUA_DRIVER_RS_UPDATE_CHECK=0 \
  /usr/bin/sandbox-exec -p '(version 1)(allow default)(deny network-outbound (remote ip))(deny network-inbound (local ip))' "${out}/cua-driver" --version 2>&1 || true)"
rm -rf "$home"
[ "$reported" = "cua-driver ${version}" ] || { echo "bundled cua-driver is not ${version}: ${reported}" >&2; exit 1; }
echo "cua-driver ${version} ready ($(du -sh "$out" | cut -f1))"
