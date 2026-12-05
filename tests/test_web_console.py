"""The console under the app's web previews (WebConsoleView and LivePreviewWindow, packaging/DeveloperWindow.swift):
the project preview and the live preview of a page Arc delivered (Artefatti → Anteprima dal vivo, served by
the host from a snapshot, host/crates/host/src/task_loop/artifacts.rs). WebConsoleCheck.swift runs a page in
a WKWebView that is never shown and reads its console. No app launch, no model, no network."""
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGING = ROOT / 'packaging'


@unittest.skipUnless(shutil.which('swiftc'), 'swiftc not installed')
class WebConsole(unittest.TestCase):
    def test_the_console_lists_every_level_errors_and_rejections(self):
        sources = [str(PACKAGING / name) for name in
                   ('WindowChrome.swift', 'Palette.swift', 'SetupModel.swift', 'SetupBackdrop.swift', 'SetupControls.swift', 'SetupView.swift',
                    'Workspace.swift', 'Downloads.swift', 'SidebarControls.swift', 'Avatars.swift', 'CloudModels.swift', 'WorkspaceViews.swift', 'DeveloperWindow.swift', 'ArcSettings.swift', 'UndoJob.swift',
                    'VerificationWindow.swift', 'EngineAddress.swift', 'L10n.swift', 'WebConsoleCheck.swift')]
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'web-console-check'
            built = subprocess.run(['swiftc', '-parse-as-library', '-target', 'arm64-apple-macosx13.0', '-o', str(binary), *sources,
                                    '-framework', 'Cocoa', '-framework', 'WebKit', '-framework', 'Metal', '-framework', 'MetalKit'],
                                   capture_output=True, text=True, timeout=600)
            self.assertEqual(built.returncode, 0, built.stderr[-4000:])
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'PASS')


class Wiring(unittest.TestCase):
    def test_the_projects_window_speaks_plainly_and_suggests_for_the_projects_kind(self):
        # final27c, 2026-11-02: the window opened with internal names (REA, JavaScript/Electron) and told
        # a Python project Arc made to change "il frontend o il backend Node".
        developer = (PACKAGING / 'DeveloperWindow.swift').read_text()
        window = developer[:developer.index('final class WebConsoleView')]
        for internal in ('REA', 'Electron', 'Modifica il frontend o il backend Node'):
            self.assertNotIn(internal, window)
        self.assertIn('kind = value["kind"] as? String ?? "other"', window)
        self.assertIn('Self.suggestion(kind: project.kind, id: project.id)', window)
        # 0.4.0: Analizza staticamente follows the host's `imported` (off on a project Arc made).
        self.assertIn('imported = value["imported"] as? Bool ?? true', window)
        self.assertIn('analyzeButton.isEnabled = available && selectedProject != nil && !previewActive && analysis.enabled', window)
        self.assertIn('analysisHelp.stringValue = analysis.help', window)
        self.assertIn('let project = selectedProject, project.imported else { return }', window)
        self.assertIn('case "python": return L("Modifica il programma Python del progetto chiamato', window)
        host = (ROOT / 'host/crates/host/src/developer_sessions.rs').read_text()
        self.assertIn('pub fn project_kind', host)
        self.assertIn('"imported"', host)

    def test_both_previews_show_the_console_and_the_live_one_is_isolated(self):
        developer = (PACKAGING / 'DeveloperWindow.swift').read_text()
        self.assertIn('console.attach(to: configuration.userContentController)', developer)
        self.assertIn('NSStackView(views: [introduction, projectRow, projectDetails, analysisRow, dataRow, dataDetails, actionRow, status, preview, previewConsole])', developer)
        live = developer[developer.index('final class LivePreviewWindow'):]
        self.assertIn('websiteDataStore = .nonPersistent()', live)
        self.assertIn('{"trigger": {"url-filter": ".*"}, "action": {"type": "block"}}', live)
        # The page loads only after the blocking rules are in.
        self.assertLess(live.index('userContentController.add(list)'), live.index('self.page.load('))
        artifacts = (PACKAGING / 'ArtifactsPage.swift').read_text()
        self.assertIn('"Anteprima dal vivo, con la console"', artifacts)
        window = (PACKAGING / 'EarendelWindow.swift').read_text()
        self.assertIn('artifactsPage?.onLive = { [weak self] row in self?.openLivePreview(row) }', window)
        self.assertIn('"/earendel/artifacts/\\(row.id)/live"', window)
        self.assertIn('"/earendel/artifacts/live/stop"', window)
        # The address must be a private port of this Mac, never the chat's own.
        self.assertRegex(window, r'url\.host == "127\.0\.0\.1", url\.port != nil, url\.port != 47321')
        sources = re.findall(r'^\s+(packaging/\w+\.swift) \\$', (ROOT / 'scripts/build-mac-app.sh').read_text(), re.M)
        self.assertNotIn('packaging/WebConsoleCheck.swift', sources)  # its own @main


if __name__ == '__main__':
    unittest.main()
