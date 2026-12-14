"""The bundle carries the Python the chat needs and none of the frozen Python host.

2026-10-20: the app lacked developer_acceptance.py, so the first native project request died at
finish. 2026-10-30: the Python host left the bundle (Earendel is Rust), then the backup helpers and
mac-setup.sh's detached starts moved into earendel-setup; what stays is the chat side (Open WebUI
and the plug-in sources the host pins into it)."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class BundleModules(unittest.TestCase):
    PLUGIN_SOURCES = {'write_file_tool.py', 'see_image_filter.py', 'context_budget.py', 'reasoning.py',
                      'calculator.py', 'rea_intent.py', 'developer_intent.py', 'frontend_prototype.py',
                      'file_contract.py', 'earendel_bridge.py'}

    def bundled(self):
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        copied = set(re.findall(r'cp scripts/([a-z_-]+\.py) ', build))
        listed = set(re.findall(r'^\s+([a-z_-]+\.py)$', build, re.M))
        return copied, listed

    def test_only_the_chat_side_is_shipped(self):
        copied, listed = self.bundled()
        self.assertEqual(copied, self.PLUGIN_SOURCES)
        self.assertEqual(listed, self.PLUGIN_SOURCES, 'each copied file is required')

    def test_every_module_a_plugin_source_imports_is_shipped(self):
        for name in self.PLUGIN_SOURCES:
            for module in re.findall(r'^\s*(?:import|from) ([a-z_]+)', (ROOT / 'scripts' / name).read_text(), re.M):
                if (ROOT / 'scripts' / (module + '.py')).is_file() and module != 'earendel_tabular':
                    # earendel_tabular goes into the chat's site-packages (bundle-open-webui.sh).
                    self.assertIn(module + '.py', self.PLUGIN_SOURCES, f'{name} imports {module}')

    def test_nothing_in_the_app_runs_a_removed_script(self):
        copied, _ = self.bundled()
        shipped = copied | {'leggi_dati.py'}
        removed = {p.name for p in (ROOT / 'scripts').glob('*.py')} - shipped
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        swift = re.findall(r'^\s+(packaging/\S+\.swift)', build, re.M)
        self.assertIn('packaging/EarendelWindow.swift', swift)
        for path in ['scripts/mac-setup.sh', *swift]:
            text = (ROOT / path).read_text()
            for name in removed:
                # A path the shell or the app runs (comments may still name the old scripts).
                for use in (f'}}/{name}', f'"{name}"', f'appendingPathComponent("{name}")'):
                    self.assertNotIn(use, text, f'{path} names {name}')

    def test_scripts_holds_only_the_python_that_still_runs(self):
        # 2026-11-29: the frozen Python host left the repository; each file left has its reason in
        # docs/rust-migration/python-inventory.md. A new .py here needs a reason there first.
        kept = self.PLUGIN_SOURCES | {
            'earendel_tabular.py', 'earendel_media.py', 'earendel_project_reply.py', 'open_webui_serve.py',
            'patch_open_webui.py', 'bundle_bytecode.py', 'bench_shingles.py',
            'i18n_strings.py', 'provider_logo_layout.py', 'pin_unity_mcp_server.py', 'prepare_toolchains.py',
            'build-brand.py', 'build-brand-final.py', 'check-model-library.py', 'engine-residency-probe.py',
            'list-mcp-tools.py', 'measure-connector-tokens.py', 'measure-local.py', 'engine_address.py'}
        self.assertEqual(sorted(p.name for p in (ROOT / 'scripts').glob('*.py')), sorted(kept))

    def test_every_host_support_file_is_required_in_the_bundle(self):
        # Seeded helpers (leggi_dati.py, leggi_dati.js) must reach the app, or projects start without them.
        build = (ROOT / 'scripts/build-mac-app.sh').read_text()
        listed = set(re.findall(r'^\s+(developer-support/\S+)$', build, re.M))
        support = {f'developer-support/{p.name}' for p in (ROOT / 'scripts/developer-support').iterdir() if p.is_file()}
        self.assertEqual(sorted(support - listed), [])


    def test_mac_setup_calls_python_only_where_listed(self):
        # A ratchet (docs/rust-migration/python-inventory.md): the bundled interpreter on PATH, the
        # toolchain check that also reads its version, and where it is. Python is never a program
        # mac-setup.sh runs inline any more (the detached starts are earendel-setup spawn-detached).
        allowed = ('python/bin/python3', 'sys.version_info >= (3, 10)', 'PYTHON_BIN="$(command -v python3)"')
        setup = (ROOT / 'scripts/mac-setup.sh').read_text()
        calls = [line for line in setup.splitlines() if re.search(r'\bpython3\b', line) and not line.lstrip().startswith('#')]
        self.assertEqual([line for line in calls if not any(a in line for a in allowed)], [])
        self.assertEqual(len(calls), 3, calls)
        self.assertNotRegex(setup, r'python3 -[ B]*-? .*<<', 'no inline Python program')


if __name__ == '__main__':
    unittest.main()
