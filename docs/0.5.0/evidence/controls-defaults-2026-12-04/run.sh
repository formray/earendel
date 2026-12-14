#!/bin/bash
# 1.33.0, live: the person's Controls defaults under a chat's own, on an isolated debug host (47423)
# with the loopback engine of this folder (47424): the prompt reaches the model and changes the
# answer, the variables are rendered, the parameters reach the engine's request.
G=/private/tmp/claude-501/s/344057003687/scratchpad/e2e/controls-defaults
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/loving-bhaskara-62679e
E=$W/docs/0.5.0/evidence/controls-defaults-2026-12-04
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
python3 -I $E/fake_engine.py 47424 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47423 OLLAMA_URL=http://127.0.0.1:47424 EARENDEL_ENGINE_PORT=47424 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47423/earendel/chat/v1
$W/host/target/debug/earendel-host > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
turn() {
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"$1\",\"text\":\"$2\"}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  TXT=$(c $B/conversations/$CONV | j "[m.get('text') or ''.join(p.get('text','') for p in m.get('parts',[]) if isinstance(p,dict)) for m in d['messages'] if m['id']=='$A'][0]")
  echo "   answer ($S): $TXT"
  echo "   engine saw: $(tail -1 $R/engine.log)"
}
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== the person's defaults: $(c -X PATCH $B/settings -d '{"person":{"name":"Ada Rossi","call_name":"","about":""},"system_prompt":"Rispondi solo: PREDEFINITO. Utente {{USER_NAME}}, {{CURRENT_WEEKDAY}} {{CURRENT_DATE}} {{CURRENT_TIME}}, {{CURRENT_TIMEZONE}}, {{USER_LANGUAGE}}, email {{USER_EMAIL}}, età {{USER_AGE}}, gruppi [{{USER_GROUPS}}].","params":{"temperature":0.3,"top_k":5,"num_predict":222}}' | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
echo "== a new chat: $(c $B/conversations/$CONV | j '{k: d["conversation"].get(k) for k in ("system_prompt", "params")}')"; turn m1 "Ciao"
echo "== the chat's own Controls: $(c -X PATCH $B/conversations/$CONV -d '{"system_prompt":"Rispondi solo: DELLACHAT.","params":{"temperature":0.9,"num_predict":111}}' | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
turn m2 "Ciao"
echo "== the chat's prompt blank, its parameters kept: $(c -X PATCH $B/conversations/$CONV -d '{"system_prompt":"   "}' | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
turn m3 "Ciao"
echo "== refused on /settings: $(c -X PATCH $B/settings -d '{"params":{"num_ctx":4096}}')"
echo "   and: $(c -X PATCH $B/settings -d '{"params":{"top_k":1.5}}')"
echo "== restart the host"
kill $HOST; wait $HOST 2>/dev/null
$W/host/target/debug/earendel-host >> $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
echo "   kept: $(c $B/settings | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
echo "== the person's defaults cleared: $(c -X PATCH $B/settings -d '{"system_prompt":null,"params":{}}' | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
turn m4 "Ciao ancora"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
