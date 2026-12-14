#!/bin/bash
# 1.23.0 live: isolated debug host on 47413 with a loopback fake engine on 47414 (fake_engine.py: one
# start_project call, then short texts). A real job runs in a chat project; then the chip names an
# imported project and Files, the @ picker and the terminal must show that one.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/panels
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/panels-chip-2026-12-04
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support $R/projects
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
CONV=$(c -X POST $B/conversations -d '{"model":"qwen3.6:35b-coding"}' | j 'd["id"]')
echo "== send: a request that starts a job (no project named)"
c -o /dev/null -w "%{http_code}\n" -X POST $B/conversations/$CONV/messages -d '{"client_message_id":"m1","text":"Write a hello script in Python"}'
for i in $(seq 1 120); do S=$(c $B/conversations/$CONV | j '[m["status"] for m in d["messages"] if m["role"]=="assistant"][-1]'); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 1; done
echo "answer: $S"
echo "jobs: $(c "$B/jobs?conversation=$CONV" | j '[(x["project"], x["status"], x["project_dir"].split("/projects/")[-1]) for x in d["jobs"]]')"
echo "== before the chip: the panels show the job's folder"
c $B/conversations/$CONV/project | j 'd'
# An imported project of the person's own folder, as the projects menu lists it.
OWNER=$(ls $R/projects | grep -v '^chat$' | head -1)
[ -n "$OWNER" ] || OWNER=$(python3 -c 'import hashlib,json,sys; print(hashlib.sha256(json.load(open(sys.argv[1]))["id"].encode()).hexdigest()[:24])' $R/support/chat/person.json)
mkdir -p $R/projects/$OWNER/progetto-5e6f7a/src; echo 'print("imported")' > $R/projects/$OWNER/progetto-5e6f7a/src/imported.py
echo "== the chip names progetto-5e6f7a"
c -o /dev/null -w "%{http_code}\n" -X PATCH $B/conversations/$CONV -d '{"project":"progetto-5e6f7a"}'
echo "-- /project"; c $B/conversations/$CONV/project | j 'd'
echo "-- /project/tree"; c "$B/conversations/$CONV/project/tree" | j '[e["name"] for e in d["entries"]]'
echo "-- /project/files (@)"; c "$B/conversations/$CONV/project/files" | j 'd'
echo "-- /terminals"; c -X POST $B/terminals -d "{\"conversation_id\":\"$CONV\"}" > $R/term.json; j 'd["cwd"]' < $R/term.json
c -o /dev/null -X DELETE $B/terminals/$(j 'd["id"]' < $R/term.json)
echo "== the chip back on Auto (no project): the last job's folder again"
c -o /dev/null -w "%{http_code}\n" -X PATCH $B/conversations/$CONV -d '{"project":null}'
c $B/conversations/$CONV/project | j 'd["dir"]'
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
echo "== engine requests"; cat $R/engine.log | head -12
