"""mac-setup.sh starts the task module: Resources/earendel-host, the only host since 2026-10-30.

`ensure_task_loop` asks `earendel-host revision` for the revision a fresh start would report,
keeps a listener that reports it, replaces only an Earendel listener (an older release's
task_loop.py included) and starts nothing without the binary. EARENDEL_HOST=python no longer
selects anything. The detached start is `earendel-setup mac-setup spawn-detached` (was the
RUSTLAUNCH python3 heredoc); here a fake earendel-setup records the call and starts the program
the same way, and mac_setup.rs tests the real one. The functions run unchanged, extracted from the script, against fake hosts on a
free port (EARENDEL_TEST_TASK_LOOP_PORT) with a scratch HOME: the live 47321, Docker and Ollama are
never touched.
"""
import http.server
import threading
import hashlib
import json
import os
import platform
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SETUP = (ROOT / 'scripts/mac-setup.sh').read_text()
sys.path.insert(0, str(ROOT / 'scripts'))
import engine_address  # noqa: E402

# The task module, the chat and the engine's live ports (the default and the one it recorded).
LIVE_PORTS = (47321, 47322, *engine_address.live_ports())

FAKE = '''#!{python} -B
"""A fake task module: answers /earendel/task-loop with the revision the test wrote."""
import http.server, json, os, pathlib, sys, time
here = pathlib.Path(sys.argv[0]).resolve().parent
kind = 'rust' if pathlib.Path(sys.argv[0]).name == 'earendel-host' else 'python'
if sys.argv[1:] == ['revision']:
    assert pathlib.Path(os.environ['EARENDEL_SCRIPTS_DIR']).resolve() == here
    print((here / 'fake-revision').read_text().strip())
    raise SystemExit(0)
port = int(os.environ['EARENDEL_TEST_TASK_LOOP_PORT'])
assert port not in {live}
if (here / 'die-on-start').exists():  # a host that cannot start
    raise SystemExit(3)
if (here / 'slow-exit').exists():  # a host that keeps answering for 2 s after TERM, as one closing its chat
    import signal, threading
    signal.signal(signal.SIGTERM, lambda *_: threading.Timer(2.0, os._exit, (0,)).start())
revision = (here / 'fake-revision').read_text().strip()
keys = ('EARENDEL_CHAT_UPSTREAM', 'EARENDEL_SCRIPTS_DIR', 'EARENDEL_PYTHON', 'EARENDEL_PYTHON_VERSION',
        'EARENDEL_HOST_FOLLOW', 'EARENDEL_OPENWEBUI_DIR', 'EARENDEL_OPENWEBUI_DATA', 'EARENDEL_OPENWEBUI_ENV_FILE')
record = {{'kind': kind, 'pid': os.getpid(), 'env': {{k: os.environ.get(k) for k in keys}}}}
with open(pathlib.Path.home() / 'starts.jsonl', 'a') as f:
    f.write(json.dumps(record) + '\\n')

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = json.dumps({{'revision': revision, 'upstream': False, 'host': kind}}).encode()
        self.send_response(200 if self.path == '/earendel/task-loop' else 404)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass

for _ in range(50):
    try:
        server = http.server.HTTPServer(('127.0.0.1', port), Handler)
        break
    except OSError:
        time.sleep(0.2)
server.serve_forever()
'''

FAKE_SETUP = '''#!{python} -B
"""A fake earendel-setup: records its arguments, then `mac-setup spawn-detached LOG PIDFILE|- PROGRAM
[ARGS]` starts PROGRAM as the real one does (own session, caller's environment, log appended)."""
import json, pathlib, subprocess, sys
with open(pathlib.Path.home() / 'setup-calls.jsonl', 'a') as f:
    f.write(json.dumps(sys.argv[1:]) + '\\n')
if sys.argv[1:3] != ['mac-setup', 'spawn-detached'] or len(sys.argv) < 6:
    raise SystemExit('unexpected earendel-setup call')
log, pid_file, argv = sys.argv[3], sys.argv[4], sys.argv[5:]
with open(log, 'ab') as out:
    child = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
if pid_file != '-':
    pathlib.Path(pid_file).write_text(f'{{child.pid}}\\n')
'''


def function(name):
    match = re.search(r'^' + name + r'\(\) \{\n.*?^\}\n', SETUP, re.M | re.S)
    if not match:
        raise AssertionError(f'{name}() not found in mac-setup.sh')
    return match.group(0)


def line(prefix):
    match = re.search(r'^' + prefix + r'=.*$', SETUP, re.M)
    if not match:
        raise AssertionError(f'{prefix}= not found in mac-setup.sh')
    return match.group(0)


def free_port():
    while True:
        with socket.socket() as s:
            s.bind(('127.0.0.1', 0))
            port = s.getsockname()[1]
        if port not in LIVE_PORTS:
            return port


