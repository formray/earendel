"""The app ships valid bytecode for the host and the bundled standard library (2026-10-25).

python-build-standalone ships no __pycache__ and every launcher runs Python with -B, so without
shipped .pyc each start of the task module compiled the host from source (0.37 s of CPU against
0.07 s). The build compiles them with unchecked-hash, which Python never re-validates: a missing,
timestamp-based or stale .pyc must stop the build instead of shipping silently.
"""
import importlib.util
import marshal
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import bundle_bytecode

LIB = f'python/lib/python{sys.version_info.major}.{sys.version_info.minor}'


def fake_bundle(base):
    """A Resources folder shaped like the app's, with no bytecode, as the runtime arrives."""
    resources = Path(base) / 'Earendel.app/Contents/Resources'
    for rel, text in {
        'task_loop.py': 'import developer_jobs\n',
        'developer_jobs.py': 'VALUE = 1\n',
        'developer-support/leggi_dati.py': 'SEEDED = True\n',
        f'{LIB}/json/__init__.py': 'X = 1\n',
        f'{LIB}/shlex.py': 'Y = 2\n',
        f'{LIB}/test/test_big.py': 'Z = 3\n',
        f'{LIB}/tkinter/__init__.py': 'W = 4\n',
        f'{LIB}/ensurepip/__init__.py': 'U = 6\n',
        f'{LIB}/site-packages/pip/__init__.py': 'V = 5\n',
    }.items():
        path = resources / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    return resources


def pyc(source):
    return Path(importlib.util.cache_from_source(str(source)))


class BundleBytecode(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def test_a_bundle_without_bytecode_is_refused(self):
        resources = fake_bundle(self.tmp.name)
        problems = bundle_bytecode.problems(resources, LIB)
        self.assertIn('missing: task_loop.py', problems)
        self.assertIn('missing: developer_jobs.py', problems)
        self.assertIn(f'missing: {LIB}/shlex.py', problems)
        self.assertIn(f'missing: {LIB}/json/__init__.py', problems)
        self.assertEqual(bundle_bytecode.main(['--check', str(resources), LIB]), 1)
        self.assertEqual(bundle_bytecode.main([str(resources), LIB]), 0)  # what the build runs

    def test_compiled_bundle_passes_with_unchecked_hash_bytecode(self):
        resources = fake_bundle(self.tmp.name)
        bundle_bytecode.compile_bundle(resources, LIB)
        self.assertEqual(bundle_bytecode.problems(resources, LIB), [])
        for rel in ('developer_jobs.py', f'{LIB}/shlex.py'):
            flags = int.from_bytes(pyc(resources / rel).read_bytes()[4:8], 'little')
            self.assertEqual(flags, 0b01, rel)  # hash-based, check_source off
        # Test suites, pip and seeded project helpers are neither compiled nor required.
        for rel in (f'{LIB}/test/test_big.py', f'{LIB}/site-packages/pip/__init__.py', 'developer-support/leggi_dati.py'):
            self.assertFalse(pyc(resources / rel).exists(), rel)
        # A chat command at the open level makes a venv with this Python (ensurepip) and runs the person's
        # scripts with it (tkinter): their bytecode is shipped, or Python writes it into the signed app
        # (live f36f87c2a, 2026-12-05: ensurepip/__pycache__ added, «a sealed resource is missing or invalid»).
        for rel in (f'{LIB}/ensurepip/__init__.py', f'{LIB}/tkinter/__init__.py'):
            self.assertTrue(pyc(resources / rel).exists(), rel)

    def test_a_source_changed_after_compiling_is_refused(self):
        # unchecked-hash bytecode would keep running the old code without a word.
        resources = fake_bundle(self.tmp.name)
        bundle_bytecode.compile_bundle(resources, LIB)
        (resources / 'developer_jobs.py').write_text('VALUE = 2\n')
        self.assertEqual(bundle_bytecode.problems(resources, LIB), ['stale: developer_jobs.py'])

    def test_timestamp_bytecode_is_refused(self):
        # The app is copied and zipped: timestamps change, and -B never rewrites the cache.
        import py_compile
        resources = fake_bundle(self.tmp.name)
        bundle_bytecode.compile_bundle(resources, LIB)
        py_compile.compile(str(resources / 'developer_jobs.py'), doraise=True,
                           invalidation_mode=py_compile.PycInvalidationMode.TIMESTAMP)
        self.assertEqual(bundle_bytecode.problems(resources, LIB), ['not unchecked-hash: developer_jobs.py'])

    def test_exclusions_follow_the_bundle_not_the_build_folder(self):
        # A dist folder under a path named "test" must not exclude the whole standard library.
        resources = fake_bundle(Path(self.tmp.name) / 'test' / 'tests')
        bundle_bytecode.compile_bundle(resources, LIB)
        self.assertEqual(bundle_bytecode.problems(resources, LIB), [])
        self.assertTrue(pyc(resources / f'{LIB}/shlex.py').exists())

    def test_tracebacks_use_a_stable_bundle_path(self):
        with tempfile.TemporaryDirectory(prefix="private-build-name-") as root:
            resources = fake_bundle(root)
            bundle_bytecode.compile_bundle(resources, LIB)
            for path in bundle_bytecode.sources(resources, LIB):
                blob = pyc(path).read_bytes()
                self.assertNotIn(os.fsencode(root), blob)
                code = marshal.loads(blob[16:])
                self.assertEqual(code.co_filename,
                                 "/Earendel/Contents/Resources/" + path.relative_to(resources).as_posix())

    def test_the_build_compiles_with_the_bundled_python_after_every_copy_and_before_signing(self):
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        step = re.search(r'^"\$RES_PY" -I -B scripts/bundle_bytecode\.py "\$\{APP\}/Contents/Resources" '
                         r'"python/lib/python3\.12"$', build, re.M)
        self.assertIsNotNone(step)
        self.assertIn('RES_PY="${APP}/Contents/Resources/python/bin/python3"', build)
        last_copy = max(m.start() for m in re.finditer(r'^(cp|sed) .*\$\{APP\}', build, re.M))
        self.assertLess(last_copy, step.start())
        # The app's own signature, last: since ai/voice it carries the microphone's entitlements.
        sign_app = re.search(r'^codesign --force --timestamp --options runtime (?:--entitlements \S+ )?--sign "\$IDENTITY" "\$\{APP\}"$', build, re.M)
        self.assertIsNotNone(sign_app)
        self.assertLess(step.start(), sign_app.start())
        self.assertNotIn('compileall', build)  # one way to compile, the checked one
        self.assertIn('/cpython-3.12.', (ROOT / 'scripts/bundle-python.sh').read_text())  # the lib folder above


if __name__ == '__main__':
    unittest.main()
