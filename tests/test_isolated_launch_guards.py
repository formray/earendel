"""shell/dev-checks/isolated-launch.sh refuses before it touches anything.

A copy whose engine port is already served attaches to that engine instead of starting its own (LEARNINGS
2026-12-11): its jobs would run on the person's engine. The script must refuse, and must never re-sign or
launch anything when it does. Nothing is launched here: the fake app is never reached.
"""
import socket
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / 'shell' / 'dev-checks' / 'isolated-launch.sh'


def free_port() -> int:
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


class IsolatedLaunchGuards(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        base = Path(self.tmp.name)
        self.app = base / 'Fake.app'
        exe = self.app / 'Contents' / 'MacOS' / 'Earendel'
        exe.parent.mkdir(parents=True)
        exe.write_text('#!/bin/sh\nexit 0\n')
        exe.chmod(0o755)
        (self.app / 'Contents' / 'Info.plist').write_text('<plist><dict></dict></plist>')
        self.dir = base / 'run'

    def tearDown(self):
        self.tmp.cleanup()

    def run_script(self, env_extra, avoid=()):
        port = free_port()
        while port in avoid or port + 1 in avoid:
            port = free_port()
        env = {'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'HOME': self.tmp.name, **env_extra}
        return subprocess.run(['bash', str(SCRIPT), str(self.app), str(self.dir), str(port)],
                              env=env, capture_output=True, text=True, timeout=60)

    def test_refuses_when_the_engine_port_is_already_served(self):
        with socket.socket() as busy:
            busy.bind(('127.0.0.1', 0))
            busy.listen(1)
            engine_port = busy.getsockname()[1]
            result = self.run_script({'ISOLATED_ENGINE_PORT': str(engine_port)}, avoid=(engine_port,))
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn('engine', result.stderr)
        self.assertIn(str(engine_port), result.stderr)
        # Refused before anything was written: no test home, no launch.
        self.assertFalse((self.dir / 'home').exists())

    def test_reusing_a_home_needs_one(self):
        self.dir.mkdir()
        (self.dir / 'stray.txt').write_text('x')
        result = self.run_script({'ISOLATED_ENGINE_PORT': str(free_port()), 'ISOLATED_REUSE_HOME': '1'})
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn('no test home to reuse', result.stderr)


if __name__ == '__main__':
    unittest.main()
