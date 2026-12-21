"""Native app side of dictation and voice conversation: the chat page gets the microphone and no
other origin does (packaging/ChatPolicyCheck.swift), macOS is told why, and the hardened runtime
carries the audio-input entitlement, without which the WebView's microphone stays silent."""
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
PACKAGING = ROOT / 'packaging'


class VoiceNativeTests(unittest.TestCase):
    def test_shell_resource_reuse_updates_speech_with_the_host(self):
        script = (ROOT / 'shell/build-app.sh').read_text()
        start = script.index('if [ -n "${EARENDEL_HOST_BIN_DIR:-}" ]')
        stage = script[start:script.index('\nfi\n', start)+4]
        with tempfile.TemporaryDirectory() as directory:
            app = Path(directory) / 'Test App.app'
            host = Path(directory) / 'new host'
            host.mkdir()
            tts = app / 'Contents/Resources/voice/bin/earendel-tts'
            tts.parent.mkdir(parents=True)
            tts.write_text('old')
            for name in ('host', 'migrate', 'engine', 'setup', 'documents'):
                (host / ('earendel-' + name)).write_text('new')
            command = 'set -eu\nAPP="$1"; EARENDEL_HOST_BIN_DIR="$2"; IDENTITY=test\ncodesign(){ echo "${!#}"; }\n' + stage
            def signed():
                return subprocess.check_output(['bash', '-c', command, 'stage', str(app), str(host)], text=True).splitlines()
            self.assertNotIn(str(tts), signed())
            self.assertEqual(tts.read_text(), 'old')
            (host / 'earendel-tts').write_text('new')
            self.assertIn(str(tts), signed())
            self.assertEqual(tts.read_text(), 'new')
            self.assertTrue(tts.stat().st_mode & 0o111)

    def test_microphone_policy_checks_pass(self):
        swiftc = shutil.which('swiftc')
        if not swiftc:
            self.skipTest('swiftc missing')
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'chat-policy-check'
            built = subprocess.run(
                [swiftc, '-parse-as-library', str(PACKAGING / 'ChatPolicy.swift'),
                 str(PACKAGING / 'L10n.swift'), str(PACKAGING / 'ChatPolicyCheck.swift'), '-o', str(binary)],
                capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=30)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'ok')

    def test_native_dictation_checks_pass(self):
        swiftc = shutil.which('swiftc')
        if not swiftc:
            self.skipTest('swiftc missing')
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'dictation-check'
            built = subprocess.run(
                [swiftc, '-parse-as-library', str(PACKAGING / 'Dictation.swift'),
                 str(PACKAGING / 'EngineAddress.swift'), str(PACKAGING / 'L10n.swift'), str(PACKAGING / 'DictationCheck.swift'), '-o', str(binary)],
                capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=30)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'ok')
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('packaging/Dictation.swift', build)
        self.assertNotIn('packaging/DictationCheck.swift', build)  # its own @main

    def test_quick_entry_gets_the_microphone(self):
        swiftc = shutil.which('swiftc')
        if not swiftc:
            self.skipTest('swiftc missing')
        names = ('QuickEntry.swift', 'AppShortcuts.swift', 'ArcSettings.swift', 'Dictation.swift', 'QuickEntryDictation.swift', 'EngineAddress.swift', 'L10n.swift', 'QuickEntryDictationCheck.swift')
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'quick-entry-dictation-check'
            built = subprocess.run(
                [swiftc, '-parse-as-library', '-target', 'arm64-apple-macosx13.0', *[str(PACKAGING / n) for n in names], '-o', str(binary)],
                capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=30)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'ok')
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('packaging/QuickEntryDictation.swift', build)
        self.assertNotIn('packaging/QuickEntryDictationCheck.swift', build)
        self.assertIn('QuickEntryDictation.attach(to: quickEntry)', (PACKAGING / 'EarendelWindow.swift').read_text())

    def test_the_voice_call_writes_its_numbers_to_a_log(self):
        swiftc = shutil.which('swiftc')
        if not swiftc:
            self.skipTest('swiftc missing')
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'voice-log-check'
            built = subprocess.run(
                [swiftc, '-parse-as-library', str(PACKAGING / 'VoiceLog.swift'), str(PACKAGING / 'VoiceLogCheck.swift'),
                 '-framework', 'WebKit', '-o', str(binary)],
                capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'ok')
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('packaging/VoiceLog.swift', build)
        self.assertNotIn('packaging/VoiceLogCheck.swift', build)
        swift = (PACKAGING / 'EarendelWindow.swift').read_text()
        self.assertIn('configuration.userContentController.add(VoiceLog(), name: VoiceLog.name)', swift)
        self.assertIn('messageHandlers.earendelVoice', (PACKAGING / 'loader.js').read_text())

    def test_the_voice_preview_reads_a_sample_through_the_engine(self):
        swiftc = shutil.which('swiftc')
        if not swiftc:
            self.skipTest('swiftc missing')
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'voice-preview-check'
            built = subprocess.run(
                [swiftc, '-parse-as-library', *[str(PACKAGING / n) for n in ('VoicePreview.swift', 'ArcSettings.swift', 'EngineAddress.swift', 'L10n.swift', 'VoicePreviewCheck.swift')],
                 '-o', str(binary)],
                capture_output=True, text=True, timeout=300)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), 'ok')
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('packaging/VoicePreview.swift', build)
        self.assertNotIn('packaging/VoicePreviewCheck.swift', build)
        page = (PACKAGING / 'SettingsArcPages.swift').read_text()
        self.assertIn('voicePreview.toggle(voice:', page)
        self.assertIn('voicePreview.play(voice:', page)

    def test_the_app_asks_for_the_microphone_and_is_signed_to_use_it(self):
        info = plistlib.loads((PACKAGING / 'Info.plist').read_bytes())
        # English is the base language since 59e3f6ca; the Italian sentence is in it.lproj.
        self.assertIn('microphone', info['NSMicrophoneUsageDescription'])
        self.assertIn('microfono', (PACKAGING / 'it.lproj/InfoPlist.strings').read_text())
        entitlements = plistlib.loads((PACKAGING / 'Earendel.entitlements').read_bytes())
        self.assertIs(entitlements.get('com.apple.security.device.audio-input'), True)
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('--entitlements packaging/Earendel.entitlements --sign "$IDENTITY" "${APP}"', build)
        swift = (PACKAGING / 'EarendelWindow.swift').read_text()
        self.assertIn('requestMediaCapturePermissionFor', swift)
        self.assertIn('chatMicrophoneDecision(', swift)

    def test_the_build_bundles_the_pinned_voice(self):
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        self.assertIn('bash scripts/bundle-voice.sh "${APP}/Contents/Resources" "$IDENTITY" "${HOST_BIN_DIR}/earendel-tts"', build)
        self.assertIn('--bin earendel-tts', build)
        self.assertNotIn('prepare_whisper_model', build)
        for path in ('voice/voice.json', 'voice/bin/whisper-server', 'voice/bin/earendel-tts', 'licenses/voice-NOTICE.txt'):
            self.assertIn(f'  {path}\n', build)
        script = (ROOT / 'scripts/bundle-voice.sh').read_text()
        # Every download is pinned by SHA-256 and the source by its tagged commit.
        joined = script.replace('\\\n', ' ')
        fetches = [line for line in joined.splitlines() if line.startswith('fetch ')]
        self.assertGreaterEqual(len(fetches), 6)
        for line in fetches:
            self.assertRegex(line, r'"[0-9a-f]{64}"\s*$', line)
        self.assertIn('d1be6fde11ac6e0407606b4e42fe72d34add8037', script)
        # The speech servers keep off the GPU, and every Mach-O is signed with the hardened runtime.
        self.assertIn('-DGGML_METAL=OFF', script)
        self.assertIn('"-ng"', script)
        # No speech, no text (whisper alone wrote "Thank you." for silence); Arc's name as a hint.
        self.assertIn('"--vad", "-vm"', script)
        self.assertIn('"--prompt", "Ciao Arc.', script)
        self.assertIn('codesign --force --timestamp --options runtime', script)


if __name__ == '__main__':
    unittest.main()