class HostSelection(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix='host-selection-'))
        self.home = self.tmp / 'home'
        self.home.mkdir()
        self.scripts = self.tmp / 'Resources'
        self.scripts.mkdir()
        # The app's own chat (Resources/open-webui): the only chat there is (Docker left 2026-11-29).
        (self.scripts / 'open-webui').mkdir()
        (self.scripts / 'open-webui' / 'serve.py').write_text('# launcher\n')
        self.port = free_port()
        # A docker that records every call: choosing the chat mode must never run it.
        self.fake_bin = self.tmp / 'bin'
        self.fake_bin.mkdir()
        (self.fake_bin / 'docker').write_text(f'#!/bin/sh\necho "$@" >> {self.tmp}/docker-calls\n'
                                              'echo 0123456789ab\n')
        (self.fake_bin / 'docker').chmod(0o755)
        fake = FAKE.format(python=sys.executable, live=LIVE_PORTS)
        for name in ('task_loop.py', 'earendel-host'):
            (self.scripts / name).write_text(fake)
            (self.scripts / name).chmod(0o755)
        (self.scripts / 'earendel-setup').write_text(FAKE_SETUP.format(python=sys.executable))
        (self.scripts / 'earendel-setup').chmod(0o755)
        self.sources_changed()
        # PYTHON_VERSION comes from the toolchain check at the top (ToolchainCheck tests it).
        harness = ['set -euo pipefail', f'SCRIPT_DIR={self.scripts}', f'ROOT={self.tmp}/root',
                   f'PYTHON_VERSION={platform.python_version()}', line('PYTHON_BIN'),
                   line('TASK_PORT'), line('CHAT_URL'), line('CHAT_BUNDLE'), line('SUPPORT'), line('HOST_BIN'), line('SETUP_BIN')]
        for name in ('note', 'failure', 'again', 'module_is_up', 'task_host', 'chat_mode', 'engine_port', 'task_listener_is_ours', 'ensure_task_loop'):
            harness.append(function(name))
        # Any helper chat_mode may call (an earlier version probed Docker here).
        for name in re.findall(r'^([a-z_]+)\(\) \{', SETUP, re.M):
            if name in function('chat_mode') and name not in ('chat_mode', 'failure', 'task_host'):
                harness.insert(-1, function(name))
        harness.append('CHAT_MODE="$(chat_mode)"')
        harness.append('ensure_task_loop')
        self.harness = self.tmp / 'harness.sh'
        self.harness.write_text('\n'.join(harness) + '\n')

    def tearDown(self):
        # Stop only the fakes this test started (their command line names this scratch folder).
        for record in self.starts():
            args = subprocess.run(['ps', '-p', str(record['pid']), '-o', 'args='],
                                  capture_output=True, text=True).stdout
            if str(self.scripts) in args:
                os.kill(record['pid'], signal.SIGTERM)
        shutil.rmtree(self.tmp, ignore_errors=True)

    def sources_changed(self):
        """A new host or new plug-in sources: `earendel-host revision` and a host started now say so."""
        (self.scripts / 'fake-revision').write_text(hashlib.sha256(str(time.time_ns()).encode()).hexdigest())

    def run_setup(self, host=None, code=0, chat=None, extra=None):
        self.assertNotIn(self.port, LIVE_PORTS)
        env = {'PATH': f'{self.fake_bin}:{Path(sys.executable).parent}:/usr/bin:/bin:/usr/sbin:/sbin',
               'HOME': str(self.home), 'EARENDEL_TEST_TASK_LOOP_PORT': str(self.port), **(extra or {})}
        if host is not None:
            env['EARENDEL_HOST'] = host
        if chat is not None:
            env['EARENDEL_CHAT'] = chat
        result = subprocess.run(['/bin/bash', str(self.harness)], env=env, capture_output=True,
                                text=True, timeout=60)
        self.assertEqual(result.returncode, code, result.stderr)
        self.assertFalse((self.tmp / 'docker-calls').exists(), 'the chat mode is chosen without running docker')
        return result

    def setup_calls(self):
        path = self.home / 'setup-calls.jsonl'
        return [json.loads(row) for row in path.read_text().splitlines()] if path.is_file() else []

    def starts(self):
        path = self.home / 'starts.jsonl'
        if not path.is_file():
            return []
        return [json.loads(row) for row in path.read_text().splitlines()]

    def listener(self):
        out = subprocess.run(['lsof', '-nP', '-t', f'-iTCP:{self.port}', '-sTCP:LISTEN'],
                             capture_output=True, text=True).stdout.split()
        return int(out[0]) if out else None

    def wait_listener(self, pid):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and self.listener() != pid:
            time.sleep(0.05)
        self.assertEqual(self.listener(), pid)

    def test_the_rust_host_starts_and_is_kept_while_its_revision_matches(self):
        self.run_setup()
        [rust] = self.starts()
        self.assertEqual(rust['kind'], 'rust')
        self.wait_listener(rust['pid'])
        support = self.home / 'Library/Application Support/Earendel'
        self.assertEqual((support / 'task-loop.pid').read_text(), f"{rust['pid']}\n")
        self.assertTrue((support / 'task-loop.log').is_file())
        self.assertEqual(rust['env']['EARENDEL_CHAT_UPSTREAM'], 'http://127.0.0.1:47322')
        self.assertEqual(rust['env']['EARENDEL_SCRIPTS_DIR'], str(self.scripts))
        self.assertEqual(rust['env']['EARENDEL_HOST_FOLLOW'], 'Earendel')
        # The interpreter on PATH (the bundled one in the app) and its version, for Arc's programs.
        self.assertEqual(Path(rust['env']['EARENDEL_PYTHON']).resolve(), Path(shutil.which('python3', path=f'{Path(sys.executable).parent}')).resolve())
        self.assertEqual(rust['env']['EARENDEL_PYTHON_VERSION'], platform.python_version())
        self.assertEqual(self.setup_calls(), [['mac-setup', 'spawn-detached', str(support / 'task-loop.log'),
                                               str(support / 'task-loop.pid'), str(self.scripts / 'earendel-host')]])

        self.run_setup()  # same revision: kept
        self.assertEqual(len(self.starts()), 1)
        self.assertEqual(self.listener(), rust['pid'])

        self.sources_changed()  # a new host or new plug-in sources: restarted
        self.run_setup()
        again = self.starts()[-1]
        self.assertEqual(again['kind'], 'rust')
        self.assertNotEqual(again['pid'], rust['pid'])
        self.wait_listener(again['pid'])

    def test_a_host_whose_chat_was_given_another_engine_address_is_replaced(self):
        # The chat the host runs got the engine's address at its start (chat_server.rs): when the
        # engine moved (Ollama opened or quit since), the same revision is not enough to keep it.
        self.run_setup()
        [first] = self.starts()
        self.wait_listener(first['pid'])
        support = self.home / 'Library/Application Support/Earendel'
        self.assertEqual((support / 'task-loop.engine-port').read_text(), '11434\n')
        self.run_setup()  # same engine: kept
        self.assertEqual(len(self.starts()), 1)
        (support / 'engine-port').write_text('11435\n')
        self.run_setup()
        again = self.starts()[-1]
        self.assertNotEqual(again['pid'], first['pid'])
        self.wait_listener(again['pid'])
        self.assertEqual((support / 'task-loop.engine-port').read_text(), '11435\n')

    def test_an_older_releases_python_host_is_replaced(self):
        env = {**os.environ, 'EARENDEL_TEST_TASK_LOOP_PORT': str(self.port), 'HOME': str(self.home)}
        old = subprocess.Popen([str(self.scripts / 'task_loop.py')], env=env, stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL)
        self.addCleanup(old.kill)
        self.wait_listener(old.pid)
        self.run_setup()
        self.assertEqual(old.wait(timeout=10), -signal.SIGTERM)
        rust = self.starts()[-1]
        self.assertEqual(rust['kind'], 'rust')
        self.wait_listener(rust['pid'])

    def test_a_replaced_host_still_answering_is_waited_for(self):
        # 2026-11-29: setup took the old host's answer during its shutdown for the new host's.
        env = {**os.environ, 'EARENDEL_TEST_TASK_LOOP_PORT': str(self.port), 'HOME': str(self.home)}
        (self.scripts / 'slow-exit').write_text('')
        old = subprocess.Popen([str(self.scripts / 'earendel-host')], env=env, stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL)
        self.addCleanup(old.kill)
        self.wait_listener(old.pid)
        self.sources_changed()
        self.run_setup()
        self.assertIsNotNone(old.poll(), 'the old host is gone before setup goes on')
        new = self.starts()[-1]
        self.assertNotEqual(new['pid'], old.pid)
        self.assertEqual(self.listener(), new['pid'])

    def test_a_host_that_cannot_start_is_a_failure_naming_its_log(self):
        (self.scripts / 'die-on-start').write_text('')
        # Record retry sleeps made after the child is gone. One can race its exit.
        pauses = self.tmp / 'waited-after-exit'
        sleep_probe = f'''sleep() {{
          local pid
          pid="$(cat "$SUPPORT/task-loop.pid" 2>/dev/null || true)"
          if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
            echo waited >> "{pauses}"
            return
          fi
          command sleep "$@"
        }}
'''
        self.harness.write_text(sleep_probe + self.harness.read_text())
        result = self.run_setup(code=1)
        self.assertLessEqual(len(pauses.read_text().splitlines()) if pauses.exists() else 0, 1)
        [failed] = [row for row in result.stderr.splitlines() if row.startswith('EARENDEL_FAILURE\t')]
        self.assertEqual(failed, 'EARENDEL_FAILURE\tIl servizio locale di Earendel non è partito. Il registro è in '
                                 'Application Support/Earendel/task-loop.log. Per riprovare, avvia di nuovo Earendel.')

    def test_the_python_switch_is_gone(self):
        self.run_setup('python')
        self.assertEqual([r['kind'] for r in self.starts()], ['rust'], 'EARENDEL_HOST=python selects nothing')
        self.assertNotIn('EARENDEL_HOST:-', SETUP)
        self.assertNotIn('PYLAUNCH', SETUP)

    def test_without_the_binary_nothing_starts(self):
        (self.scripts / 'earendel-host').unlink()
        result = self.run_setup(code=1)
        self.assertIn('Manca earendel-host', result.stderr)
        self.assertEqual(self.starts(), [])

    def test_without_earendel_setup_nothing_starts(self):
        (self.scripts / 'earendel-setup').unlink()
        result = self.run_setup(code=1)
        self.assertIn('Manca earendel-setup', result.stderr)
        self.assertEqual(self.starts(), [])

    def test_when_the_shell_starts_the_host_the_setup_starts_none(self):
        # 0.6.0 (N12.31): the Tauri shell starts earendel-host itself with its key on a pipe; the
        # setup prepares the engine and the models only, and leaves a running host to the shell.
        self.run_setup(extra={'EARENDEL_SHELL_STARTS_HOST': '1'})
        self.assertEqual(self.starts(), [])
        self.assertEqual(self.setup_calls(), [])
        harness = self.tmp / 'shell.sh'
        calls = self.tmp / 'shell-calls'
        harness.write_text('\n'.join([
            'set -euo pipefail',
            f'ensure_ollama() {{ echo ensure_ollama >> {calls}; }}',
            f'prepare_models() {{ echo prepare_models >> {calls}; }}',
            'note() { :; }',
            function('shell_setup'),
            'shell_setup',
        ]) + '\n')
        subprocess.run(['/bin/bash', str(harness)], check=True, timeout=30)
        self.assertEqual(calls.read_text().split(), ['ensure_ollama', 'prepare_models'])
        # The script's own flow takes that branch before it starts or checks anything else.
        branch = SETUP.index('if [ "${EARENDEL_SHELL_STARTS_HOST:-}" = "1" ]; then\n  shell_setup\n  exit 0\nfi')
        self.assertLess(branch, SETUP.index('\nif stack_ready; then'))

    def test_the_start_is_not_a_python_heredoc_any_more(self):
        self.assertNotIn('RUSTLAUNCH', SETUP)
        self.assertNotIn('ENGINELAUNCH', SETUP)
        self.assertNotIn('python3 -', function('ensure_task_loop') + function('ensure_engine'))

    def test_a_foreign_listener_with_a_host_name_in_its_arguments_survives(self):
        with subprocess.Popen([sys.executable, '-m', 'http.server', str(self.port),
                               '--bind', '127.0.0.1', '--directory', '/tmp/task_loop.py'],
                              stderr=subprocess.DEVNULL) as listener:
            try:
                self.wait_listener(listener.pid)
                result = self.run_setup(code=1)
                self.assertIn(f'(pid {listener.pid})', result.stderr)
                self.assertIsNone(listener.poll())
            finally:
                listener.terminate()

    def test_a_listener_hidden_from_lsof_still_blocks_startup(self):
        hidden = self.fake_bin / 'lsof'
        hidden.write_text('#!/bin/sh\nexit 1\n')
        hidden.chmod(0o755)
        class Foreign(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b'An unrelated service')
            def log_message(self, *args):
                pass

        with http.server.HTTPServer(('127.0.0.1', self.port), Foreign) as server:
            worker = threading.Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                result = self.run_setup(code=1)
                self.assertIn(f'sudo lsof -nP -iTCP:{self.port} -sTCP:LISTEN', result.stderr)
                self.assertEqual(self.starts(), [])
            finally:
                server.shutdown()
                worker.join()

    def test_another_program_on_the_port_is_never_stopped(self):
        with socket.socket() as other:
            other.bind(('127.0.0.1', self.port))
            other.listen()
            result = self.run_setup(code=1)
            self.assertIn(f'liberare la porta {self.port}', result.stderr)
            self.assertEqual(self.listener(), os.getpid())
        self.assertEqual(self.starts(), [])
        # A failure the window shows, naming the program, its pid and how to try again (2026-11-29:
        # it was a plain note, so the window showed only the generic "close and double-click").
        [failed] = [row for row in result.stderr.splitlines() if row.startswith('EARENDEL_FAILURE\t')]
        holder = subprocess.run(['ps', '-p', str(os.getpid()), '-o', 'comm='], capture_output=True,
                                text=True).stdout.strip().rsplit('/', 1)[-1]
        self.assertEqual(failed, f'EARENDEL_FAILURE\tPer liberare la porta {self.port} di Earendel, '
                                 f'chiudi {holder} (pid {os.getpid()}) e '
                                 'avvia di nuovo Earendel.')


