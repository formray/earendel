#!/bin/bash
# `@` references in the new chat, live: isolated debug host on 47413, a loopback engine on 47414 that
# logs what each request's last message carried. A chat project with two files; a local turn with a
# picked file, an @path in the text and a missing one; a cloud turn on the same project without consent.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/at-references
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/at-references-2026-12-04
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support $R/projects/chat/demo-abc123/src
printf 'fn main() { println!("main-body-7731"); }\n' > $R/projects/chat/demo-abc123/src/main.rs
printf 'notes-body-4410\n' > "$R/projects/chat/demo-abc123/notes data.txt"
printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' > $R/support/engine-cloud-key
python3 -I $E/fake_engine.py 47414 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47413/earendel/chat/v1/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token); B=http://127.0.0.1:47413/earendel/chat/v1
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
echo "== protocol $(c $B/system | j 'd["protocol"]')"
turn() {  # model, text, references
  CONV=$(c -X POST $B/conversations -d "{\"project\":\"chat/demo-abc123\",\"model\":\"$1\"}" | j 'd["id"]')
  echo "== the @ picker lists: $(c "$B/conversations/$CONV/project/files" | j 'd["files"]')"
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"m1\",\"text\":\"$2\",\"references\":$3}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "answer: $S"
}
echo "== local model: picked «notes data.txt», @src/main.rs in the text, @gone.txt missing"
turn qwen3.5:9b 'Explain @src/main.rs and @gone.txt' '[{"path":"notes data.txt"}]'
echo "== cloud model, the project without cloud consent"
turn cloud/anthropic/claude-sonnet-5-5 'Explain @src/main.rs' '[{"path":"notes data.txt"}]'
echo "== what the engine was sent"; cat $R/engine.log
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
