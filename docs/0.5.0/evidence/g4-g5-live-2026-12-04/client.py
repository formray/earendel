"""G4/G5 live client. Usage: python3 -I client.py <host> <token_file> <out>"""
import json, os, sys, time, urllib.request, uuid
HOST, TOKEN, OUT = sys.argv[1], open(sys.argv[2]).read().strip(), sys.argv[3]
V1 = HOST + "/earendel/chat/v1"
os.makedirs(OUT, exist_ok=True)
def call(method, url, body=None):
    req = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(), method=method,
                                 headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read(); return r.status, (json.loads(raw) if raw[:1] in (b"{", b"[") else raw)
    except urllib.error.HTTPError as e:
        raw = e.read(); return e.code, raw
def send(conv, text):
    s, sent = call("POST", f"{V1}/conversations/{conv}/messages", {"client_message_id": uuid.uuid4().hex, "text": text, "attachments": []})
    assert s == 202, (s, sent); return sent["assistant"]["id"]
def wait(conv, mid, limit=180):
    t0 = time.time()
    while time.time() - t0 < limit:
        _, snap = call("GET", f"{V1}/conversations/{conv}")
        m = next(m for m in snap["messages"] if m["id"] == mid)
        if m["status"] not in ("running", "queued"): return m
        time.sleep(1)
    return None
report = {}
# 1. a job that delivers hello.py
s, conv = call("POST", f"{V1}/conversations", {"model": "qwen3.6:35b-coding"}); assert s == 201, conv
c1 = conv["id"]; mid = send(c1, "Write hello.py that prints hello and run it.")
seen_working = None
for _ in range(120):
    _, agents = call("GET", HOST + "/earendel/agents")
    rows = [j for j in agents.get("jobs", []) if j.get("chat_id") == c1]
    if rows and rows[0]["status"] == "working": seen_working = rows[0]; break
    time.sleep(0.25)
m = wait(c1, mid)
report["c1_status"] = m and m["status"]
_, jobs = call("GET", f"{V1}/jobs"); j1 = [j for j in jobs.get("jobs", jobs if isinstance(jobs, list) else []) if j["conversation_id"] == c1]
report["c1_job"] = j1 and {k: j1[-1].get(k) for k in ("id", "status", "project", "project_dir", "changes", "error")}
report["agents_while_working"] = seen_working
_, agents = call("GET", HOST + "/earendel/agents")
report["agents_after"] = [j for j in agents.get("jobs", []) if j.get("chat_id") == c1]
_, arts = call("GET", HOST + "/earendel/artifacts")
report["artifacts"] = [{k: a.get(k) for k in ("id", "relative", "kind", "project", "chat_id", "chat_title", "verification", "path")} for a in arts.get("artifacts", [])]
hello = next((a for a in arts.get("artifacts", []) if a["relative"] == "hello.py"), None)
if hello:
    s, body = call("GET", HOST + f"/earendel/artifacts/{hello['id']}/content"); report["content"] = (s, body.decode() if isinstance(body, bytes) else body)
# 2. a slow job stopped from the Agents board
s, conv = call("POST", f"{V1}/conversations", {"model": "qwen3.6:35b-coding"}); c2 = conv["id"]
mid2 = send(c2, "SLOW: write hello.py and run a long command.")
job2 = None
for _ in range(120):
    _, agents = call("GET", HOST + "/earendel/agents")
    rows = [j for j in agents.get("jobs", []) if j.get("chat_id") == c2 and j["status"] == "working" and (j.get("last_step") or {}).get("text", "").startswith("run_command")]
    if rows: job2 = rows[0]; break
    time.sleep(0.25)
report["c2_working_row"] = job2
if job2:
    report["c2_stop"] = call("POST", HOST + f"/earendel/agents/{job2['id']}/stop")
m2 = wait(c2, mid2, 120)
report["c2_status"] = m2 and m2["status"]
_, jobs = call("GET", f"{V1}/jobs"); j2 = [j for j in jobs.get("jobs", jobs if isinstance(jobs, list) else []) if j["conversation_id"] == c2]
report["c2_job_status"] = j2 and j2[-1]["status"]
_, agents = call("GET", HOST + "/earendel/agents")
report["c2_agents_after"] = [{k: j.get(k) for k in ("id", "status", "status_text", "summary")} for j in agents.get("jobs", []) if j.get("chat_id") == c2]
# 3. a job with a helper, the helper stopped from the board
s, conv = call("POST", f"{V1}/conversations", {"model": "qwen3.6:35b-coding"}); c3 = conv["id"]
mid3 = send(c3, "HELPER: write hello.py with a helper's look first.")
helper = None
for _ in range(160):
    _, agents = call("GET", HOST + "/earendel/agents")
    rows = [j for j in agents.get("jobs", []) if j.get("chat_id") == c3]
    if rows and rows[0].get("agents") and rows[0]["agents"][0]["status"] == "working": helper = rows[0]; break
    time.sleep(0.25)
report["c3_row_with_helper"] = helper
if helper:
    report["c3_helper_stop"] = call("POST", HOST + f"/earendel/agents/{helper['agents'][0]['id']}/stop")
m3 = wait(c3, mid3, 120)
report["c3_status"] = m3 and m3["status"]
_, agents = call("GET", HOST + "/earendel/agents")
report["c3_agents_after"] = [{"id": j["id"], "status": j["status"], "summary": j.get("summary"), "agents": [{k: a.get(k) for k in ("id", "role_text", "status", "status_text", "summary")} for a in j.get("agents", [])]} for j in agents.get("jobs", []) if j.get("chat_id") == c3]
json.dump(report, open(os.path.join(OUT, "report.json"), "w"), indent=1, ensure_ascii=False)
print(json.dumps({k: v for k, v in report.items() if k.startswith(("c3", "artifacts", "c1_status", "c2_status", "c2_stop"))}, indent=1, ensure_ascii=False)[:8000])
