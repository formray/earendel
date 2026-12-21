#!/bin/bash
# Run every Earendel test suite with one command. Exit 0 only if all pass.
# Picks a Python >= 3.11 explicitly: /usr/bin/python3 (Xcode 3.9) lacks asyncio.timeout and
# silently makes many tests error (LEARNINGS 2026-10-18). Override with EARENDEL_PYTHON.
set -uo pipefail
cd "$(dirname "$0")/.."

pick_python() {
  for candidate in "${EARENDEL_PYTHON:-}" /opt/homebrew/bin/python3 /usr/local/bin/python3 python3; do
    [ -n "$candidate" ] || continue
    command -v "$candidate" >/dev/null 2>&1 || continue
    if "$candidate" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)' 2>/dev/null; then
      echo "$candidate"; return 0
    fi
  done
  return 1
}
PYTHON="$(pick_python)" || { echo "No Python >= 3.11 found (set EARENDEL_PYTHON)"; exit 2; }
# Node >= 22 too: nvm defaults can put Node 16 first (no global Request, no test isolation).
pick_node() {
  for candidate in "${EARENDEL_NODE:-}" /opt/homebrew/bin/node $(ls -d "$HOME"/.nvm/versions/node/v*/bin/node 2>/dev/null | sort -rV) node; do
    [ -n "$candidate" ] || continue
    command -v "$candidate" >/dev/null 2>&1 || continue
    major="$("$candidate" -p 'process.versions.node.split(".")[0]' 2>/dev/null)" || continue
    if [ "${major:-0}" -ge 22 ]; then command -v "$candidate"; return 0; fi
  done
  return 1
}
NODE="$(pick_node)" || { echo "No Node >= 22 found (set EARENDEL_NODE)"; exit 2; }
export PATH="$(dirname "$NODE"):$PATH"
export PYTHONDONTWRITEBYTECODE=1
# No test may call the live model: the chat agent stays off unless a test injects a decision.
export EARENDEL_AGENT_OFF=1
# Nor may a test run project commands in Docker because the founder turned the backend on.
export EARENDEL_DOCKER_OFF=1
FAILED=0
# A template, so mktemp follows TMPDIR (BSD mktemp -d alone ignores it): a full run can go to another disk.
# macOS's TMPDIR ends with «/»: without trimming it the test HOME is «…/T//earendel-check…/home», the shell
# prints «…/T/earendel-check…/home», and a test comparing $HOME as text fails (rc.15 release check, 2026-12-09).
CHECK_TMP="${TMPDIR:-/tmp}"
LOG_DIR="$(mktemp -d "${CHECK_TMP%/}/earendel-check.XXXXXX")"
# Tests never read the founder's learned skills (M1.24; LEARNINGS 2026-10-18: no real app state in tests).
export EARENDEL_LEARNED_SKILLS_DIR="$LOG_DIR/learned-skills"
# No test may touch the founder's real ~/Library/Application Support/Earendel (LEARNINGS 2026-10-27:
# tests wrote fake events into his RuntimeDiagnostics). HOME becomes a fresh folder for the whole run,
# and the writers refuse the account's real folder whatever HOME says (EARENDEL_TEST_ISOLATION).
# Tools found through the real home keep working: links to ~/.cargo and ~/.rustup (sandboxed builds
# look for rustc in ~/.cargo/bin) plus CARGO_HOME/RUSTUP_HOME; git keeps the founder's identity. The
# empty ~/.ssh is what test_agent_process_is_confined probes. Same recipe as the rust-switch runbook.
REAL_HOME="$HOME"
export EARENDEL_TEST_ISOLATION=1
TEST_HOME="$LOG_DIR/home"
mkdir -p "$TEST_HOME" && mkdir -m 700 "$TEST_HOME/.ssh"
for tool in .cargo .rustup; do
  [ -d "$REAL_HOME/$tool" ] && ln -s "$REAL_HOME/$tool" "$TEST_HOME/$tool"
done
[ -d "$REAL_HOME/.cargo" ] && export CARGO_HOME="${CARGO_HOME:-$REAL_HOME/.cargo}" PATH="$REAL_HOME/.cargo/bin:$PATH"
[ -d "$REAL_HOME/.rustup" ] && export RUSTUP_HOME="${RUSTUP_HOME:-$REAL_HOME/.rustup}"
[ -f "$REAL_HOME/.gitconfig" ] && export GIT_CONFIG_GLOBAL="${GIT_CONFIG_GLOBAL:-$REAL_HOME/.gitconfig}"
export HOME="$TEST_HOME"
echo "isolated HOME: $HOME"

