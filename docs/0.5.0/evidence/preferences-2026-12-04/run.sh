#!/bin/bash
# B.4 live: isolated debug host on 47413 (no engine needed), /preferences and the terminal reading it.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/prefs
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support $R/work
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47413/earendel/chat/v1/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token); B=http://127.0.0.1:47413/earendel/chat/v1
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
echo "== GET /preferences (new Mac)"; c $B/preferences; echo
echo "== PATCH bad (API_KEY in terminal env)"; c -w " %{http_code}\n" -X PATCH $B/preferences -d '{"EarendelTerminalEnv":"API_KEY=x"}'
echo "== PATCH unknown key"; c -w " %{http_code}\n" -X PATCH $B/preferences -d '{"EarendelTheme":"dark"}'
echo "== PATCH good"; c -w " %{http_code}\n" -X PATCH $B/preferences -d "{\"EarendelWorkFolder\":\"$R/work\",\"EarendelTerminalEnv\":\"JAVA_HOME=/opt/java\",\"EarendelAutoArchiveDays\":14,\"EarendelShortcuts\":{\"newSession\":\"command+shift+45\"}}"
echo "== POST /terminals (no cwd)"; c -o $R/term.json -w "%{http_code}\n" -X POST $B/terminals -d '{}'; cat $R/term.json; echo
TID=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["id"])' $R/term.json)
c -o /dev/null -w "input %{http_code}\n" -X POST $B/terminals/$TID/input -d '{"data":"echo \"$JAVA_HOME $(pwd)\" > seen.txt\n"}'
for i in $(seq 1 20); do [ -s $R/work/seen.txt ] && break; sleep 0.5; done
echo "== what the shell saw"; cat $R/work/seen.txt
c -o /dev/null -X DELETE $B/terminals/$TID
kill $HOST; wait $HOST 2>/dev/null; echo stopped
