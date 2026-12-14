#!/bin/bash
# 1.37.0 oracle: what today's Open WebUI chat sends the engine for a turn, recorded whole. An isolated
# debug host (47533) runs the b17 bundle's Open WebUI (read only) on 47522 with its own data folder,
# beside the recording engine of this folder (47534); setup pins Arc's models into it as the app does.
# No model runs and nothing of the person's is read: everything lives under $R.
#   oracle.sh up      start everything, pin the models, make the Workspace items
#   oracle.sh send F  POST the JSON body in file F to /api/chat/completions as the page does
#   oracle.sh v1 TEXT [FIELDS]  the same turn through the new chat's API (see v1 below)
#   oracle.sh restart the host (and Open WebUI) again on the same data, after a rebuild
#   oracle.sh fixtures  the Workspace model `reviewer` of MODELS.md (after up)
#   oracle.sh knowledge «Logistics manual» attached to `reviewer`, and `plain` (cases 25-29, after case 21)
#   oracle.sh probes    the probe tool and filters of probes/ (person's own code; log: $R/probes.jsonl)
#   oracle.sh bridge 'FIELDS' [MODEL]  one Earendel bridge operation (BRIDGE.md), its answer
#   oracle.sh down    stop everything
# Set CARGO_TARGET_DIR as the build did: the binaries are taken from there.
set -u
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/loving-bhaskara-62679e
E=$W/docs/0.5.0/evidence/composer-2026-12-04
B="/Volumes/M2 990 PRO/Earendel-builds/earendel-040-semantic-b17-qa/zip-check/Earendel.app/Contents/Resources"
R=/private/tmp/claude-501/s/344057003687/scratchpad/e2e/oracle
OW=http://127.0.0.1:47522
# The debug binaries: CARGO_TARGET_DIR's when set (the targets live off the internal disk), else the worktree's.
BIN=${CARGO_TARGET_DIR:-$W/host/target}/debug
token() { EARENDEL_ROOT=$R "$BIN"/earendel-setup session-token; }
api() { local m=$1 p=$2; shift 2; curl -s -X "$m" -H "Authorization: Bearer $(token)" -H "Content-Type: application/json" "$OW$p" "$@"; }

up() {
  rm -rf "$R"; mkdir -p "$R/home" "$R/support" "$R/projects" "$R/memory"
  local key pass
  key=$(python3 -c 'import secrets; print(secrets.token_hex(32))')
  pass=$(python3 -c 'import secrets; print(secrets.token_urlsafe(18))')
  printf 'WEBUI_SECRET_KEY=%s\nWEBUI_ADMIN_EMAIL=ada@earendel.local\nWEBUI_ADMIN_PASSWORD=%s\nWEBUI_ADMIN_NAME=Ada\n' "$key" "$pass" > "$R/.env"
  nice -n 20 python3 -I "$E/record_engine.py" 47534 "$R/engine.jsonl" > /dev/null 2> "$R/engine.log" & echo $! > "$R/engine.pid"
  host
  pin
  api POST /api/v1/skills/create -d '{"id":"code-review","name":"Code review","description":"Reviews a diff","content":"Check every changed line.","meta":{}}' > "$R/skill.json"
  api POST /api/v1/skills/create -d '{"id":"brevity","name":"Brevity","description":"Short answers","content":"Answer in one line.","meta":{}}' >> "$R/skill.json"
  api POST /api/v1/prompts/create -d '{"command":"riassumi","name":"Riassumi","content":"Riassumi in tre righe:"}' > "$R/prompt.json"
  echo "skills: $(api GET /api/v1/skills/list | python3 -c 'import json,sys; print([s["id"] for s in json.load(sys.stdin)["items"]])')"
}

# The debug host (and with it Open WebUI) on the rig's data, until Open WebUI answers.
host() {
  (
    export HOME=$R/home EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
      EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47533 OLLAMA_URL=http://127.0.0.1:47534 \
      EARENDEL_ENGINE_PORT=47534 EARENDEL_OLLAMA_URL=http://127.0.0.1:47534 EARENDEL_TABLES_CACHE=$R/tables \
      EARENDEL_OPENWEBUI_DIR="$B/open-webui" EARENDEL_PYTHON="$B/python/bin/python3" EARENDEL_OPENWEBUI_DATA=$R/open-webui \
      EARENDEL_OPENWEBUI_ENV_FILE=$R/.env EARENDEL_CHAT_UPSTREAM=$OW EARENDEL_SCRIPTS_DIR=$W/scripts
    exec nice -n 20 "$BIN"/earendel-host > "$R/host.log" 2>&1 < /dev/null
  ) > /dev/null 2>&1 & echo $! > "$R/host.pid"
  for i in $(seq 1 240); do curl -s -o /dev/null -w '%{http_code}' $OW/health 2>/dev/null | grep -q 200 && break; sleep 1; done
  echo "open webui: $(curl -s $OW/health)"
  for i in $(seq 1 60); do token >/dev/null 2>&1 && break; sleep 1; done
}

