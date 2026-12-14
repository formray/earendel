"""Live end-to-end run of /earendel/chat/v1 as a client would drive it (stdlib only).

Usage: python3 -I client.py <base_url> <token_file> <out_dir>

Turns, in one conversation:
  A  a plain chat question;
  B  a project request (a job); once the job runs, a correction is sent; every approval card is
     answered "allow" through POST /approvals/{id}; waits for the delivery;
  C  a second project request in the same conversation; Stop is pressed while its job runs.
Every event of the conversation stream is written to events.jsonl; summary.json holds what the
run observed (times, statuses, cards, the delivery's facts).
"""
import json
import os
import sys
import threading
import time
import urllib.request
import uuid

BASE, TOKEN_FILE, OUT = sys.argv[1].rstrip("/"), sys.argv[2], sys.argv[3]
MODEL = os.environ.get("E2E_MODEL", "qwen3.6:35b-coding")
TOKEN = open(TOKEN_FILE).read().strip()
os.makedirs(OUT, exist_ok=True)
events, cond = [], threading.Condition()
summary = {"started": time.strftime("%Y-%m-%d %H:%M:%S"), "model": MODEL, "cards": [], "steps": []}
t0 = time.time()


def log(what, **kw):
    row = {"t": round(time.time() - t0, 1), "what": what, **kw}
    summary["steps"].append(row)
    print(json.dumps(row, ensure_ascii=False), flush=True)


def call(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(BASE + path, data=data, method=method,
                                 headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read()
            return r.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def stream(conv):
    req = urllib.request.Request(f"{BASE}/conversations/{conv}/stream?after=0",
                                 headers={"Authorization": f"Bearer {TOKEN}"})
    with urllib.request.urlopen(req, timeout=3600) as r, open(os.path.join(OUT, "events.jsonl"), "a") as f:
        kind = None
        for raw in r:
            line = raw.decode().rstrip("\n")
            if line.startswith("event: "):
                kind = line[7:]
            elif line.startswith("data: "):
                ev = json.loads(line[6:])
                ev.setdefault("type", kind)
                f.write(json.dumps(ev, ensure_ascii=False) + "\n")
                f.flush()
                with cond:
                    events.append(ev)
                    cond.notify_all()
                if ev["type"] == "approval.requested":
                    threading.Thread(target=answer, args=(ev["data"],), daemon=True).start()


def answer(card):
    status, out = call("POST", f"/approvals/{card['id']}", {"answer_id": uuid.uuid4().hex, "allow": True})
    row = {"id": card["id"], "kind": card.get("kind"), "ask": card.get("ask"), "answered": status,
           "status": (out or {}).get("status")}
    summary["cards"].append(row)
    log("approval answered", **row)


def wait_for(pred, timeout, start=0):
    end = time.time() + timeout
    with cond:
        while True:
            for ev in events[start:]:
                if pred(ev):
                    return ev
            left = end - time.time()
            if left <= 0:
                return None
            cond.wait(left)


def send(conv, text):
    status, out = call("POST", f"/conversations/{conv}/messages",
                       {"client_message_id": uuid.uuid4().hex, "text": text, "model": MODEL})
    assert status == 202, (status, out)
    return out


def text_of(msg):
    return "".join(p.get("text", "") for p in msg["parts"] if p["type"] == "text")


def main():
    log("system", reply=call("GET", "/system")[1])
    status, conv = call("POST", "/conversations", {"title": "E2E live", "model": MODEL})
    assert status == 201, (status, conv)
    conv = conv["id"]
    threading.Thread(target=stream, args=(conv,), daemon=True).start()

    # A: a plain question.
    mark = len(events)
    a = send(conv, "In one word: what is the capital of Portugal?")["assistant"]["id"]
    fin = wait_for(lambda e: e["type"] == "turn.finished" and e["data"]["message_id"] == a, 600, mark)
    snap = call("GET", f"/conversations/{conv}")[1]
    said = next(m for m in snap["messages"] if m["id"] == a)
    log("A finished", status=fin and fin["data"]["status"], text=text_of(said)[:200])

    # B: a project, a correction while it runs, cards answered, a delivery.
    mark = len(events)
    b = send(conv, "Make me a small Python command-line tool, wordcount.py, that prints how many words a "
                   "text file has (the path is its argument). Add a pytest test and run it.")["assistant"]["id"]
    job = wait_for(lambda e: e["type"] == "job.started", 900, mark)
    log("B job started", job=job and job["data"]["id"], project=job and job["data"].get("project_dir"))
    time.sleep(20)
    corr = send(conv, "Also add a --lines option that prints the number of lines instead.")
    got = wait_for(lambda e: e["type"] == "job.correction_received", 300, mark)
    log("B correction", user=corr["user"]["id"], received=got and got["data"])
    fin_job = wait_for(lambda e: e["type"] == "job.finished" and job and e["data"]["id"] == job["data"]["id"], 7200, mark)
    fin = wait_for(lambda e: e["type"] == "turn.finished" and e["data"]["message_id"] == b, 1200, mark)
    if fin_job:
        d = fin_job["data"]
        log("B job finished", status=d["status"], delivery=d.get("delivery"))
    log("B turn finished", status=fin and fin["data"]["status"])
    # The correction's own message: answered by the job (no separate turn) or queued after it.
    fin_corr = wait_for(lambda e: e["type"] == "turn.finished" and e["data"]["message_id"] == corr["assistant"]["id"], 1800, mark)
    log("B correction turn", status=fin_corr and fin_corr["data"]["status"])

    # C: a second project in the same conversation, stopped while its job runs.
    mark = len(events)
    c = send(conv, "Now add a README.md to the project that explains how to use the tool.")["assistant"]["id"]
    job = wait_for(lambda e: e["type"] == "job.started", 900, mark)
    log("C job started", job=job and job["data"]["id"], project=job and job["data"].get("project_dir"))
    time.sleep(15)
    stop_at = time.time()
    log("C stop", reply=call("POST", f"/conversations/{conv}/stop", {})[1])
    fin_job = wait_for(lambda e: e["type"] == "job.finished" and job and e["data"]["id"] == job["data"]["id"], 300, mark)
    fin = wait_for(lambda e: e["type"] == "turn.finished" and e["data"]["message_id"] == c, 300, mark)
    log("C finished", job=fin_job and fin_job["data"]["status"], turn=fin and fin["data"]["status"],
        seconds_after_stop=round(time.time() - stop_at, 1))

    snap = call("GET", f"/conversations/{conv}")[1]
    summary["messages"] = [{"id": m["id"], "role": m["role"], "status": m["status"],
                            "parts": [p["type"] for p in m["parts"]], "text": text_of(m)[:300]} for m in snap["messages"]]
    summary["jobs"] = [{"id": j["id"], "status": j["status"], "project_dir": j.get("project_dir")} for j in snap["jobs"]]
    seqs = [e["seq"] for e in events if "seq" in e]
    summary["events"] = {"count": len(seqs), "gap_free": seqs == list(range(seqs[0], seqs[0] + len(seqs))) if seqs else None,
                         "types": sorted({e["type"] for e in events})}
    summary["seconds"] = round(time.time() - t0, 1)
    json.dump(summary, open(os.path.join(OUT, "summary.json"), "w"), indent=2, ensure_ascii=False)
    log("done", seconds=summary["seconds"])


main()
