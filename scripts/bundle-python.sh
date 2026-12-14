#!/bin/bash
# Reproducible, relocatable CPython. No Python/Homebrew needed on the recipient Mac.
set -euo pipefail
destination="$1"
identity="$2"
archive="${HOME}/Library/Caches/Earendel/build/cpython-3.12.14-20260901-arm64.tar.gz"
expected="81a359f1cfadd4da11766534c5913791cea55f26e1bb902cacd2a531bb1e4b2b"
url="https://github.com/astral-sh/python-build-standalone/releases/download/20260901/cpython-3.12.14%2B20260901-aarch64-apple-darwin-install_only_stripped.tar.gz"
mkdir -p "$(dirname "$archive")" "$destination"
if [ ! -f "$archive" ]; then
  curl -fL --retry 3 --connect-timeout 15 --max-time 300 "$url" -o "${archive}.partial"
  mv "${archive}.partial" "$archive"
fi
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
if [ "$actual" != "$expected" ]; then
  echo "Python runtime checksum mismatch: $archive" >&2
  exit 1
fi
tar -xzf "$archive" -C "$destination"
printf '%s\nSHA256 %s\n' "$url" "$expected" > "$destination/python/PROVENANCE.txt"
# Sign each real Mach-O before sealing the app. Preserve bundled licenses.
python3 - "$destination/python" "$identity" <<'PY'
from pathlib import Path
import subprocess, sys
root, identity = Path(sys.argv[1]), sys.argv[2]
for path in sorted(root.rglob('*')):
    if path.is_symlink() or not path.is_file():
        continue
    with path.open('rb') as f:
        magic = f.read(4)
    if magic in (b'\xcf\xfa\xed\xfe', b'\xfe\xed\xfa\xcf', b'\xca\xfe\xba\xbe'):
        done = subprocess.run(['codesign', '--force', '--timestamp', '--options', 'runtime',
                               '--sign', identity, str(path)], capture_output=True, text=True)
        if done.returncode:  # codesign's own words in the build log (rc.6, 2026-12-07: only the exit status was kept)
            print(f'codesign failed on {path}: {done.stderr.strip()}', file=sys.stderr, flush=True)
            done.check_returncode()
PY
PYTHONDONTWRITEBYTECODE=1 "$destination/python/bin/python3" -I -B -c 'import asyncio, ssl, sqlite3, ctypes; print("Bundled Python ready")'