class ExternalOllama(unittest.TestCase):
    def test_using_external_ollama_preserves_its_settings(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            marker = root / 'rewrote-settings'
            (root / 'install-ollama-limits.sh').write_text('touch "$SCRIPT_DIR/rewrote-settings"')
            parts = [f'export SCRIPT_DIR="{root}"', 'OLLAMA_APP="$SCRIPT_DIR"',
                     'phase() { :; }', 'model_engine() { echo ollama; }',
                     'record_engine_port() { :; }', 'engine_url() { echo http://unused; }',
                     'curl() { return 0; }', function('ensure_ollama'), 'ensure_ollama']
            result = subprocess.run(['/bin/bash', '-eu', '-c', '\n'.join(parts)],
                                    env={'PATH': '/usr/bin:/bin', 'HOME': directory}, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertFalse(marker.exists())


class TryAgainWording(unittest.TestCase):
    """The window has a Retry button and closing it quits the app: no line says to close it and
    double-click Earendel again. Every way to try again goes through `again` (2026-11-29)."""

    def test_no_line_says_double_click_again(self):
        said = [row for row in SETUP.splitlines() if 'doppio clic' in row and not row.lstrip().startswith('#')]
        self.assertEqual(said, [])

    def test_a_step_that_breaks_says_how_to_try_again(self):
        trap = re.search(r"^trap '.*' ERR$", SETUP, re.M).group(0)
        script = '\n'.join(['set -eE', function('note'), function('again'), trap, 'false'])
        for window, said in (('1', 'premi Riprova'), ('', 'avvia di nuovo Earendel')):
            result = subprocess.run(['/bin/bash', '-c', script], env={'PATH': '/usr/bin:/bin', 'EARENDEL_WINDOW': window},
                                    capture_output=True, text=True, timeout=30)
            self.assertIn(said, result.stderr)
            self.assertNotIn('Chiudi questa finestra', result.stderr)


class NothingIsInstalled(unittest.TestCase):
    """The app never downloads or installs Docker Desktop or the Ollama app. A missing Ollama (only
    model-engine.json asks for it) ends setup with a message; nothing is downloaded, opened or run as
    administrator. Docker is not needed at all (the chat runs inside the app)."""

    def run_step(self, step, extra=()):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            calls = temp / 'calls'
            bin_dir = temp / 'bin'
            bin_dir.mkdir()
            for name in ('open', 'osascript', 'curl', 'hdiutil'):
                (bin_dir / name).write_text(f'#!/bin/sh\necho "{name} $*" >> {calls}\nexit 7\n')
                (bin_dir / name).chmod(0o755)
            (scripts / 'earendel-engine').write_text('#!/bin/sh\necho ollama\n')
            (scripts / 'earendel-engine').chmod(0o755)
            script = ['set -euo pipefail', f'SCRIPT_DIR={scripts}', f'CACHE={temp}/cache',
                      'EARENDEL_NUM_CTX=8192', 'EARENDEL_MODEL_SLOTS=1', 'OLLAMA_APP=/nonexistent/Ollama.app']
            for name in ('note', 'phase', 'failure', 'model_engine', 'engine_is_up', *extra, step):
                script.append(function(name))
            script.append(step)
            env = {'PATH': f'{bin_dir}:/usr/bin:/bin:/usr/sbin:/sbin', 'HOME': str(temp)}
            result = subprocess.run(['/bin/bash', '-c', '\n'.join(script)], env=env, capture_output=True,
                                    text=True, timeout=60)
            return result, (calls.read_text().splitlines() if calls.exists() else [])

    def test_no_ollama_means_a_message_not_an_install(self):
        result, calls = self.run_step('ensure_ollama', extra=('ensure_engine',))
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn('Earendel non installa Ollama', result.stderr)
        self.assertEqual([c for c in calls if not c.startswith('curl')], [])
        self.assertFalse([c for c in calls if 'ollama.com' in c])

    def test_the_script_has_no_installer_left(self):
        for text in ('desktop.docker.com', 'ollama.com/download', 'MacOS/install', 'with administrator privileges',
                     'install_docker', 'install_ollama'):
            self.assertNotIn(text, SETUP)


class ToolchainCheck(unittest.TestCase):
    """The check at the top of mac-setup.sh keeps the interpreter's version for the host
    (EARENDEL_PYTHON_VERSION), which the RUSTLAUNCH heredoc used to read from platform."""

    def test_the_check_records_the_interpreter_and_its_version(self):
        block = re.search(r'^if ! PYTHON_VERSION=.*?^fi\n^PYTHON_BIN=[^\n]*', SETUP, re.M | re.S)
        self.assertIsNotNone(block, 'toolchain check not found')
        script = '\n'.join(['set -euo pipefail', function('failure'), block.group(0),
                             'printf "%s\\n%s\\n" "$PYTHON_VERSION" "$PYTHON_BIN"'])
        env = {'PATH': f'{Path(sys.executable).parent}:/usr/bin:/bin'}
        result = subprocess.run(['/bin/bash', '-c', script], env=env, capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        version, binary = result.stdout.splitlines()
        python = shutil.which('python3', path=env['PATH'])
        self.assertEqual(binary, python)
        found = subprocess.run([python, '-c', 'import platform; print(platform.python_version())'],
                               capture_output=True, text=True, check=True).stdout.strip()
        self.assertEqual(version, found)


class EngineStart(unittest.TestCase):
    """ensure_engine starts earendel-engine serve through `earendel-setup mac-setup spawn-detached`
    (was the ENGINELAUNCH python3 heredoc), log in Application Support, no pid file, and the two
    follow variables in its environment. curl is a fake: the live 11434 is never asked."""

    def test_the_engine_is_started_detached_by_earendel_setup(self):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts, bin_dir = temp / 'Resources', temp / 'bin'
            scripts.mkdir()
            bin_dir.mkdir()
            (bin_dir / 'curl').write_text('#!/bin/sh\n[ -f "$HOME/engine-env" ] || exit 7\nprintf \'{"engine":"x"}\'\n')
            (scripts / 'earendel-engine').write_text('#!/bin/sh\n[ "$1" = serve ] || exit 9\n'
                                                     'echo started\n'
                                                     'echo "$EARENDEL_ENGINE_FOLLOW $EARENDEL_MODEL_SLOTS" > "$HOME/engine-env.part"\n'
                                                     'mv "$HOME/engine-env.part" "$HOME/engine-env"\n')
            (scripts / 'earendel-setup').write_text(FAKE_SETUP.format(python=sys.executable))
            for path in (bin_dir / 'curl', scripts / 'earendel-engine', scripts / 'earendel-setup'):
                path.chmod(0o755)
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', 'EARENDEL_MODEL_SLOTS=2',
                                 function('note'), function('phase'), function('failure'), function('engine_port'),
                                 function('engine_url'), function('engine_is_up'), function('ensure_engine'), 'ensure_engine'])
            env = {'PATH': f'{bin_dir}:/usr/bin:/bin', 'HOME': str(temp)}
            result = subprocess.run(['/bin/bash', '-c', script], env=env, capture_output=True, text=True, timeout=60)
            self.assertEqual(result.returncode, 0, result.stderr)
            support = temp / 'Library/Application Support/Earendel'
            calls = [json.loads(row) for row in (temp / 'setup-calls.jsonl').read_text().splitlines()]
            self.assertEqual(calls, [['mac-setup', 'spawn-detached', str(support / 'engine.log'), '-',
                                      str(scripts / 'earendel-engine'), 'serve']])
            self.assertEqual((temp / 'engine-env').read_text(), 'Earendel 2\n')
            self.assertEqual((support / 'engine.log').read_text(), 'started\n')


class StaleHelpers(unittest.TestCase):
    """Live 2026-11-30: after quitting dist-alpha-f711d93c its `earendel-host resident hold` lived for hours
    beside the next build. A start ends Earendel's own helpers left by another bundle whose app no longer
    runs, and nothing else: its own bundle's, a running build's, a program outside a bundle. The processes
    are copies of /bin/sleep in a scratch folder; the scan sees only them (earendel_processes replaced)."""

    def test_only_helpers_of_a_bundle_whose_app_is_gone_are_ended(self):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp).resolve()
            def program(path):
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy('/bin/sleep', path)
                return subprocess.Popen([str(path), '120'])
            own = temp / 'Own.app/Contents/Resources'
            started = {
                'stale host': program(temp / 'Old.app/Contents/Resources/earendel-host'),
                'stale engine': program(temp / 'Old.app/Contents/Resources/earendel-engine'),
                'own engine': program(own / 'earendel-engine'),
                'running build app': program(temp / 'Live.app/Contents/MacOS/Earendel'),
                'running build host': program(temp / 'Live.app/Contents/Resources/earendel-host'),
                'outside a bundle': program(temp / 'loose/Contents/Resources/earendel-host'),
            }
            # The stale engine's own child (its llama-server guard, the same executable): its parent ends it.
            guard_parent = temp / 'Older.app/Contents/Resources/earendel-engine'
            guard_parent.parent.mkdir(parents=True)
            shutil.copy('/bin/bash', guard_parent)
            started['stale engine with a guard'] = subprocess.Popen(
                [str(guard_parent), '-c', f'"{guard_parent}" -c "sleep 120; :" & echo $! > "{temp}/guard"; wait'])
            try:
                time.sleep(0.5)
                guard = int((temp / 'guard').read_text())
                pids = ','.join([str(p.pid) for p in started.values()] + [str(guard)])
                script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={own}',
                                    function('bundle_app_running'), function('retire_stale_helpers'),
                                    f'earendel_processes() {{ /bin/ps -ww -o pid=,ppid=,comm= -p {pids}; }}',
                                    'retire_stale_helpers'])
                result = subprocess.run(['/bin/bash', '-c', script], env={'PATH': '/usr/bin:/bin'},
                                        capture_output=True, text=True, timeout=60)
                self.assertEqual(result.returncode, 0, result.stderr)
                ended = {name for name, p in started.items() if p.poll() is not None}
                self.assertEqual(ended, {'stale host', 'stale engine', 'stale engine with a guard'})
                os.kill(guard, 0)  # not signalled: still there (its parent would have ended it)
            finally:
                try:
                    os.kill(int((temp / 'guard').read_text()), signal.SIGKILL)
                except (OSError, ValueError):
                    pass
                for p in started.values():
                    if p.poll() is None:
                        p.kill()
                    p.wait()


