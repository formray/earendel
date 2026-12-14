"""N7.5 live client: a v1 page job's delivery.open_url serves the page. Usage: client.py <host> <token_file> <out.json>"""
import json, sys, time, urllib.request, uuid
HOST, TOKEN, OUT = sys.argv[1], open(sys.argv[2]).read().strip(), sys.argv[3]
V1 = HOST + "/earendel/chat/v1"
def call(method, url, body=None, auth=True):
    h = {"Content-Type": "application/json"}
    if auth: h["Authorization"] = f"Bearer {TOKEN}"
    req = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(), method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read(); return r.status, (json.loads(raw) if raw[:1] in (b"{", b"[") else raw.decode(errors="replace"))
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode(errors="replace")
report = {}
s, conv = call("POST", f"{V1}/conversations", {"model": "qwen3.6:35b-coding"}); c = conv["id"]
s, sent = call("POST", f"{V1}/conversations/{c}/messages", {"client_message_id": uuid.uuid4().hex, "text": "Make a PAGE with a memory card game.", "attachments": []})
mid = sent["assistant"]["id"]
for _ in range(180):
    _, snap = call("GET", f"{V1}/conversations/{c}")
    m = next(m for m in snap["messages"] if m["id"] == mid)
    if m["status"] not in ("running", "queued"): break
    time.sleep(1)
_, jobs = call("GET", f"{V1}/jobs")
job = [j for j in (jobs.get("jobs") if isinstance(jobs, dict) else jobs) if j["conversation_id"] == c][-1]
d = job.get("delivery") or {}
report["status"], report["open_url"] = job["status"], d.get("open_url")
s, live = call("POST", HOST + d["open_url"]) if d.get("open_url") else (None, None)
report["live"] = (s, live)
if s == 200:
    page = urllib.request.urlopen(live["url"], timeout=10).read().decode()
    report["page_title_ok"] = "<title>N75 page</title>" in page
    report["stop"] = call("POST", HOST + "/earendel/artifacts/live/stop")
json.dump(report, open(OUT, "w"), indent=1); print(json.dumps(report, indent=1))
