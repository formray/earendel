#!/bin/bash
# After the chat's page job: the one projects list and its actions with the chat's session.
R=$1; OUT=$2; T=$(cat $R/support/chat/session-token); W=0f0e0d0c-0b0a-4908-8706-050403020100
B=http://127.0.0.1:47411/earendel/projects
c() { local m=$1 p=$2 d=$3; if [ -n "$d" ]; then curl -s -o /private/tmp/claude-501/s/382723827575/scratchpad/e2e/proj/.b -w "%{http_code}" -X $m -H "Authorization: Bearer $T" -H "X-Earendel-Window: $W" -H "Content-Type: application/json" --data "$d" "$B$p"; else curl -s -o /private/tmp/claude-501/s/382723827575/scratchpad/e2e/proj/.b -w "%{http_code}" -X $m -H "Authorization: Bearer $T" -H "X-Earendel-Window: $W" "$B$p"; fi; echo " $m $p $d"; cat /private/tmp/claude-501/s/382723827575/scratchpad/e2e/proj/.b; echo; }
{
c GET ""
ID=$(curl -s -H "Authorization: Bearer $T" -H "X-Earendel-Window: $W" $B | python3 -c 'import sys,json; print([p["project_id"] for p in json.load(sys.stdin)["projects"] if p["project_id"].startswith("chat/")][0])')
c GET /choices
c POST /recipe "{\"project_id\":\"$ID\"}"
c POST /data/inspect "{\"project_id\":\"$ID\"}"
c POST /review "{\"project_id\":\"$ID\"}"
c POST /preview "{\"project_id\":\"$ID\"}"
c POST /preview/stop "{}"
c POST /recipe '{"project_id":"chat/made-up-123456"}'
c POST /recipe '{"project_id":"chat/../chat/x"}'
} > $OUT 2>&1
