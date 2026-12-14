#!/bin/bash
# 1.21.4 live: isolated debug host on 47413 (no engine needed). The old projects routes, called with the
# chat's session, answer as usual with no job of the new chat, and project_busy while one is running.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/jobs-busy
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47413/earendel/chat/v1/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token); H=http://127.0.0.1:47413
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" -H "x-earendel-window: 6f1c2a3b-4d5e-4f60-8a71-92b3c4d5e6f7" "$@"; }
DB=$R/support/chat/chat.db
echo "== protocol"; c $H/earendel/chat/v1/system | python3 -c 'import json,sys;print(json.load(sys.stdin)["protocol"])'
for route in review/restore review/redo; do
  echo "== POST /earendel/projects/$route, no job of the new chat"
  c -w " %{http_code}\n" -X POST $H/earendel/projects/$route -d '{"project_id":"progetto-none","job_id":"job-x"}'
done
echo "== POST /earendel/projects/recipe/edit, no job"
c -w " %{http_code}\n" -X POST $H/earendel/projects/recipe/edit -d '{"project_id":"progetto-none","commands":[]}'
sqlite3 $DB "INSERT INTO jobs (id, conversation_id, status, started_at, data) VALUES ('job-live', 'conv-live', 'running', 0, '{}');"
echo "== a job of the new chat is running: $(sqlite3 $DB "SELECT id, status FROM jobs")"
for route in review/restore review/redo; do
  echo "== POST /earendel/projects/$route"
  c -w " %{http_code}\n" -X POST $H/earendel/projects/$route -d '{"project_id":"progetto-none","job_id":"job-x"}'
done
echo "== POST /earendel/projects/recipe/edit"
c -w " %{http_code}\n" -X POST $H/earendel/projects/recipe/edit -d '{"project_id":"progetto-none","commands":[]}'
sqlite3 $DB "UPDATE jobs SET status = 'delivered' WHERE id = 'job-live';"
echo "== the job delivered: $(sqlite3 $DB "SELECT id, status FROM jobs")"
c -w " %{http_code}\n" -X POST $H/earendel/projects/review/restore -d '{"project_id":"progetto-none","job_id":"job-x"}'
kill $HOST; wait $HOST 2>/dev/null; echo stopped