class ModelPortTaken(unittest.TestCase):
    """The embedded engine's address is one setting (host/crates/address): when another program
    (Ollama) holds 11434 the engine binds the next free port and records it, and the setup waits for
    the engine at the recorded port instead of stopping. Until 2026-11-29 the setup refused to start
    with Ollama open («Ollama è aperto e usa la porta 11434…»): that refusal was the defect.
    curl, lsof and ps are fakes: the live 11434 is never asked."""

    def ensure_engine(self, binds, stale=None, window=True):
        """`binds`: the port the fake engine records (None: it never answers). curl answers as Ollama
        on 11434, as the engine on the recorded port once written, and fails elsewhere."""
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts, bin_dir = temp / 'Resources', temp / 'bin'
            scripts.mkdir()
            bin_dir.mkdir()
            support = temp / 'Library/Application Support/Earendel'
            support.mkdir(parents=True)
            if stale:
                (support / 'engine-port').write_text(f'{stale}\n')
            (bin_dir / 'curl').write_text(
                '#!/bin/sh\nfor a; do url="$a"; done\n'
                'case "$url" in *:11434/*) printf \'{"version":"0.12.6"}\'; exit 0 ;; esac\n'
                f'[ -f "{support}/engine-up" ] || exit 7\n'
                f'case "$url" in *:{binds}/*) printf \'{{"version":"0.0.0","engine":"llama.cpp"}}\'; exit 0 ;; esac\n'
                'exit 7\n')
            (bin_dir / 'lsof').write_text('#!/bin/sh\necho 4242\n')
            (bin_dir / 'ps').write_text('#!/bin/sh\necho /Applications/Ollama.app/Contents/Resources/ollama\n')
            (bin_dir / 'sleep').write_text('#!/bin/sh\nexec /bin/sleep 0.1\n')
            engine = '#!/bin/sh\n[ "$1" = serve ] || exit 9\n'
            if binds:
                engine += f'printf "{binds}\\n" > "{support}/engine-port"\ntouch "{support}/engine-up"\n'
            (scripts / 'earendel-engine').write_text(engine)
            (scripts / 'earendel-setup').write_text(FAKE_SETUP.format(python=sys.executable))
            for path in (*bin_dir.iterdir(), scripts / 'earendel-engine', scripts / 'earendel-setup'):
                path.chmod(0o755)
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', 'EARENDEL_MODEL_SLOTS=2',
                                 function('note'), function('phase'), function('failure'), function('again'),
                                 function('engine_port'), function('engine_url'),
                                 function('engine_is_up'), function('ensure_engine'), 'ensure_engine', 'engine_url'])
            env = {'PATH': f'{bin_dir}:/usr/bin:/bin', 'HOME': str(temp)}
            if window:
                env['EARENDEL_WINDOW'] = '1'
            result = subprocess.run(['/bin/bash', '-c', script], env=env, capture_output=True, text=True, timeout=60)
            failures = [row.split('\t', 1)[1] for row in result.stderr.splitlines() if row.startswith('EARENDEL_FAILURE\t')]
            return result.returncode, failures, (temp / 'setup-calls.jsonl').exists(), result.stdout.strip()

    def test_ollama_on_the_default_port_does_not_stop_the_setup(self):
        code, failures, started, url = self.ensure_engine(11435)
        self.assertEqual((code, failures), (0, []))
        self.assertTrue(started)
        self.assertEqual(url, 'http://127.0.0.1:11435')

    def test_a_port_recorded_by_an_earlier_engine_is_read_again_after_the_start(self):
        # The record still names 11434 (an earlier start, before Ollama was opened): Ollama answers
        # there, but not as the engine, so the engine is started and found at its new port.
        code, failures, started, url = self.ensure_engine(11436, stale=11434)
        self.assertEqual((code, failures), (0, []))
        self.assertTrue(started)
        self.assertEqual(url, 'http://127.0.0.1:11436')

    def test_an_engine_that_never_answers_is_named_with_its_log(self):
        code, failures, started, _ = self.ensure_engine(None)
        self.assertEqual(code, 1)
        self.assertEqual(failures, ['Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log.'])
        self.assertTrue(started)


