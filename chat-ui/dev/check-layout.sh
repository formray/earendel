#!/bin/bash
# The web chat's layout in real browsers, for scripts/check.sh: builds the chat and the host, starts the host alone
# (its own folders, a free port, no engine) and runs dev/check-fill.mjs against it in WebKit and Chromium.
# A layout regression (the empty band under the status bar at 110 %, Giuseppe 2026-12-04) fails the check without
# anyone remembering to look. Browsers: Playwright's cache in the real home (PLAYWRIGHT_BROWSERS_PATH); when they are
# missing, `npx playwright-core install webkit chromium` in chat-ui/ fetches them.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT="$PWD"
# One folder, the same every run and overwritten by it (the chat's build, the host's throwaway profile), so the disk
# holds one copy and nothing is ever deleted (the 24/10/2026 rule: no rm -rf outside a session's scratchpad). The host
# refuses a project folder under a symlink (/var → /private/var): the real path.
mkdir -p "${TMPDIR:-/tmp}/earendel-check-layout"
WORK="$(cd "${TMPDIR:-/tmp}/earendel-check-layout" && pwd -P)"
# Opt-in integration drill. Its Git history and jobs require a clean profile on each run.
if [ "${1:-}" = "--interruption" ]; then
  WORK="$(mktemp -d "$WORK/interrupt.XXXXXXXX")"
  export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/Library/Caches/ms-playwright}"
fi
PIDS=()
cleanup() { for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done; wait 2>/dev/null; true; }
trap cleanup EXIT
free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }

(cd chat-ui && npx vite build --logLevel error --outDir "$WORK/dist" --emptyOutDir)
node chat-ui/dev/check-setup.mjs "$WORK/dist"
(cd host && cargo build --quiet --bin earendel-host)
BIN="$ROOT/host/target/debug/earendel-host"
[ -n "${CARGO_TARGET_DIR:-}" ] && BIN="$CARGO_TARGET_DIR/debug/earendel-host"

PORT="$(free_port)"
ENGINE="$(free_port)"
mkdir -p "$WORK/home" "$WORK/support" "$WORK/projects"
export HOME="$WORK/home" EARENDEL_SUPPORT_DIR="$WORK/support" EARENDEL_PROJECTS_DIR="$WORK/projects" \
  EARENDEL_SCRIPTS_DIR="$ROOT/scripts" EARENDEL_TEST_ISOLATION=1 EARENDEL_TEST_TASK_LOOP_PORT="$PORT" \
  EARENDEL_OLLAMA_URL="http://127.0.0.1:$ENGINE" EARENDEL_ENGINE_PORT="$ENGINE" EARENDEL_CHAT_UI_DIR="$WORK/dist"
"$BIN" > "$WORK/host.log" 2>&1 &
PIDS+=($!)
HOST="http://127.0.0.1:$PORT"
# Up when the chat's API answers (401 without the token). A debug host takes tens of seconds to bind its port.
status=""
for _ in $(seq 1 300); do
  status="$(curl -s -o /dev/null -w '%{http_code}' "$HOST/earendel/chat/v1/system" || true)"
  if [ "$status" = 401 ] || [ "$status" = 200 ]; then break; fi
  kill -0 "${PIDS[0]}" 2>/dev/null || { echo "the host stopped:"; tail -20 "$WORK/host.log"; exit 1; }
  sleep 0.5
done
[ "$status" = 401 ] || [ "$status" = 200 ] || { echo "the host's chat API never answered ($status)"; tail -20 "$WORK/host.log"; exit 1; }
TOKEN_FILE="$WORK/support/chat/session-token"

if [ "$(curl -s -o /dev/null -w '%{http_code}' "$HOST/earendel/chat/")" = 200 ]; then
  # The host serves the built page: one page per engine, from a one-time ticket as the shell asks for one.
  cat > "$WORK/open.sh" <<OPEN
#!/bin/bash
set -euo pipefail
path="\$(curl -sf -X POST -H "Authorization: Bearer \$(cat "$TOKEN_FILE")" "$HOST/earendel/chat/v1/session/ticket" | python3 -c 'import json, sys; print(json.load(sys.stdin)["path"])')"
echo "$HOST\$path"
OPEN
else
  # A host from before it served the page (no chat ui_dir): the same sources through Vite on a free port, the API
  # proxied to this host with its token, as the 5178 preview does (vite.config.ts); such a host accepts 47321's origin.
  VITE_PORT="$(free_port)"
  (cd chat-ui && EARENDEL_HOST="$HOST" EARENDEL_ORIGIN=http://127.0.0.1:47321 EARENDEL_TOKEN_FILE="$TOKEN_FILE" exec npx vite --host 127.0.0.1 --port "$VITE_PORT" --strictPort --logLevel error) > "$WORK/vite.log" 2>&1 &
  PIDS+=($!)
  for _ in $(seq 1 120); do curl -sf -o /dev/null "http://127.0.0.1:$VITE_PORT/" && break; sleep 0.5; done
  curl -sf -o /dev/null "http://127.0.0.1:$VITE_PORT/" || { echo "the chat's Vite server never answered"; tail -20 "$WORK/vite.log"; exit 1; }
  printf '#!/bin/bash\necho http://127.0.0.1:%s/\n' "$VITE_PORT" > "$WORK/open.sh"
fi

if [ "${1:-}" = "--interruption" ]; then
  node chat-ui/dev/check-interruption.mjs "$WORK" "$HOST"
else
  node chat-ui/dev/check-fill.mjs bash "$WORK/open.sh"
fi
