"""Supply chain: every third-party artifact the product runs is pinned to exact bytes (Hermes
Agent's exact-pin rule)."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Pins(unittest.TestCase):
    def test_bundled_python_runtime_is_checksummed(self):
        script = (ROOT / 'scripts' / 'bundle-python.sh').read_text()
        self.assertRegex(script, r'expected="[0-9a-f]{64}"')
        self.assertIn('checksum mismatch', script)


    def test_the_bundled_chat_is_one_exact_version_and_every_wheel_is_hashed(self):
        text = (ROOT / 'packaging' / 'open-webui' / 'requirements.txt').read_text()
        entries = re.split(r'\n(?=[A-Za-z0-9])', '\n'.join(l for l in text.splitlines() if not l.startswith('#')))
        entries = [e for e in entries if e.strip()]
        self.assertGreater(len(entries), 100)
        for entry in entries:
            self.assertRegex(entry, r'^[A-Za-z0-9_.-]+(\[[\w,]+\])?==[\w.+-]+ \\\n', entry[:60])
            self.assertRegex(entry, r'--hash=sha256:[0-9a-f]{64}', entry[:60])
        # The chat runs inside the app only (the Docker image it once matched left 2026-11-29).
        self.assertRegex('\n' + text, r'\nopen-webui==\d+\.\d+\.\d+ \\\n')
        script = (ROOT / 'scripts' / 'bundle-open-webui.sh').read_text()
        self.assertIn('--require-hashes -r "$requirements"', script)
        self.assertIn('requirements="packaging/open-webui/requirements.txt"', script)

    def test_chat_files_are_readable_from_another_mac_account(self):
        import subprocess
        import tempfile

        # Exercise the staging step between bytecode generation and the manifest.
        script = (ROOT / 'scripts/bundle-open-webui.sh').read_text()
        staged = script.split('"${dest}/serve.py" >/dev/null\n', 1)[1]
        step, manifest, _ = staged.partition('"$python" -I -B - "$site" "$dest" "$requirements"')
        self.assertTrue(manifest)
        with tempfile.TemporaryDirectory() as folder:
            site = Path(folder) / 'site packages'
            site.mkdir()
            outside = Path(folder) / 'other'
            outside.touch(mode=0o600)
            (site / 'link').symlink_to(outside)
            for name, mode in [('file.pyc', 0o600), ('program', 0o711), ('data', 0o444)]:
                (site / name).touch()
                (site / name).chmod(mode)
            subprocess.run(['bash', '-eu', '-c', 'site="$1"\n' + step, 'test', str(site)], check=True)
            for path, want in [(site / 'file.pyc', 0o644), (site / 'program', 0o755),
                               (site / 'data', 0o444), (outside, 0o600)]:
                self.assertEqual(path.stat().st_mode & 0o777, want, path.name)

    def test_release_shell_remaps_local_paths_and_preserves_flags(self):
        import os
        import shutil
        import subprocess
        import tempfile

        if not shutil.which("rustc"):
            self.skipTest("rustc unavailable")
        script = (ROOT / 'shell/build-app.sh').read_text()
        stage = script.split('# The shell: release,', 1)[1].split('\n', 1)[1].split('BUILD="$(mktemp', 1)[0]
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder).resolve() / 'build account'
            root = home / 'local project'
            (root / 'shell').mkdir(parents=True)
            (root / 'scripts').symlink_to(ROOT / 'scripts')
            env = dict(os.environ, HOME=str(home), ROOT=str(root), CARGO_HOME=str(home / '.cargo'),
                       RUSTUP_HOME=os.environ.get('RUSTUP_HOME', str(Path.home() / '.rustup')),
                       CARGO_ENCODED_RUSTFLAGS='-C\x1fdebuginfo=0')
            probe = 'cargo() { printf "%s" "$CARGO_ENCODED_RUSTFLAGS"; }\n'
            # A caller may already be building the shell on another volume.
            # Exercise both the default target and an explicit path containing spaces.
            env.pop('EARENDEL_SHELL_TARGET_DIR', None)
            for target in (root / 'shell/target', home / 'external target'):
                if target != root / 'shell/target':
                    env['EARENDEL_SHELL_TARGET_DIR'] = str(target)
                args = subprocess.check_output(['bash', '-eu', '-c', probe + stage], text=True,
                                               cwd=root, env=env).split('\x1f')
                self.assertEqual(args[:2], ['-C', 'debuginfo=0'])
                for local, public in [(home, '/home/build'), (home / '.cargo', '/cargo'),
                                      (root, '/sources/earendel'), (target, '/build')]:
                    self.assertIn(f'--remap-path-prefix={local}={public}', args)


class ChatLauncher(unittest.TestCase):
    """scripts/open_webui_serve.py: what earendel-host runs as the chat (chat_server.rs)."""

    def setUp(self):
        import importlib.util
        spec = importlib.util.spec_from_file_location('serve', ROOT / 'scripts' / 'open_webui_serve.py')
        self.serve = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.serve)

    def test_arguments_are_the_ones_the_host_passes(self):
        self.assertEqual(self.serve.arguments(['serve.py', '/b/site-packages', '--port', '47322']),
                         ('/b/site-packages', 47322))
        for wrong in (['serve.py'], ['serve.py', 'x', '--port', 'abc'], ['serve.py', 'x', '--host', '0.0.0.0']):
            with self.assertRaises(SystemExit):
                self.serve.arguments(wrong)

    def test_it_listens_on_this_mac_only(self):
        source = (ROOT / 'scripts' / 'open_webui_serve.py').read_text()
        self.assertIn("host='127.0.0.1'", source)
        self.assertNotIn('0.0.0.0', source)

    def test_it_refuses_to_start_without_the_secret(self):
        import os
        from unittest.mock import patch
        with patch.dict(os.environ, {'WEBUI_SECRET_KEY': ''}), self.assertRaises(SystemExit) as stop:
            self.serve.main(['serve.py', '/nowhere', '--port', '1'])
        self.assertIn('WEBUI_SECRET_KEY', str(stop.exception))

    def test_it_stops_when_the_host_is_gone(self):
        import subprocess, sys, tempfile, textwrap, time
        with tempfile.TemporaryDirectory() as temp:
            # A parent that starts a child running watch_parent, prints its pid and exits at once.
            child = textwrap.dedent(f"""
                import importlib.util, os, sys, time
                spec = importlib.util.spec_from_file_location('serve', {str(ROOT / 'scripts' / 'open_webui_serve.py')!r})
                serve = importlib.util.module_from_spec(spec); spec.loader.exec_module(serve)
                serve.PARENT_POLL_S = 0.05
                import signal, threading
                signal.signal(signal.SIGTERM, lambda *a: os._exit(0))
                threading.Thread(target=serve.watch_parent, args=(os.getppid(),), daemon=True).start()
                time.sleep(30)
            """)
            parent = ('import subprocess, sys\n'
                      f'p = subprocess.Popen([sys.executable, "-c", {child!r}], stdout=subprocess.DEVNULL, '
                      'stderr=subprocess.DEVNULL)\n'
                      'print(p.pid, flush=True)\n')
            out = subprocess.run([sys.executable, '-c', parent], capture_output=True, text=True, timeout=30)
            pid = int(out.stdout.split()[0])
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                if subprocess.run(['ps', '-p', str(pid)], capture_output=True).returncode != 0:
                    break
                time.sleep(0.05)
            self.assertNotEqual(subprocess.run(['ps', '-p', str(pid)], capture_output=True).returncode, 0,
                                'the chat outlived its host')


if __name__ == '__main__':
    unittest.main()

