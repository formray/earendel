#!/bin/bash
# /preferences as today's app keeps them (1.29.0), live on an isolated debug host on 47413 (no engine).
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/prefs-swift
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:9 EARENDEL_ENGINE_PORT=9 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47413/earendel/chat/v1
$W/host/target/debug/earendel-host > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== default sky: $(c $B/preferences | j 'd["EarendelSetupSky"]')"
echo "== PATCH sky polvere, initials 'g. a.', tabs files,terminal,files:"
c -X PATCH $B/preferences -d '{"EarendelSetupSky":"polvere","EarendelPersonInitials":"g. a.","EarendelPanelTabs":["files","terminal","files"]}' | j '(d["EarendelSetupSky"], d["EarendelPersonInitials"], d["EarendelPanelTabs"])'
echo "== PATCH font with a line break: $(c -o /dev/null -w '%{http_code}' -X PATCH $B/preferences -d '{"EarendelTerminalFont":"Menlo\n"}')"
echo "== PATCH sky aurora: $(c -o /dev/null -w '%{http_code}' -X PATCH $B/preferences -d '{"EarendelSetupSky":"aurora"}')"
echo "== kept: $(c $B/preferences | j '(d["EarendelSetupSky"], d["EarendelTerminalFont"])')"
kill $HOST; wait $HOST 2>/dev/null; echo stopped