class ChatPortTaken(unittest.TestCase):
    """When another program holds the chat port the host answers 503 with X-Earendel-Chat:
    port-taken and the reason (chat_server.rs owner); setup shows it at once instead of waiting."""

    def test_setup_stops_with_the_hosts_message(self):
        import http.server
        import threading

        class Taken(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                body = 'La porta 47322 della chat è occupata da com.docker.backend (pid 1).'.encode()
                self.send_response(503)
                self.send_header('X-Earendel-Chat', 'port-taken')
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        server = http.server.HTTPServer(('127.0.0.1', 0), Taken)
        self.assertNotIn(server.server_address[1], LIVE_PORTS)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        script = '\n'.join(['set -euo pipefail', f'CHAT_URL=http://127.0.0.1:{server.server_address[1]}',
                             function('note'), function('failure'), function('chat_is_up'),
                             function('wait_for_chat'), 'sleep() { exit 86; }', 'wait_for_chat'])
        result = subprocess.run(['/bin/bash', '-c', script], env={'PATH': '/usr/bin:/bin'},
                                capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn('occupata da com.docker.backend', result.stderr)


if __name__ == '__main__':
    unittest.main()


class ChatWithoutDocker(HostSelection):
    """With Resources/open-webui the Rust host runs the chat itself (chat_server.rs); no Docker."""

    def chat_env(self, record):
        return {k: record['env'][k] for k in
                ('EARENDEL_OPENWEBUI_DIR', 'EARENDEL_OPENWEBUI_DATA', 'EARENDEL_OPENWEBUI_ENV_FILE')}

    def test_the_bundle_makes_the_host_run_the_chat(self):
        self.run_setup()
        record = self.starts()[-1]
        support = self.home / 'Library/Application Support/Earendel'
        self.assertEqual(record['kind'], 'rust')
        self.assertEqual(self.chat_env(record), {
            'EARENDEL_OPENWEBUI_DIR': str(self.scripts / 'open-webui'),
            'EARENDEL_OPENWEBUI_DATA': str(support / 'open-webui'),
            'EARENDEL_OPENWEBUI_ENV_FILE': f'{self.tmp}/root/.env'})
        self.assertEqual((support / 'chat-mode').read_text(), 'native\n')

    def test_a_host_an_older_release_started_for_the_docker_chat_is_replaced(self):
        self.run_setup()
        self.assertEqual(len(self.starts()), 1)
        self.run_setup()
        self.assertEqual(len(self.starts()), 1, 'same sources and mode: the host is kept')
        # A host started by a release whose chat ran in Docker (chat-mode «docker»): replaced, and
        # the new one runs the chat itself.
        (self.home / 'Library/Application Support/Earendel/chat-mode').write_text('docker\n')
        self.run_setup()
        self.assertEqual(len(self.starts()), 2, 'a change of chat mode must restart the host')
        self.assertEqual(self.starts()[-1]['env']['EARENDEL_OPENWEBUI_DIR'], str(self.scripts / 'open-webui'))

    def test_an_explicit_docker_chat_is_answered_in_one_sentence_and_starts_nothing(self):
        # The Docker chat left the repository (founder decision 2026-11-29).
        result = self.run_setup(chat='docker', code=1)
        failures = [l for l in result.stderr.splitlines() if l.startswith('EARENDEL_FAILURE\t')]
        self.assertEqual(failures, ["EARENDEL_FAILURE\tLa chat ora gira dentro l'app e Docker non serve più: "
                                    "apri Earendel senza EARENDEL_CHAT=docker."])
        self.assertEqual(self.starts(), [])
        self.run_setup(chat='native')
        self.assertEqual(self.starts()[-1]['env']['EARENDEL_OPENWEBUI_DIR'], str(self.scripts / 'open-webui'))

    def test_the_app_without_its_chat_stops_instead_of_using_docker(self):
        (self.scripts / 'open-webui' / 'serve.py').unlink()
        result = self.run_setup(code=1)
        self.assertIn('pacchetto di Earendel è incompleto', result.stderr)
        self.assertEqual(self.starts(), [])

    def test_an_unknown_chat_mode_starts_nothing(self):
        result = self.run_setup(chat='cloud', code=1)
        self.assertIn('EARENDEL_CHAT', result.stderr)
        self.assertEqual(self.starts(), [])


class EngineDefault(unittest.TestCase):
    """mac-setup.sh default_model_engine: the bundled engine unless the person chose otherwise."""

    def run_default(self, engine=True, settings=False, env=None):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            if engine:
                (scripts / 'earendel-engine').write_text('#!/bin/sh\n')
                (scripts / 'earendel-engine').chmod(0o755)
            support = temp / 'home/Library/Application Support/Earendel'
            support.mkdir(parents=True)
            if settings:
                (support / 'model-engine.json').write_text(settings if isinstance(settings, str) else '{"engine": "ollama"}')
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', function('default_model_engine'),
                                 'default_model_engine', 'printf "%s" "${EARENDEL_MODEL_ENGINE:-}"'])
            run_env = {'PATH': '/usr/bin:/bin', 'HOME': str(temp / 'home'), **(env or {})}
            return subprocess.run(['/bin/bash', '-c', script], env=run_env, capture_output=True,
                                  text=True, check=True).stdout

    def test_the_bundled_engine_is_the_default(self):
        self.assertEqual(self.run_default(), 'embedded')

    def test_the_persons_choice_wins(self):
        self.assertEqual(self.run_default(settings=True), '')
        self.assertEqual(self.run_default(env={'EARENDEL_MODEL_ENGINE': 'ollama'}), 'ollama')

    def test_a_settings_file_without_an_engine_keeps_the_bundled_one(self):
        # Live 2026-11-02: «Torna al modello di Arc» wrote {"roles": {}}; the file's mere presence
        # dropped the default and the preparation opened the Ollama app.
        self.assertEqual(self.run_default(settings='{\n  "roles": {}\n}'), 'embedded')
        self.assertEqual(self.run_default(settings='{"engine": "embedded", "roles": {}}'), 'embedded')
        self.assertEqual(self.run_default(settings='{ "engine" : "ollama" }'), '')

    def test_without_the_engine_nothing_changes(self):
        self.assertEqual(self.run_default(engine=False), '')


