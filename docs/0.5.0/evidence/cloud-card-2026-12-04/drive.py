"""Drives the cloud consent card cases over HTTP against the isolated host (stdlib only).
Usage: python3 -I drive.py <host base> <session token> <engine base> <engine log>. Prints what each case did."""
import json, sys, time, urllib.request, urllib.error

HOST, TOKEN, ENGINE, LOG = sys.argv[1:5]
V1 = HOST + "/earendel/chat/v1"
CLOUD = "cloud/anthropic/claude-sonnet-5-5"

def req(method, url, body=None, auth=True):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(url, data=data, method=method)
    r.add_header("Content-Type", "application/json")
    if auth:
        r.add_header("Authorization", "Bearer " + TOKEN)
    try:
        with urllib.request.urlopen(r, timeout=30) as resp:
            raw = resp.read()
            return resp.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read()
        return e.code, (json.loads(raw) if raw else None)

def log_lines():
    with open(LOG) as f:
        return [json.loads(l) for l in f if l.startswith("{")]

def snap(conv):
    return req("GET", f"{V1}/conversations/{conv}")[1]

def message(conv, mid):
    return next(m for m in snap(conv)["messages"] if m["id"] == mid)

def wait_card(conv, mid, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        s = snap(conv)
        cards = [a for a in s["approvals"] if a["kind"] == "cloud_consent"]
        if cards:
            return cards[0]
        m = next(m for m in s["messages"] if m["id"] == mid)
        if m["status"] not in ("running", "queued"):
            return None
        time.sleep(0.2)
    return None

def wait_end(conv, mid, timeout=300):
    end = time.time() + timeout
    while time.time() < end:
        m = message(conv, mid)
        if m["status"] not in ("running", "queued"):
            return m
        time.sleep(0.5)
    raise SystemExit(f"turn {mid} did not end")

def texts(m):
    return "".join(p["text"] for p in m["parts"] if p["type"] == "text")

def jobs(m):
    return [p for p in m["parts"] if p["type"] == "job"]

def engine_since(n):
    lines = log_lines()[n:]
    holds = [l for l in lines if "hold" in l]
    refused = [l for l in lines if "hold_refused" in l]
    releases = [l for l in lines if "release" in l]
    calls = [l for l in lines if l.get("path", "").startswith("/api/chat")]
    job_models = sorted({l["model"] for l in calls if "start_project" not in l["tools"]})
    return holds, refused, releases, job_models

def start(text, cmid, **conv):
    s, c = req("POST", f"{V1}/conversations", {"model": CLOUD, **conv})
    assert s == 201, (s, c)
    s, sent = req("POST", f"{V1}/conversations/{c['id']}/messages", {"client_message_id": cmid, "text": text})
    assert s == 202, (s, sent)
    return c["id"], sent["assistant"]["id"]

def report(name, conv, mid, n0, card_seen, extra=""):
    m = wait_end(conv, mid)
    holds, refused, releases, models = engine_since(n0)
    print(f"== {name}")
    print(f"   card: {card_seen}")
    print(f"   answer: status={m['status']} jobs={[(j.get('status'), j['job_id'][:8]) for j in jobs(m)]}")
    print(f"   text: {texts(m)!r}")
    print(f"   engine: holds={[h['hold'] + ' ' + h['model'] for h in holds]} refused={[r['reason'] for r in refused]} releases={[r['release'] for r in releases]} job models={models}")
    if extra:
        print(f"   {extra}")
    return m

def answer(card, allow, aid):
    s, _ = req("POST", f"{V1}/approvals/{card['id']}", {"answer_id": aid, "allow": allow})
    return s

def card_line(card, n0):
    holds, _, _, models = engine_since(n0)
    return f"kind={card['kind']} status={card['status']} text={card['text']!r} | before the answer: holds={len(holds)} job calls={len(models)}"

# 1. Consenti on a new project.
n0 = len(log_lines())
conv, mid = start("C1: write a small Python program that prints hello.", "c1")
card = wait_card(conv, mid)
time.sleep(1)
line = card_line(card, n0)
status = answer(card, True, "a1")
report("1. Consenti (new project)", conv, mid, n0, line + f" | POST /approvals -> {status}")

# 2. No.
n0 = len(log_lines())
conv, mid = start("C2: write a small Python program that prints hello.", "c2")
card = wait_card(conv, mid)
line = card_line(card, n0)
status = answer(card, False, "a2")
report("2. No", conv, mid, n0, line + f" | POST /approvals -> {status}")

# 3. Lasting consent given in Projects (the route the Projects window calls): no card.
s, rows = req("GET", HOST + "/earendel/cloud/projects")
first = rows["projects"][0] if isinstance(rows, dict) and rows.get("projects") else (rows[0] if isinstance(rows, list) and rows else None)
print(f"== Projects before: {s} {json.dumps(rows)[:400]}")
s, given = req("POST", HOST + "/earendel/cloud/projects", {"project": first["project"], "allow": True})
print(f"   POST /earendel/cloud/projects allow -> {s} {given}")
owner = first["folder"].rstrip("/").split("/")[-2]
n0 = len(log_lines())
conv, mid = start("C3: write a small Python program that prints hello.", "c3", project=f"{owner}/{first['project']}")
card = wait_card(conv, mid, timeout=20)
report("3. Lasting consent, no card", conv, mid, n0, "none" if card is None else card_line(card, n0), f"approvals in the snapshot: {len(snap(conv)['approvals'])}")

# 4. Allowed, but the engine refuses the hold.
req("POST", ENGINE + "/test/refuse", {"reason": "Budget cloud di oggi esaurito"}, auth=False)
n0 = len(log_lines())
conv, mid = start("C4: write a small Python program that prints hello.", "c4")
card = wait_card(conv, mid)
line = card_line(card, n0)
status = answer(card, True, "a4")
report("4. Consenti, hold refused", conv, mid, n0, line + f" | POST /approvals -> {status}")
req("POST", ENGINE + "/test/refuse", {"reason": None}, auth=False)

# 5. A temporary chat: the card lives in the chat held in memory; nothing is listed.
n0 = len(log_lines())
conv, mid = start("C5: write a small Python program that prints hello.", "c5", temporary=True)
card = wait_card(conv, mid)
line = card_line(card, n0)
status = answer(card, True, "a5")
s, listed = req("GET", f"{V1}/conversations")
ids = [c["id"] for c in (listed.get("conversations") if isinstance(listed, dict) else listed)]
report("5. Temporary chat, Consenti", conv, mid, n0, f"id={conv} " + line + f" | POST /approvals -> {status}", f"listed in GET /conversations: {conv in ids}")

# 6. The card left to expire (approval_minutes at its shortest, 2).
s, settings = req("PATCH", f"{V1}/arc-settings", {"approval_minutes": 2})
print(f"== PATCH /arc-settings approval_minutes=2 -> {s} {settings and settings.get('approval_minutes')}")
n0 = len(log_lines())
t0 = time.time()
conv, mid = start("C6: write a small Python program that prints hello.", "c6")
card = wait_card(conv, mid)
line = card_line(card, n0) + f" | expires in {(card['expires_at'] - card['created_at']) / 1000:.0f} s"
m = report("6. Card left to expire", conv, mid, n0, line)
after = next(a for a in snap(conv)["approvals"] + [card] if a["id"] == card["id"])
s, one = req("GET", f"{V1}/approvals/{card['id']}")
print(f"   ended after {time.time() - t0:.0f} s; GET /approvals/{{id}} -> {s} status={(one or {}).get('status')}")
