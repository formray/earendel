#!/bin/bash
# 1.34.0, live: a System Prompt's chat and person variables on an isolated debug host (47433) with
# the loopback engine of this folder (47434), which answers with the word the prompt asks for.
G=/private/tmp/claude-501/s/344057003687/scratchpad/e2e/variables
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/loving-bhaskara-62679e
E=$W/docs/0.5.0/evidence/variables-2026-12-04
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
python3 -I $E/fake_engine.py 47434 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47433 OLLAMA_URL=http://127.0.0.1:47434 EARENDEL_ENGINE_PORT=47434 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47433/earendel/chat/v1
$W/host/target/debug/earendel-host > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
turn() {
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"$1\",\"text\":\"$2\"}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  TXT=$(c $B/conversations/$CONV | j "[''.join(p.get('text','') for p in m.get('parts',[]) if isinstance(p,dict)) for m in d['messages'] if m['id']=='$A'][0]")
  echo "   answer ($S): $TXT"
  echo "   engine saw: $(tail -1 $R/engine.log)"
}
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== the person's variables: $(c -X PATCH $B/settings -d '{"person":{"name":"Ada Rossi","call_name":"","about":""},"variables":{"sede":"Roma","parola":"SEDEROMA"}}' | j 'd["variables"]')"
echo "   refused: $(c -X PATCH $B/settings -d '{"variables":{"Sede":"x"}}')"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
P='Rispondi solo: {{chat.variables.parola|select:options=[\"BREVE\",\"LUNGO\"]:default=\"BREVE\":label=\"Parola\"}}. Firma {{chat.variables.firma}}, sede {{user.variables.sede}}.'
echo "== the chat's prompt: $(c -X PATCH $B/conversations/$CONV -d "{\"system_prompt\":\"$P\"}" | j 'd["system_prompt"]')"
echo "   form fields: $(c $B/conversations/$CONV/variable-fields | j 'd["fields"]')"
turn m1 "Ciao"
echo "== the chat's values: $(c -X PATCH $B/conversations/$CONV -d '{"variables":{"parola":"LUNGO","firma":"{{USER_NAME}}"}}' | j 'd["variables"]')"
turn m2 "Ciao"
echo "== a value outside the options empties them all: $(c -X PATCH $B/conversations/$CONV -d '{"variables":{"parola":"ALTRO","firma":"Ada"}}' | j 'd["variables"]')"
turn m3 "Ciao"
echo "== the person's variable as the answer word: $(c -X PATCH $B/conversations/$CONV -d '{"system_prompt":"Rispondi solo: {{user.variables.parola}}.","variables":{}}' | j '(d["system_prompt"], d["variables"])')"
turn m4 "Ciao"
echo "== restart the host"
kill $HOST; wait $HOST 2>/dev/null
$W/host/target/debug/earendel-host >> $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
echo "   kept: $(c $B/settings | j 'd["variables"]')"
c -X PATCH $B/conversations/$CONV -d '{"variables":{"x":1}}' >/dev/null
echo "   chat kept: $(c $B/conversations/$CONV | j 'd["conversation"]["variables"]')"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