class PreparationUnderTheEngine(unittest.TestCase):
    """prepare_models: the Rust preparation (earendel-setup) runs under either engine. With the
    embedded engine it downloads nothing and warms Heavy and Light; with Ollama it first retires an
    older release's Python resident monitor. prepare_models.py is not shipped (2026-10-30)."""

    def run_prepare(self, engine, step='prepare_models', show_engine=False):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            log = temp / 'calls'
            (scripts / 'earendel-engine').write_text(f'#!/bin/sh\necho {engine}\n')
            shown = ' engine=${EARENDEL_MODEL_ENGINE:-}' if show_engine else ''
            (scripts / 'earendel-setup').write_text(f'#!/bin/sh\necho "setup $*{shown}" >> {log}\n')
            (scripts / 'prepare_models.py').write_text(f'import sys\nopen({str(log)!r}, "a").write("python " + " ".join(sys.argv[1:]) + "\\n")\n')
            for name in ('earendel-engine', 'earendel-setup'):
                (scripts / name).chmod(0o755)
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', function('phase'), function('model_engine'),
                                 function(step), step])
            env = {'PATH': f'{Path(sys.executable).parent}:/usr/bin:/bin', 'HOME': str(temp)}
            subprocess.run(['/bin/bash', '-c', script], env=env, capture_output=True, text=True, check=True)
            return log.read_text().splitlines()

    def test_the_embedded_engine_uses_the_rust_preparation(self):
        self.assertEqual(self.run_prepare('embedded'), ['setup prepare-models startup'])

    def test_ollama_uses_the_rust_preparation_too(self):
        self.assertEqual(self.run_prepare('ollama'), ['setup mac-setup retire-monitors', 'setup prepare-models startup'])

    def test_heavy_from_the_menu_is_the_rust_preparation(self):
        self.assertEqual(self.run_prepare('embedded', 'install_heavy'), ['setup prepare-models heavy'])
        self.assertEqual(self.run_prepare('ollama', 'install_heavy'), ['setup prepare-models heavy'])

    def test_the_preparation_is_told_the_chosen_engine(self):
        # Live 2026-11-02: the Ollama app pulled about 6.5 GB. The preparation pulls through Ollama
        # only when told EARENDEL_MODEL_ENGINE=ollama, never because Ollama answers on the port.
        for step in ('prepare_models', 'install_heavy'):
            for engine in ('embedded', 'ollama'):
                calls = self.run_prepare(engine, step, show_engine=True)
                self.assertTrue(calls[-1].startswith('setup prepare-models '), calls)
                self.assertTrue(calls[-1].endswith(f' engine={engine}'), (step, calls))


class DockerChatDetection(unittest.TestCase):
    """2026-10-29 live test: earendel-open-webui was Up with no published port (the native chat held
    47322); setup chose docker, restarted the host without the native chat, and sign-in failed.
    Since 0.3.1 the chat mode is chosen without asking Docker at all (HostSelection asserts docker is
    never run), so a leftover container cannot change it."""

    def test_choosing_the_chat_mode_never_asks_docker(self):
        self.assertNotIn('docker_chat_running', SETUP)
        self.assertNotIn('docker ', function('chat_mode'))



