"""The Agenti panel (packaging/AgentsPanel.swift): Arc's job and its subagents as a live tree from
GET /earendel/agents, with Ferma per row. AgentsPanelCheck.swift parses the host's replies, lays
the tree out in a window that is never shown, checks AA contrast on the logo's colours and the
sidebar entry; set EARENDEL_AGENTS_RENDER to a directory to also get the idle, working and stopped
states, light and dark. No app launch, no model, no network."""
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGING = ROOT / 'packaging'
TARGET = ['-target', 'arm64-apple-macosx13.0']


@unittest.skipUnless(shutil.which('swiftc'), 'swiftc not installed')
class AgentsPanel(unittest.TestCase):
    def test_the_tree_the_empty_state_and_the_stop(self):
        sources = [str(PACKAGING / name) for name in
                   ('WindowChrome.swift', 'Palette.swift', 'SidebarControls.swift', 'Workspace.swift', 'Downloads.swift',
                    'Avatars.swift', 'CloudModels.swift', 'WorkspaceViews.swift', 'AgentsPanel.swift', 'L10n.swift', 'AgentsPanelCheck.swift')]
        render = os.environ.get('EARENDEL_AGENTS_RENDER')
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'agents-check'
            built = subprocess.run(['swiftc', '-parse-as-library', *TARGET, '-o', str(binary), *sources,
                                    '-framework', 'Cocoa', '-framework', 'WebKit'],
                                   capture_output=True, text=True, timeout=600)
            self.assertEqual(built.returncode, 0, built.stderr[-4000:])
            ran = subprocess.run([str(binary), *([render] if render else [])], capture_output=True, text=True, timeout=60)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'PASS')


class AgentsPanelWiring(unittest.TestCase):
    def test_the_app_builds_the_panel_and_opens_it_from_the_sidebar_and_the_stack(self):
        sources = re.findall(r'^\s+(packaging/\w+\.swift) \\$', (ROOT / 'scripts/build-mac-app.sh').read_text(), re.M)
        self.assertIn('packaging/AgentsPanel.swift', sources)
        self.assertLess(sources.index('packaging/WorkspaceViews.swift'), sources.index('packaging/AgentsPanel.swift'))
        self.assertNotIn('packaging/AgentsPanelCheck.swift', sources)  # its own @main
        window = (PACKAGING / 'EarendelWindow.swift').read_text()
        self.assertIn('url?.path == "/earendel/open-agents"', window)
        # Agenti opens Attività di Arc over the chat: every chat's work (the panel's tab is the open chat's).
        # Since 8d9dd6143 it goes through WorkspacePages like its own row, so the other pages hide it.
        self.assertIn('pages.register(.terminal) { [weak self] in self?.terminal.view }', window)
        self.assertIn('.terminal: { [weak self] in if let self, let chat = self.webView { self.terminal.show(over: chat, token: self.client.token) } }', window)
        self.assertIn('sidebar.onAgents = { open(.terminal) }', (PACKAGING / 'WorkspacePages.swift').read_text())
        loader = (PACKAGING / 'loader.js').read_text()
        self.assertIn('agents.href = "/earendel/open-agents"', loader)
        panel = (PACKAGING / 'AgentsPanel.swift').read_text()
        self.assertIn('"/earendel/agents"', panel)
        self.assertIn('/earendel/agents/\\(path)/stop', panel)


if __name__ == '__main__':
    unittest.main()
