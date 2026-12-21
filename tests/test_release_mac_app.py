"""Exercise the complete release command in a disposable repository with fake Apple tools."""
import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]


class ReleaseKitTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        base = Path(self.temp.name)
        self.repo = base / "checkout"
        self.out = base / "candidate files"
        self.bin = base / "bin"
        self.bin.mkdir()
        self.log = base / "calls"
        self.env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", CALLS=str(self.log),
                        EARENDEL_DIST_DIR=str(self.out), EARENDEL_NOTARY_PROFILE="")
        for name in ("scripts/release-mac-app.sh", "scripts/notarize-mac-app.sh",
                     "packaging/licences.py", "packaging/release_inventory.py"):
            dest = self.repo / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, dest)
        self.write("VERSION", "1.0\n")
        self.write("docs/releases/1.0.md", "# Fixture notes\n")
        self.write("packaging/INSTRUCTIONS.txt", "Example")
        resources = "fixture/Earendel.app/Contents/Resources/"
        self.write(resources + "open-webui/MANIFEST.tsv", "test")
        executable = self.repo / "fixture/Earendel.app/Contents/MacOS/Earendel"
        executable.parent.mkdir()
        segment = struct.pack("<II16sQQQQIIII", 0x19, 152, b"__TEXT", 0, 0, 0, 0, 0, 0, 1, 0)
        section = struct.pack("<16s16sQQIIIIIIII", b"__text", b"__TEXT", 0, 4, 184, 0, 0, 0, 0, 0, 0, 0)
        executable.write_bytes(struct.pack("<8I", 0xfeedfacf, 0x100000c, 0, 2, 1, 152, 0, 0)
                               + segment + section + b"code")
        self.catalog = self.repo / "docs/third-party/release"
        self.catalog.mkdir(parents=True)
        chat = "<main>Fixture chat</main>"
        self.write(resources + "chat-ui/index.html", chat)
        digest = hashlib.sha256(chat.encode()).hexdigest()
        (self.catalog / "chat-ui-payload.tsv").write_text(f"path\tsha256\nindex.html\t{digest}\n")
        notice = hashlib.sha256(b"terms").hexdigest() + ".txt"
        (self.catalog / "components.tsv").write_text(f"kind\tcomponent\tversion\tnotices\ncrate\texample\t1\t{notice}\n")
        (self.catalog / "files.tsv").write_text("path\tdistribution\n")
        with zipfile.ZipFile(self.catalog / "notices.zip", "w") as archive:
            archive.writestr(zipfile.ZipInfo(notice), b"terms", compress_type=zipfile.ZIP_DEFLATED)
        # Include inventory filenames in the fixture just as the real build does.
        for name in ("bundle-paths.txt.gz", "macho.tsv", "browser-payload.tsv"):
            (self.catalog / name).touch()
        shutil.copytree(self.catalog, self.repo / resources / "licenses/release")
        generated = base / "inventory"
        subprocess.run(["python3", "packaging/release_inventory.py", str(self.repo / resources),
                        str(generated)], check=True, cwd=self.repo)
        shutil.copytree(generated, self.catalog, dirs_exist_ok=True)
        self.write("scripts/build-mac-app.sh", '''set -eu
cp -R fixture/Earendel.app "$EARENDEL_DIST_DIR/"
r="$EARENDEL_DIST_DIR/Earendel.app/Contents/Resources/licenses/release"
cp docs/third-party/release/* "$r"
if [ "${DAMAGE:-}" = notice ]; then echo altered > "$r/notices.zip"; fi
if [ "${DAMAGE:-}" = chat ]; then echo altered > "$r/../../chat-ui/index.html"; fi
if [ "${DAMAGE:-}" = payload ]; then echo extra > "$r/../new-data"; fi
echo "fixture archive" > "$EARENDEL_DIST_DIR/Earendel-1.0.zip"
''')
        for name, body in {
            "cargo": 'case "$1" in tree) echo "earendel-verify v1 (/fixture)";; *) echo cargo-fixture;; esac',
            "codesign": 'case "$1" in --verify) [ "${DAMAGE:-}" != unsigned ] || [[ "${!#}" == *.app ]];; -d*) echo "flags=0x10000(runtime)" >&2; [ "${DAMAGE:-}" != runtime ] || echo "flags=0x0(none)" >&2;; esac',
            "lipo": 'echo arm64',
            "sw_vers": "echo macOS-fixture",
            "xcodebuild": "echo Xcode-fixture",
            "rustc": "echo rustc-fixture",
            "swiftc": "echo Swift-fixture",
            "spctl": '[ "${DAMAGE:-}" != gatekeeper ]',
            "xcrun": '''case "$1 $2" in
"notarytool submit") echo '{"status":"Accepted"}';;
"stapler validate") [ "${DAMAGE:-}" != ticket ];;
*) echo tool-fixture;;
esac''',
            "ditto": '''if [ "$1" = "-c" ]; then echo "stapled archive" > "${!#}"; else cp -R "$1" "$2"; fi''',
        }.items():
            target = self.bin / name
            target.write_text(f'#!/bin/bash\necho "{name} $*" >> "$CALLS"\n{body}\n')
            target.chmod(0o755)
        self.git("init", "-q")
        self.git("add", ".")
        self.git("-c", "user.name=Fixture", "-c", "user.email=fixture@localhost", "commit", "-qm", "fixture")

    def write(self, name, text):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def release(self, **env):
        return subprocess.run(["bash", "scripts/release-mac-app.sh"], cwd=self.repo, env=self.env | env,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    def test_without_profile_records_skip_and_exact_checksum(self):
        result = self.release()
        self.assertEqual(result.returncode, 0, result.stdout)
        notes = (self.out / "RELEASE.md").read_text()
        self.assertIn("# Fixture notes", notes)
        self.assertIn(self.git("rev-parse", "HEAD"), notes)
        self.assertIn("Xcode-fixture", notes)
        self.assertIn("skipped", result.stdout.lower())
        self.assertNotIn("notarytool submit", self.log.read_text())
        digest = hashlib.sha256((self.out / "Earendel-1.0.zip").read_bytes()).hexdigest()
        self.assertIn(digest, notes)
        self.assertEqual((self.out / "Earendel-1.0.zip.sha256").read_text(),
                         digest + "  Earendel-1.0.zip\n")

    def test_profile_checks_final_stapled_archive(self):
        result = self.release(EARENDEL_NOTARY_PROFILE="fixture")
        self.assertEqual(result.returncode, 0, result.stdout)
        log = self.log.read_text()
        for event in ("notarytool submit", "stapler staple", "stapler validate", "spctl --assess"):
            self.assertIn(event, log)
        self.assertEqual((self.out / "Earendel-1.0.zip").read_text(), "stapled archive\n")

    def test_drift_shows_remediation_and_blocks_submission(self):
        result = self.release(DAMAGE="payload", EARENDEL_NOTARY_PROFILE="fixture")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("new-data", result.stdout)
        self.assertIn("git add", result.stdout)
        self.assertFalse((self.out / "RELEASE.md").exists())

    def test_modified_packaged_notice_blocks_release(self):
        result = self.release(DAMAGE="notice")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing or altered packaged licence material", result.stdout)

    def test_modified_chat_blocks_submission(self):
        result = self.release(DAMAGE="chat", EARENDEL_NOTARY_PROFILE="fixture")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("changed browser payload index.html", result.stdout)
        self.assertNotIn("notarytool submit", self.log.read_text())

    def test_missing_runtime_blocks_submission(self):
        result = self.release(DAMAGE="runtime", EARENDEL_NOTARY_PROFILE="fixture")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("runtime", result.stdout)
        self.assertNotIn("notarytool submit", self.log.read_text())

    def test_invalid_nested_signature_blocks_submission(self):
        result = self.release(DAMAGE="unsigned", EARENDEL_NOTARY_PROFILE="fixture")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("notarytool submit", self.log.read_text())

    def test_gatekeeper_or_stapler_failure_blocks_delivery(self):
        for failure in ("ticket", "gatekeeper"):
            self.out = self.out.parent / failure
            result = self.release(DAMAGE=failure, EARENDEL_NOTARY_PROFILE="fixture",
                                  EARENDEL_DIST_DIR=str(self.out))
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse((self.out / "RELEASE.md").exists())

    def test_unregistered_payload_owner_blocks_release(self):
        self.write("fixture/Earendel.app/Contents/Resources/vendor.js", "example")
        with (self.catalog / "files.tsv").open("a") as stream:
            stream.write("vendor.js\tunregistered owner\n")
        self.git("add", ".")
        self.git("-c", "user.name=Fixture", "-c", "user.email=fixture@localhost", "commit", "-qm", "vendor")
        result = self.release()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Unregistered owner", result.stdout)

    def test_dirty_checkout_blocks_build(self):
        self.write("dirty.txt", "changed")
        result = self.release()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("clean", result.stdout.lower())
        self.assertFalse(self.out.exists())
