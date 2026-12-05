"""The sidebar's pages (packaging/WorkspacePages.swift): Artefatti, Capacità and Routine take the chat's
place one at a time. Live on final6 (2026-10-30) Capacità lit its row but opened under an Artefatti page
still on screen. WorkspacePagesCheck.swift attaches the real pages as the window does, presses the real
sidebar rows in several orders and asks the window which page is on top in the middle of the chat; it
first checks that final6's wiring reproduces the bug. No app launch, no model, no network needed."""
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGING = ROOT / 'packaging'


@unittest.skipUnless(shutil.which('swiftc'), 'swiftc not installed')
class WorkspacePages(unittest.TestCase):
    def test_each_row_shows_its_page_on_top_and_a_chat_brings_the_chat_back(self):
        sources = [str(PACKAGING / name) for name in
                   ('WindowChrome.swift', 'Palette.swift', 'ArcActivity.swift', 'SidebarControls.swift', 'Workspace.swift',
                    'Downloads.swift', 'CapabilitiesPage.swift', 'SettingsControls.swift', 'Avatars.swift', 'CloudModels.swift', 'WorkspaceViews.swift', 'ArtifactsPage.swift',
                    'RoutinesView.swift', 'AgentsPanel.swift', 'WorkspaceLocal.swift', 'MemoryPage.swift', 'TerminalPage.swift',
                    'WorkspacePages.swift', 'L10n.swift', 'WorkspacePagesCheck.swift')]
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'pages-check'
            built = subprocess.run(['swiftc', '-parse-as-library', '-target', 'arm64-apple-macosx13.0', '-o', str(binary),
                                    *sources, '-framework', 'Cocoa', '-framework', 'WebKit'],
                                   capture_output=True, text=True, timeout=600)
            self.assertEqual(built.returncode, 0, built.stderr[-4000:])
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'PASS')


class Wiring(unittest.TestCase):
    def test_the_window_and_the_build_use_it(self):
        sources = re.findall(r'^\s+(packaging/\w+\.swift) \\$', (ROOT / 'scripts/build-mac-app.sh').read_text(), re.M)
        self.assertIn('packaging/WorkspacePages.swift', sources)
        self.assertNotIn('packaging/WorkspacePagesCheck.swift', sources)  # its own @main
        window = (PACKAGING / 'EarendelWindow.swift').read_text()
        self.assertIn('pages.connect(sidebar, show: [', window)
        # Every page the sidebar opens hides the others, Attività di Arc included: live on b17
        # (2026-12-04) Memoria, Connettori and Capacità opened under an Attività di Arc still on screen.
        for page in ('artifacts', 'capabilities', 'routines', 'memory', 'terminal', 'connectors'):
            self.assertIn(f'pages.register(.{page})', window)
        self.assertNotIn('agents:', window[window.index('pages.connect(sidebar, show: ['):])
        # No page is shown from anywhere else: every row goes through connect.
        self.assertNotRegex(window, r'sidebar\.on(Artifacts|Capabilities|Routines|Agents) = ')
        self.assertRegex(window, r'private func navigate\(to path: String\) \{\n(?:[ \t]+[^\n]*\n)*?[ \t]+pages\.reveal\(nil\)\n')


if __name__ == '__main__':
    unittest.main()
