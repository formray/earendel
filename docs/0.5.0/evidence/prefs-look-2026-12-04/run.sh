#!/bin/bash
# The look's keys on /preferences, live: an isolated debug host on 47413 (no engine is asked). A new Mac's
# defaults, a change of the look and the window, a size brought into range, a bad value refused whole,
# and the change still there after the host restarts.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/prefs-look
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support $R/projects
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:9 EARENDEL_ENGINE_PORT=9 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
start() {
  rm -f $R/support/chat/session-token
  "$BIN" >> $R/host.log 2>&1 & HOST=$!
  for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47413/earendel/chat/v1/system && break; sleep 1; done
  T=$(cat $R/support/chat/session-token)
}
B=http://127.0.0.1:47413/earendel/chat/v1
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
look='{k: d[k] for k in ["EarendelTheme","EarendelAccent","EarendelInterfaceScale","EarendelSidebarWidth","EarendelPanelWidth","EarendelTerminalHeight","EarendelSessionTabs","EarendelPanelTabs","EarendelPanelSelected","EarendelQuickEntryShortcut","EarendelLanguage"]}'
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
start
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== a new Mac: $(c $B/preferences | j 'len(d)') keys"; c $B/preferences | j "$look"
echo "== PATCH the look and the window (the sidebar 120: brought to 200)"
c -X PATCH $B/preferences -d '{"EarendelTheme":"nord","EarendelAccent":"sage","EarendelInterfaceScale":110,"EarendelSidebarWidth":120,"EarendelPanelWidth":512.5,"EarendelTerminalHeight":300,"EarendelSessionTabs":["a","","b"],"EarendelPanelTabs":["files","terminal"],"EarendelPanelSelected":"terminal","EarendelQuickEntryShortcut":"command+option+49","EarendelLanguage":"it"}' | j "$look"
echo "== a bad value with a good one: refused whole"
c -w "  http %{http_code}\n" -X PATCH $B/preferences -d '{"EarendelTheme":"neon","EarendelAccent":"plum"}'
echo "== settingsLastSection is the Settings window's own"
c -w "  http %{http_code}\n" -X PATCH $B/preferences -d '{"settingsLastSection":"general"}'
kill $HOST; wait $HOST 2>/dev/null
echo "== after a restart"
start
c $B/preferences | j "$look"
kill $HOST; wait $HOST 2>/dev/null; echo stopped
