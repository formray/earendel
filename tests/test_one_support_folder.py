"""One support folder for every part of the app (coordinator, 2026-12-05): setup writes where the shell
and the host do. `scripts/mac-setup.sh` names the home's `Library/Application Support/Earendel` only as
the fallback of `EARENDEL_SUPPORT_DIR` or `EARENDEL_ROOT`, so a test app given its own folder never
writes the person's real one (the 0.5.0-rc.1 wrote `chat-mode`, Open WebUI and the host's log there).
The shell gives setup and the host that folder and its port (shell/core/src/host.rs, platform/macos.rs);
a built app is checked end to end by shell/dev-checks/isolated-launch.sh. Nothing runs here."""
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SETUP = ROOT / 'scripts' / 'mac-setup.sh'
HOME_SUPPORT = '${HOME}/Library/Application Support/Earendel'
# The one comparison that asks whether ROOT is the default folder: it chooses, it does not write.
COMPARISON = '[ "$ROOT" != "${HOME}/Library/Application Support/Earendel" ]'


class OneSupportFolder(unittest.TestCase):
    def test_setup_names_the_home_folder_only_as_a_fallback(self):
        loose = []
        for number, line in enumerate(SETUP.read_text().splitlines(), 1):
            if HOME_SUPPORT not in line or line.lstrip().startswith('#') or COMPARISON in line:
                continue
            if not re.search(r'\$\{EARENDEL_(SUPPORT_DIR|ROOT):-\$\{HOME\}/Library/Application Support/Earendel\}', line):
                loose.append(f'{number}: {line.strip()}')
        self.assertEqual(loose, [], 'paths that ignore EARENDEL_SUPPORT_DIR')

    def test_the_fallback_resolves_to_the_given_folder(self):
        # The same expansion the script uses, run by bash: the given folder wins, else the home's.
        line = next(l for l in SETUP.read_text().splitlines() if l.startswith('SUPPORT='))
        with tempfile.TemporaryDirectory() as given:
            run = lambda env: subprocess.run(['bash', '-c', f'{line}; printf %s "$SUPPORT"'], env=env,
                                             capture_output=True, text=True, timeout=10).stdout
            self.assertEqual(run({'HOME': '/H', 'EARENDEL_SUPPORT_DIR': given, 'PATH': '/usr/bin:/bin'}), given)
            self.assertEqual(run({'HOME': '/H', 'PATH': '/usr/bin:/bin'}), '/H/Library/Application Support/Earendel')


if __name__ == '__main__':
    unittest.main()