class MemoryCheck(unittest.TestCase):
    """mac-setup.sh check_memory, before any download: a Mac whose memory can never hold Arc Light
    (8 GB) is told so at once, with the engine's own numbers; anything unclear lets setup go on."""

    def run_check(self, fits_output, fits_code=1, engine='embedded', binary=True, engine_up=False):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            # curl: the engine's /api/version, never the live engine of this Mac.
            fake_bin = temp / 'bin'
            fake_bin.mkdir()
            (fake_bin / 'curl').write_text('#!/bin/sh\n' + ('echo \'{"version":"0.12","engine":"llama.cpp"}\'\n' if engine_up else 'exit 7\n'))
            (fake_bin / 'curl').chmod(0o755)
            if binary:
                (scripts / 'earendel-engine').write_text(
                    '#!/bin/sh\ncase "$1" in\n'
                    f'  selected) echo {engine} ;;\n'
                    f'  fits) printf "%s\\n" "{fits_output}"; exit {fits_code} ;;\n'
                    '  *) exit 9 ;;\nesac\n')
                (scripts / 'earendel-engine').chmod(0o755)
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', function('failure'), function('note'),
                                 function('model_engine'), function('engine_port'), function('engine_url'), function('check_memory'), 'check_memory', 'echo went-on'])
            return subprocess.run(['/bin/bash', '-c', script], env={'PATH': f'{fake_bin}:/usr/bin:/bin', 'HOME': str(temp)},
                                  capture_output=True, text=True, timeout=30)

    def test_a_mac_too_small_stops_before_any_download(self):
        result = self.run_check('small 8 14')
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertNotIn('went-on', result.stdout)
        self.assertIn('EARENDEL_FAILURE\tEarendel ha bisogno di un Mac con almeno 14 GB di memoria; questo ne ha 8 GB.',
                      result.stderr)
        self.assertNotIn('Riprova', result.stderr, 'retrying cannot help on this Mac')

    def test_a_mac_that_fits_goes_on(self):
        result = self.run_check('ok', fits_code=0)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)

    def test_anything_unclear_goes_on(self):
        for output, code in (('', 2), ('usage: earendel-engine serve', 2), ('small x y', 1)):
            result = self.run_check(output, fits_code=code)
            self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), (output, result.stderr))
        self.assertEqual(self.run_check('small 8 14', engine='ollama').stdout.strip(), 'went-on')
        self.assertEqual(self.run_check('small 8 14', binary=False).stdout.strip(), 'went-on')

    def test_the_first_memory_warning_names_the_other_model_server(self):
        result = self.run_check('tight 11.0 6.4 38 LM Studio', fits_code=0)
        self.assertEqual(result.stdout.strip(), 'went-on')
        event = next(row.removeprefix('EARENDEL_SETUP ') for row in result.stderr.splitlines() if row.startswith('EARENDEL_SETUP '))
        self.assertEqual(json.loads(event)['detail'], 'LM Studio usa 38 GB di memoria: chiudi LM Studio per fare spazio ad Arc.')
        again = self.run_check('tight 11.0 6.4 38 LM Studio', fits_code=0, engine_up=True)
        self.assertIn(json.loads(event)['detail'], again.stderr)

    def test_a_mac_that_fits_with_too_little_free_now_is_warned_and_goes_on(self):
        result = self.run_check('tight 11.0 6.4', fits_code=0)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
        self.assertIn('EARENDEL_SETUP {"stage":"check","phase":"warning",', result.stderr)
        self.assertIn('Arc Light ha bisogno di 11.0 GB liberi per caricarsi; macOS ne ha liberi 6.4 adesso.', result.stderr)
        self.assertIn('Chiudi le app che non ti servono', result.stderr)
        # The engine already up (Riprova, a relaunch): Arc's own models take that memory, nothing is said.
        again = self.run_check('tight 11.0 6.4', fits_code=0, engine_up=True)
        self.assertEqual((again.returncode, again.stdout.strip()), (0, 'went-on'), again.stderr)
        self.assertNotIn('EARENDEL_SETUP', again.stderr)

    @unittest.skipUnless(platform.system() == 'Darwin' and platform.machine() == 'arm64', 'Apple Silicon setup script')
    def test_first_run_memory_probe_uses_the_selected_engine_port(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            script = root / 'mac-setup.sh'
            script.write_text(SETUP)
            tools = root / 'python' / 'bin'
            tools.mkdir(parents=True)
            (tools / 'python3').symlink_to(sys.executable)
            engine = root / 'earendel-engine'
            engine.write_text('#!/bin/sh\ncase "$1" in selected) echo embedded;; fits) echo "tight 11.0 6.4";; esac\n')
            engine.chmod(0o755)
            curl = tools / 'curl'
            curl.write_text('#!/bin/sh\nprintf "%s\\n" "$@" > "$HOME/curl-args"\nexit 7\n')
            curl.chmod(0o755)
            port = free_port()
            run = subprocess.run(['/bin/bash', str(script)], text=True, capture_output=True, timeout=45,
                                 env={'HOME': temp, 'EARENDEL_ENGINE_PORT': str(port), 'PATH': '/usr/bin:/bin'})
            self.assertNotEqual(run.returncode, 0, 'the fixture has no bundled chat')
            self.assertIn(f'http://127.0.0.1:{port}/api/version', (root / 'curl-args').read_text().splitlines())
            self.assertIn('6.4', run.stderr)

    def test_it_runs_before_the_engine_or_any_download(self):
        call = SETUP.index('\ncheck_memory\n')
        self.assertLess(SETUP.index('\ndefault_model_engine\n'), call)
        for later in ('\nensure_ollama\n', 'prepare_models\n', 'ensure_engine'):
            self.assertLess(call, SETUP.index(later), later)


class ChatMenuStep(unittest.TestCase):
    """mac-setup.sh pin_chat_models: a chat that refuses the first-run password (changed in the
    chat's settings, or a .env that no longer matches webui.db) is a warning and the chat opens; any
    other failure still stops the start, as before."""

    def run_step(self, code):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            (scripts / 'earendel-setup').write_text(f'#!/bin/sh\n[ "$1" = pin-chat-models ] || exit 9\nexit {code}\n')
            (scripts / 'earendel-setup').chmod(0o755)
            (temp / '.env').write_text('WEBUI_ADMIN_EMAIL=a@b.c\nWEBUI_ADMIN_PASSWORD=old\n')
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', f'ROOT={temp}', f'SUPPORT={temp}',
                                 'CHAT_URL=http://127.0.0.1:9', 'CHAT_MODE=native', 'email=""', 'admin=""',
                                 function('note'), function('phase'), function('failure'), function('load_login'),
                                 function('pin_chat_models'), 'pin_chat_models', 'echo went-on'])
            return subprocess.run(['/bin/bash', '-c', script], env={'PATH': '/usr/bin:/bin', 'HOME': str(temp)},
                                  capture_output=True, text=True, timeout=30)

    def test_a_refused_password_warns_and_the_chat_opens(self):
        result = self.run_step(3)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
        self.assertNotIn('EARENDEL_FAILURE', result.stderr)
        events = [json.loads(l.split(' ', 1)[1]) for l in result.stderr.splitlines() if l.startswith('EARENDEL_SETUP ')]
        self.assertEqual([(e['stage'], e['phase']) for e in events], [('chat', 'warning')])
        self.assertIn('password', events[0]['message'])

    def test_a_refused_password_is_never_written_as_the_way_in(self):
        # .env deleted while webui.db stays: write_env makes new credentials the chat refuses. The
        # note may hold the password that works, and no dialog may show the refused one.
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            bin_dir = temp / 'bin'
            bin_dir.mkdir()
            (bin_dir / 'osascript').write_text(f'#!/bin/sh\necho called >> {temp}/calls\n')
            (bin_dir / 'osascript').chmod(0o755)
            (scripts / 'earendel-setup').write_text('#!/bin/sh\nexit 3\n')
            (scripts / 'earendel-setup').chmod(0o755)
            (temp / '.env').write_text('WEBUI_ADMIN_EMAIL=a@b.c\nWEBUI_ADMIN_PASSWORD=refused\n')
            (temp / 'primo-accesso.txt').write_text('Email: a@b.c\nPassword: works\n')
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', f'ROOT={temp}', f'SUPPORT={temp}',
                                 'CHAT_URL=http://127.0.0.1:9', 'CHAT_MODE=native', 'email=""', 'admin=""',
                                 function('note'), function('phase'), function('failure'), function('load_login'),
                                 function('pin_chat_models'), function('show_login'), 'pin_chat_models', 'show_login',
                                 'echo went-on'])
            result = subprocess.run(['/bin/bash', '-c', script], env={'PATH': f'{bin_dir}:/usr/bin:/bin', 'HOME': str(temp)},
                                    capture_output=True, text=True, timeout=30)
            self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
            self.assertEqual((temp / 'primo-accesso.txt').read_text(), 'Email: a@b.c\nPassword: works\n')
            self.assertFalse((temp / 'calls').exists(), 'no dialog with the refused password')
            self.assertNotIn('refused', result.stdout + result.stderr)

    def test_done_with_the_session_made_here_goes_on_and_never_writes_the_refused_password(self):
        # pin-chat-models exit 4: the native chat refused .env's password and was configured with
        # the session made from this Mac's files. Nothing is a failure; the refused password is
        # never written as the way in; pin-chat-models is told where .env is.
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            (scripts / 'earendel-setup').write_text(f'#!/bin/sh\necho "$EARENDEL_CHAT_ENV" > {temp}/env-seen\nexit 4\n')
            (scripts / 'earendel-setup').chmod(0o755)
            (temp / '.env').write_text('WEBUI_ADMIN_EMAIL=a@b.c\nWEBUI_ADMIN_PASSWORD=refused\n')
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', f'ROOT={temp}', f'SUPPORT={temp}',
                                 'CHAT_URL=http://127.0.0.1:9', 'CHAT_MODE=native', 'email=""', 'admin=""', 'EARENDEL_WINDOW=1',
                                 function('note'), function('phase'), function('failure'), function('load_login'),
                                 function('pin_chat_models'), function('show_login'), 'pin_chat_models', 'show_login',
                                 'echo went-on'])
            result = subprocess.run(['/bin/bash', '-c', script], env={'PATH': '/usr/bin:/bin', 'HOME': str(temp)},
                                    capture_output=True, text=True, timeout=30)
            self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
            self.assertNotIn('EARENDEL_FAILURE', result.stderr)
            self.assertFalse((temp / 'primo-accesso.txt').exists(), 'the refused password is not written as the way in')
            self.assertEqual((temp / 'env-seen').read_text().strip(), str(temp / '.env'))

    def test_the_app_never_runs_on_an_empty_token_after_a_refused_sign_in(self):
        # The window's own sign-in uses the same password: refused, it takes the session made on this
        # Mac (earendel-setup session-token) once the chat accepts it; with none (the chat in Docker)
        # it takes the one the person makes on the chat's page, and every native call gets it.
        swift = (ROOT / 'packaging/EarendelWindow.swift').read_text()
        local = re.search(r'private func localSession\(\) async -> LocalSession\? \{.*?\n\}\n', swift, re.S).group(0)
        self.assertLess(local.index('signedInSession()'), local.index('runBundled("earendel-setup", ["session-token"])'))
        self.assertIn('await sessionWorks(token)', local)
        show = re.search(r'    private func showChat\(session: LocalSession\?\) \{.*?\n    \}\n', swift, re.S).group(0)
        self.assertLess(show.index('if client.token.isEmpty { startTokenRecovery() }'), show.rindex('setToken(token)'))
        self.assertLess(show.index('offerDockerChats()'), show.rindex('setToken(token)'))
        recovery = re.search(r'    private func startTokenRecovery\(\) \{.*?\n    \}\n', swift, re.S).group(0)
        self.assertIn("localStorage.getItem('token')", recovery)
        self.assertIn('recoveredToken(page: value, chat: self.client.token)', recovery)
        self.assertIn('self.setToken(token)', recovery)
        token = re.search(r'    private func setToken\(_ token: String\) \{.*?\n    \}\n', swift, re.S).group(0)
        self.assertIn('panelArc.client.token = token', token, "Arc's tab took the token once")

    def test_any_other_failure_still_stops(self):
        for code in (1, 2):
            result = self.run_step(code)
            self.assertNotEqual(result.returncode, 0)
            self.assertNotIn('went-on', result.stdout)
            self.assertIn('EARENDEL_FAILURE\tLa configurazione della chat non è completa.', result.stderr)

    def test_done_goes_on_quietly(self):
        result = self.run_step(0)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
        self.assertNotIn('EARENDEL_SETUP', result.stderr)