restart() {
  [ -f "$R/host.pid" ] && kill "$(cat "$R/host.pid")" 2>/dev/null
  # Open WebUI's command line does not name $R: wait until its port no longer answers.
  for i in $(seq 1 60); do curl -s -o /dev/null --max-time 1 $OW/health || break; sleep 1; done
  host
}

pin() {
  HOME=$R/home EARENDEL_SUPPORT_DIR=$R/support EARENDEL_CHAT_DB=$R/open-webui/webui.db EARENDEL_CHAT_ENV=$R/.env \
    EARENDEL_EMAIL=ada@earendel.local EARENDEL_PASSWORD="$(sed -n 's/^WEBUI_ADMIN_PASSWORD=//p' "$R/.env")" \
    CHAT_URL=$OW OLLAMA_URL=http://127.0.0.1:47534 EARENDEL_SCRIPTS_DIR=$W/scripts \
    nice -n 20 "$BIN"/earendel-setup pin-chat-models > "$R/pin.log" 2>&1
  echo "pin: exit $? ($(tail -1 "$R/pin.log"))"
}

send() {
  : > "$R/engine.jsonl.mark"; local before; before=$(wc -l < "$R/engine.jsonl" 2>/dev/null || echo 0)
  api POST /api/chat/completions --data-binary @"$1" > "$R/last-answer.txt"
  sleep 1
  tail -n +"$((before + 1))" "$R/engine.jsonl"
}

