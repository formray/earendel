"""cua-driver (use_app) is pinned once, in scripts/bundle-cua-driver.sh: the licence catalogue names that
version, the licence text shipped is the one the script checks, and the build bundles it."""
import hashlib
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class CuaDriverPinTests(unittest.TestCase):
    def setUp(self):
        self.script = (ROOT / 'scripts/bundle-cua-driver.sh').read_text()

    def pin(self, key):
        return re.search(rf'^{key}="([^"]+)"', self.script, re.M).group(1)

    def test_the_licence_shipped_is_the_one_the_script_checks(self):
        text = (ROOT / 'scripts/licenses/cua-driver-MIT.txt').read_bytes()
        self.assertEqual(hashlib.sha256(text).hexdigest(), self.pin('licence_expected'))
        self.assertIn(b'MIT License', text)

    def test_the_licence_catalogue_names_the_bundled_version(self):
        rows = [line.split('\t') for line in (ROOT / 'docs/third-party/release/components.tsv').read_text().splitlines()]
        self.assertIn(self.pin('version'), [r[2] for r in rows if len(r) > 2 and r[0] == 'bundled' and r[1] == 'cua-driver'])
        notices = [r[5].split() for r in rows if len(r) > 5 and r[0] == 'bundled' and r[1] == 'cua-driver'][0]
        self.assertIn(self.pin('notices_expected') + '.txt', notices, "Cua's THIRD_PARTY_NOTICES.md is catalogued")

    def test_the_build_bundles_it_and_requires_it(self):
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('bash scripts/bundle-cua-driver.sh "${APP}/Contents/Resources" "$IDENTITY"', build)
        for path in ('cua-driver/cua-driver', 'cua-driver/PROVENANCE.txt', 'licenses/cua-driver-MIT.txt', 'licenses/cua-driver-THIRD_PARTY_NOTICES.md'):
            self.assertIn(f'  {path}\n', build)

    def test_the_driver_never_reaches_the_network(self):
        self.assertIn('(deny network-outbound (remote ip))', self.script)
        app_use = (ROOT / 'host/crates/job/src/app_use.rs').read_text()
        self.assertIn('(deny network-outbound (remote ip))', app_use)


if __name__ == '__main__':
    unittest.main()
