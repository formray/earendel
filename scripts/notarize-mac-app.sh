#!/bin/bash
# Notarize the built app, staple it, and regenerate the ZIP users receive.
set -euo pipefail
cd "$(dirname "$0")/.."
dist="${1:-dist}"
version="$(tr -d '[:space:]' < VERSION)"
profile="${EARENDEL_NOTARY_PROFILE:?Set EARENDEL_NOTARY_PROFILE to your notarytool keychain profile}"
app="${dist}/Earendel.app"
codesign --verify --deep --strict "$app"
work="$(mktemp -d "${dist}/.notary-XXXXXX")"
trap 'rm -rf "$work"' EXIT
ditto -c -k --keepParent "$app" "$work/submit.zip"
xcrun notarytool submit "$work/submit.zip" --keychain-profile "$profile" --wait --output-format json > "${dist}/notarization-${version}.json"
python3 - "${dist}/notarization-${version}.json" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    result = json.load(f)
print(result)
if result.get('status') != 'Accepted':
    raise SystemExit('Notarization was not accepted; no delivery ZIP regenerated')
PY
xcrun stapler staple "$app"
xcrun stapler validate "$app"
codesign --verify --deep --strict "$app"
spctl --assess --type execute --verbose=2 "$app"
mkdir "$work/Earendel-${version}"
ditto "$app" "$work/Earendel-${version}/Earendel.app"
# The first line names the build: «@VERSION@» becomes VERSION (rc.15 shipped «release candidate 6»).
sed "1s/@VERSION@/${version}/" packaging/INSTRUCTIONS.txt > "$work/Earendel-${version}/INSTRUCTIONS.txt"
ditto -c -k --keepParent "$work/Earendel-${version}" "$work/Earendel-${version}.zip"
mv "$work/Earendel-${version}.zip" "${dist}/Earendel-${version}.zip"
(cd "$dist" && shasum -a 256 "Earendel-${version}.zip" > "Earendel-${version}.zip.sha256")
echo "${dist}/Earendel-${version}.zip"
