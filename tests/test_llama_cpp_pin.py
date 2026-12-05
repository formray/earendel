"""The bundled llama.cpp is pinned twice: the build script fetches it, the engine reports it.
Both must name the same release, commit and archive, or «Motore locale» lies about what runs."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class LlamaCppPinTests(unittest.TestCase):
    def test_the_engine_reports_the_release_the_build_bundles(self):
        script = (ROOT / 'scripts/bundle-llama-cpp.sh').read_text()
        lib = (ROOT / 'host/crates/engine/src/lib.rs').read_text()
        shell = {k: re.search(rf'^{k}="([^"]+)"', script, re.M).group(1) for k in ('release', 'commit', 'expected')}
        rust = {k: re.search(rf'pub const LLAMA_CPP_{k}: &str = "([^"]+)";', lib).group(1)
                for k in ('RELEASE', 'COMMIT', 'ARCHIVE_SHA256')}
        self.assertEqual((shell['release'], shell['commit'], shell['expected']),
                         (rust['RELEASE'], rust['COMMIT'], rust['ARCHIVE_SHA256']))

    def test_the_licence_catalogue_names_the_bundled_release(self):
        script = (ROOT / 'scripts/bundle-llama-cpp.sh').read_text()
        release = re.search(r'^release="([^"]+)"', script, re.M).group(1)
        rows = [line.split('\t') for line in (ROOT / 'docs/third-party/release/components.tsv').read_text().splitlines()]
        self.assertIn(release, [r[2] for r in rows if len(r) > 2 and r[0] == 'bundled' and r[1] == 'llama.cpp'])


if __name__ == '__main__':
    unittest.main()
