import json, sys, threading, time, urllib.request, uuid
BASE, TOKEN, OUT = sys.argv[1], open(sys.argv[2]).read().strip(), sys.argv[3]
V1 = BASE + "/earendel/chat/v1"
def call(m, url, body=None):
    req = urllib.request.Request(url, method=m, data=json.dumps(body).encode() if body is not None else None,
        headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r: return r.status, json.loads(r.read() or b"null")
lines = []
def read(path, tag):
    req = urllib.request.Request(V1 + path, headers={"Authorization": f"Bearer {TOKEN}", "Accept": "text/event-stream"})
    r = urllib.request.urlopen(req, timeout=60)
    t0 = time.monotonic()
    while True:
        l = r.readline()
        if not l: break
        l = l.decode().rstrip("\n")
        if l: lines.append((round(time.monotonic() - t0, 3), tag, l[:90]))
_, conv = call("POST", f"{V1}/conversations", {"model": "qwen3.6:35b-coding"})
c = conv["id"]
for p, t in (("/stream", "app"), (f"/conversations/{c}/stream", "conv")):
    threading.Thread(target=read, args=(p, t), daemon=True).start()
time.sleep(5)
call("POST", f"{V1}/conversations/{c}/messages", {"client_message_id": uuid.uuid4().hex, "text": "What is a monad, in one sentence?", "attachments": []})
time.sleep(8)
json.dump(lines, open(OUT, "w"), indent=0)
for x in lines: print(*x)