# The same turn through the new chat (contract 1.37.0) of the debug host: a new conversation, one
# send with the JSON fields in $2 (for example '"skills":["code-review"]'), what the engine got.
v1() {
  local H=http://127.0.0.1:47533/earendel/chat/v1 auth conv before ms
  auth="Authorization: Bearer $(cat "$R/support/chat/session-token")"
  conv=$(curl -s -X POST -H "$auth" -H "Content-Type: application/json" "$H/conversations" -d '{"model":"qwen3.5:9b"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
  before=$(wc -l < "$R/engine.jsonl" 2>/dev/null || echo 0)
  ms=$(python3 -c 'import time; print(int(time.time()*1000))')
  curl -s -X POST -H "$auth" -H "Content-Type: application/json" "$H/conversations/$conv/messages" \
    -d "{\"client_message_id\":\"v1-$ms\",\"text\":$(python3 -c 'import json,sys; print(json.dumps(sys.argv[1]))' "$1")${2:+,$2}}" > "$R/last-v1.json"
  for i in $(seq 1 100); do
    curl -s -H "$auth" "$H/conversations/$conv" | python3 -c 'import json,sys; m=json.load(sys.stdin)["messages"]; sys.exit(0 if all(x["status"] not in ("running","queued") for x in m) else 1)' && break
    sleep 0.1
  done
  tail -n +"$((before + 1))" "$R/engine.jsonl"
}

fixtures() {
  api POST /api/v1/models/create -d '{"id":"reviewer","name":"Reviewer","base_model_id":"qwen3.5:9b","params":{"system":"You review code for {{USER_NAME}}. Today is {{CURRENT_WEEKDAY}}.","temperature":0.3,"top_k":20},"meta":{"skillIds":["brevity"],"description":"Reviews code"},"is_active":true}' > "$R/fixtures.json"
  python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("reviewer:", d.get("id") or d)' "$R/fixtures.json"
}

# Cases 25-29 (BRIDGE.md): «Logistics manual» (made by case 21's upload) attached to `reviewer`, and
# `plain`, a Workspace model on the same base without knowledge.
knowledge() {
  api GET /api/v1/knowledge/ | python3 -c '
import json,sys
d=json.load(sys.stdin); items=d.get("items", d) if isinstance(d, dict) else d
k=[i for i in items if i.get("name")=="Logistics manual"]
print(json.dumps(k[0]) if k else "")' > "$R/kb-logistics.json"
  [ -s "$R/kb-logistics.json" ] || { echo "no «Logistics manual»: run case 21 first"; return 1; }
  api GET /api/v1/models/model?id=reviewer | python3 -c '
import json,sys
m=json.load(sys.stdin); meta=m.get("meta") or {}; meta["knowledge"]=[{**json.load(open(sys.argv[1])), "type": "collection"}]
print(json.dumps({"id":m["id"],"name":m["name"],"base_model_id":m["base_model_id"],"params":m.get("params") or {},"meta":meta,"is_active":True}))' "$R/kb-logistics.json" > "$R/reviewer-update.json"
  api POST /api/v1/models/model/update?id=reviewer --data-binary @"$R/reviewer-update.json" > "$R/reviewer-k.json"
  python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("reviewer knowledge:", [k["name"] for k in (d.get("meta") or {}).get("knowledge") or []])' "$R/reviewer-k.json"
  api POST /api/v1/models/create -d '{"id":"plain","base_model_id":"qwen3.5:9b","name":"Plain","meta":{"description":"no knowledge"},"params":{},"access_grants":[]}' \
    | python3 -c 'import json,sys; d=json.load(sys.stdin); print("plain:", d.get("id") or d)'
}

# The person's own code, as probes: a tool, a filter sorting before Earendel's (priority -1, global),
# one after (1, global), one the person switches on (toggle, on `reviewer` only). Each records to
# $R/probes.jsonl what Open WebUI hands it (probes/*.py).
probes() {
  local P=$E/probes code body
  code=$(sed "s#__LOG__#$R/probes.jsonl#" "$P/probe_tool.py")
  body=$(python3 -c 'import json,sys; print(json.dumps({"id":"probe_tool","name":"Probe tool","content":sys.argv[1],"meta":{"description":"Looks up where a warehouse code is"}}))' "$code")
  api POST /api/v1/tools/create -d "$body" | python3 -c 'import json,sys; d=json.load(sys.stdin); print("tool:", d.get("id") or d)'
  for spec in "probe_early:-1:False:global" "probe_late:1:False:global" "probe_switch:0:True:model"; do
    IFS=: read -r id prio toggle where <<< "$spec"
    code=$(sed -e "s#__LOG__#$R/probes.jsonl#" -e "s#__ID__#$id#g" -e "s#__PRIORITY__#$prio#" -e "s#__TOGGLE__#$toggle#" "$P/probe_filter.py")
    body=$(python3 -c 'import json,sys; print(json.dumps({"id":sys.argv[1],"name":"Probe "+sys.argv[1],"content":sys.argv[2],"meta":{"description":"oracle probe"}}))' "$id" "$code")
    api POST /api/v1/functions/create -d "$body" | python3 -c 'import json,sys; d=json.load(sys.stdin); print("filter:", d.get("id") or d)'
    api POST "/api/v1/functions/id/$id/toggle" > /dev/null
    [ "$where" = global ] && api POST "/api/v1/functions/id/$id/toggle/global" > /dev/null
  done
  # probe_switch on `reviewer` only, as a model's filter the person can switch.
  api GET /api/v1/models/model?id=reviewer | python3 -c '
import json,sys
m=json.load(sys.stdin); meta=m.get("meta") or {}; meta["filterIds"]=["probe_switch"]
print(json.dumps({"id":m["id"],"name":m["name"],"base_model_id":m["base_model_id"],"params":m.get("params") or {},"meta":meta,"is_active":True}))' > "$R/reviewer-update.json"
  api POST /api/v1/models/model/update?id=reviewer --data-binary @"$R/reviewer-update.json" | python3 -c 'import json,sys; d=json.load(sys.stdin); print("reviewer filterIds:", (d.get("meta") or {}).get("filterIds"))'
  api GET /api/v1/functions/ | python3 -c 'import json,sys; print([(f["id"], f.get("type"), f.get("is_active"), f.get("is_global")) for f in json.load(sys.stdin)])'
}

# One bridge operation as the host makes it: $1 the operation's fields, $2 the route's model.
bridge() {
  api POST /api/chat/actions/earendel_bridge -d "{\"model\":\"${2:-qwen3.5:9b}\",\"chat_id\":\"local:b1\",\"id\":\"m1\",\"session_id\":\"earendel-host\",$1}"
}

down() {
  for f in host engine; do [ -f "$R/$f.pid" ] && kill "$(cat "$R/$f.pid")" 2>/dev/null; done
  sleep 3; pgrep -f "$R/open-webui" >/dev/null && echo "open webui still running" || echo stopped
}

"$@"
