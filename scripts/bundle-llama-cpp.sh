#!/bin/bash
# The embedded model engine's llama-server: the official llama.cpp release for macOS arm64
# (Metal), pinned by tag and SHA-256, copied into the app with only the libraries it loads,
# and signed with the app's identity (hardened runtime). MIT; the license goes with it.
# Usage: bundle-llama-cpp.sh <Contents/Resources> <signing identity>
set -euo pipefail
destination="$1"
identity="$2"
release="b12977"
commit="1579b02545274244eb159d204218d8dfab37baf0"
expected="3eca6041c3a4e1a42c56136c34b88c55f5dc52028b8947f3e688548de1d7b1c9"
url="https://github.com/ggml-org/llama.cpp/releases/download/${release}/llama-${release}-bin-macos-arm64.tar.gz"
archive="${HOME}/Library/Caches/Earendel/build/llama-${release}-bin-macos-arm64.tar.gz"
mkdir -p "$(dirname "$archive")"
if [ ! -f "$archive" ]; then
  curl -fL --retry 3 --connect-timeout 15 --max-time 300 "$url" -o "${archive}.partial"
  mv "${archive}.partial" "$archive"
fi
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
if [ "$actual" != "$expected" ]; then
  echo "llama.cpp archive checksum mismatch: $archive" >&2
  exit 1
fi
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
tar -xzf "$archive" -C "$work"
src="${work}/llama-${release}"
out="${destination}/llama.cpp"
rm -rf "$out"
mkdir -p "$out" "${destination}/licenses"
cp -L "${src}/llama-server" "${out}/llama-server"
# The @rpath libraries llama-server loads, followed transitively (@loader_path is the folder).
queue=("${out}/llama-server")
while [ "${#queue[@]}" -gt 0 ]; do
  item="${queue[0]}"
  queue=("${queue[@]:1}")
  for lib in $(otool -L "$item" | awk 'NR>1 {print $1}' | grep '^@rpath/' | sed 's|^@rpath/||'); do
    if [ ! -f "${out}/${lib}" ]; then
      cp -L "${src}/${lib}" "${out}/${lib}"
      queue+=("${out}/${lib}")
    fi
  done
done
cp "${src}/LICENSE" "${destination}/licenses/llama.cpp-MIT.txt"
printf '%s\nrelease %s\ncommit %s\nSHA256 %s\n' "$url" "$release" "$commit" "$expected" > "${out}/PROVENANCE.txt"
for f in "${out}"/*.dylib "${out}/llama-server"; do
  codesign --force --timestamp --options runtime --sign "$identity" "$f"
done
"${out}/llama-server" --version 2>&1 | grep -q "build ${release#b}, commit ${commit:0:9}" || {
  echo "bundled llama-server is not ${release}" >&2
  exit 1
}
echo "llama.cpp ${release} ready ($(ls "$out" | wc -l | tr -d ' ') files)"