run() {  # name, directory, command...
  local name="$1" dir="$2"; shift 2
  if (cd "$dir" && "$@") > "$LOG_DIR/$name.log" 2>&1; then
    echo "PASS  $name  $(grep -E '^Ran [0-9]+' "$LOG_DIR/$name.log" | tail -1)"
  else
    echo "FAIL  $name  (log: $LOG_DIR/$name.log)"
    grep -E '^(FAIL|ERROR):' "$LOG_DIR/$name.log" | head -10 | sed 's/^/      /'
    FAILED=1
  fi
}

echo "python: $PYTHON ($("$PYTHON" --version 2>&1)), node: $NODE ($(node --version))"
MODULES=$(cd tests && ls test_*.py | sed 's/\.py$//')
# EARENDEL_CHECK_FAST=1 skips the curriculum proofs (16 verifiers with Rust builds, about 3 minutes);
# the default run, and every merge to main, runs them.
if [ "${EARENDEL_CHECK_FAST:-0}" = "1" ]; then
  MODULES=$(printf '%s\n' $MODULES | grep -vx 'test_curriculum_tasks')
  echo "fast mode: test_curriculum_tasks skipped (unset EARENDEL_CHECK_FAST for the full run)"
fi
run python-suites tests "$PYTHON" -m unittest $MODULES
run routine-telegram . node --test scripts/routine-telegram.test.mjs
for test in tests/test_*.cjs; do
  run "node-$(basename "$test" .cjs)" . node "$test"
done
# The web chat (0.5.0, chat-ui/): lint, type check and tests. Its packages come from package-lock.json,
# installed again only when the lock is newer than the installed copy; npm's cache stays the real
# home's (HOME is isolated above). A failed install is a failure, never a skip.
if [ -f chat-ui/package.json ]; then
  if [ ! -f chat-ui/node_modules/.package-lock.json ] || [ chat-ui/package-lock.json -nt chat-ui/node_modules/.package-lock.json ]; then
    run chat-ui-install chat-ui env npm_config_cache="$REAL_HOME/.npm" npm ci --prefer-offline --no-audit --no-fund
  fi
  run chat-ui chat-ui env npm_config_update_notifier=false npm run check
fi
if command -v rustc >/dev/null 2>&1; then
  run rust-sdk "$LOG_DIR" bash -c "rustc --edition=2021 --test -o sdk-tests '$PWD/scripts/developer-support/earendel_macos.rs' && ./sdk-tests"
fi
# Rust host (the app's task module since 0.3.0): the workspace's tests. The Python-vs-Rust
# differentials left the repository on 2026-11-29 with the frozen Python host: the Rust host is
# verified by its own tests, the targeted tests and live use of the app.
if [ -f host/Cargo.toml ] && ! command -v cargo >/dev/null 2>&1; then
  echo "FAIL  rust-host  (cargo not found: the app's host cannot be tested)"; FAILED=1
elif [ -f host/Cargo.toml ]; then
  # Failures of the parallel run are retried alone and named (tests/rust_port/cargo_tests.py).
  run rust-host . "$PYTHON" -B tests/rust_port/cargo_tests.py --log "$LOG_DIR/rust-workspace.log"
fi
# The Tauri shell's logic without Tauri (0.5.0): readiness, token, setup lines, quit sequence, against
# a fake loopback host. Its own workspace and target (shell/), so the host's lock is never touched.
if [ -f shell/Cargo.toml ] && command -v cargo >/dev/null 2>&1; then
  run shell-core . cargo test --locked --manifest-path shell/Cargo.toml -p earendel-shell-core
fi
# The web chat's layout in WebKit and Chromium (chat-ui/dev/check-layout.sh): the window filled at 100, 110 and 125 %,
# a menu beside its button. Needs the host (cargo) and Playwright's browsers from the real home.
if [ -f chat-ui/dev/check-layout.sh ] && command -v cargo >/dev/null 2>&1; then
  run chat-ui-layout . env PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$REAL_HOME/Library/Caches/ms-playwright}" bash chat-ui/dev/check-layout.sh
fi
exit "$FAILED"