class DockerChatsStep(unittest.TestCase):
    """mac-setup.sh import_docker_chats: an install whose chat ran in Docker is upgraded with its
    conversations (earendel-setup docker-chats); without Docker running the window says where they
    are and how they come over; nothing here ever stops the start."""

    def run_step(self, answer, code=0, postgres=True, step='import_docker_chats'):
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            scripts = temp / 'Resources'
            scripts.mkdir()
            if postgres:
                (temp / 'data/postgres').mkdir(parents=True)
                (temp / 'data/postgres/PG_VERSION').write_text('16\n')
            (scripts / 'earendel-setup').write_text(
                f'#!/bin/sh\n[ "$1" = docker-chats ] || exit 9\necho "$EARENDEL_ROOT $*" > {temp}/root-seen\nprintf "%s\\n" "{answer}"\nexit {code}\n')
            (scripts / 'earendel-setup').chmod(0o755)
            script = '\n'.join(['set -euo pipefail', f'SCRIPT_DIR={scripts}', f'ROOT={temp}',
                                 'CHAT_URL=http://127.0.0.1:9', function('note'), function('failure'),
                                 function(step), step, 'echo went-on'])
            result = subprocess.run(['/bin/bash', '-c', script], env={'PATH': '/usr/bin:/bin', 'HOME': str(temp)},
                                    capture_output=True, text=True, timeout=30)
            seen = (temp / 'root-seen').read_text().strip() if (temp / 'root-seen').exists() else None
            return result, seen, str(temp)

    def events(self, result):
        return [json.loads(l.split(' ', 1)[1]) for l in result.stderr.splitlines() if l.startswith('EARENDEL_SETUP ')]

    def test_conversations_brought_over_are_said(self):
        result, seen, root = self.run_step('docker-chats: imported 12')
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
        self.assertEqual(seen, f'{root} docker-chats')
        events = self.events(result)
        self.assertEqual([(e['stage'], e['phase']) for e in events], [('chat', 'done')])
        self.assertEqual(events[0]['message'], 'Ho portato nella chat 12 conversazioni della versione precedente.')
        self.assertIn('allegati', events[0]['detail'])

    def test_without_docker_running_the_window_says_where_they_are_and_how(self):
        for answer, words in (('docker-chats: docker-stopped', 'ti dico come portarle qui'), ('docker-chats: docker-missing', 'ti dico come portarle qui')):
            result, _, _ = self.run_step(answer)
            self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
            events = self.events(result)
            self.assertEqual([(e['stage'], e['phase']) for e in events], [('chat', 'warning')], answer)
            self.assertIn('data/postgres', events[0]['detail'])
            self.assertIn(words, events[0]['detail'])
            state = answer.split(': ')[1]
            self.assertIn('EARENDEL_DOCKER_CHATS {"state":"%s"}' % state, result.stderr, 'the app offers to do it once the chat opens')

    def test_a_failure_is_a_warning_with_its_reason_never_a_stop(self):
        result, _, _ = self.run_step('la chat non ha preso le conversazioni (busy)', code=1)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'went-on'), result.stderr)
        self.assertNotIn('EARENDEL_FAILURE', result.stderr)
        events = self.events(result)
        self.assertEqual([(e['stage'], e['phase']) for e in events], [('chat', 'warning')])
        self.assertIn('la chat non ha preso le conversazioni (busy)', events[0]['detail'])
        self.assertIn('Riprovo al prossimo avvio', events[0]['detail'])
        self.assertIn('la vecchia chat resta ferma e non si perde niente', events[0]['detail'])

    def test_nothing_to_do_is_quiet_and_docker_is_never_asked_without_its_data(self):
        result, _, _ = self.run_step('docker-chats: nothing')
        self.assertEqual(self.events(result), [])
        result, seen, _ = self.run_step('docker-chats: imported 1', postgres=False)
        self.assertIsNone(seen)

    def test_before_the_chat_starts_the_old_chat_is_moved_off_its_port_quietly(self):
        # The old chat container holding the chat's port is stopped (or, its conversations all here,
        # turned off) before the chat waits for its port (docker_chats.rs Mode::BeforeChat), quietly.
        for answer, code in (('docker-chats: nothing', 0), ('non riesco a spegnere la vecchia chat', 1)):
            result, seen, root = self.run_step(answer, code=code, step='retire_docker_chat')
            self.assertEqual((result.returncode, result.stdout.strip(), result.stderr), (0, 'went-on', ''))
            self.assertEqual(seen, f'{root} docker-chats before-chat')
        _, seen, _ = self.run_step('docker-chats: nothing', postgres=False, step='retire_docker_chat')
        self.assertIsNone(seen)
        start = SETUP.split('\nphase docker "Servizi locali nel pacchetto: nessun Docker."\n', 1)[1]
        self.assertLess(start.index('retire_docker_chat'), start.index('ensure_task_loop'), start)

    def test_the_app_offers_to_bring_them_over_once_the_chat_opens(self):
        swift = (ROOT / 'packaging/EarendelWindow.swift').read_text()
        line = re.search(r'    private func preparationLine\(_ line: String[^)]*\)[^{]*\{.*?\n    \}\n', swift, re.S).group(0)
        self.assertIn('dockerChatsState(line)', line)
        offer = re.search(r'    private func offerDockerChats\(\) \{.*?\n    \}\n', swift, re.S).group(0)
        self.assertIn('withBundleIdentifier: "com.docker.docker"', offer)
        self.assertIn('runBundled("earendel-setup", ["docker-chats"])', offer)
        self.assertIn('if answer != .dockerStopped { break }', offer)

    def test_it_runs_once_the_native_chat_is_signed_in(self):
        for branch in (SETUP.split('\nif stack_ready; then\n', 1)[1].split('\nfi\n', 1)[0],
                       SETUP.split('\nphase docker "Servizi locali nel pacchetto: nessun Docker."\n', 1)[1]):
            self.assertLess(branch.index('pin_chat_models'), branch.index('import_docker_chats'), branch)
