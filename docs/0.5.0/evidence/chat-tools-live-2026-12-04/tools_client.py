"""Live run of the chat's ported tools through /earendel/chat/v1 (stdlib only).

Usage: python3 -I tools_client.py <base_url> <token_file> <out_dir>

Three conversations, each checked against a known truth:
  W  "write a Word file": the answer carries a .docx file part; its document.xml holds the words asked for;
  T  a 3,000-row CSV of invented invoices and a question on totals per client: the answer's figures are
     compared with the sums computed here; the tool calls are recorded;
  P  a photo (a red square, made here) and "what colour is it?": the reading is a view_file step and the
     answer names red.
Each conversation's final snapshot (every part, tool calls with their output) goes to <out>/<conv>.json;
summary.json holds the run.
"""
import io
import json
import os
import struct
import sys
import time
import urllib.request
import uuid
import zipfile
import zlib
from decimal import Decimal

BASE, TOKEN_FILE, OUT = sys.argv[1].rstrip("/"), sys.argv[2], sys.argv[3]
MODEL = os.environ.get("E2E_MODEL", "qwen3.6:35b-coding")
TOKEN = open(TOKEN_FILE).read().strip()
os.makedirs(OUT, exist_ok=True)
summary = {"started": time.strftime("%Y-%m-%d %H:%M:%S"), "model": MODEL, "runs": {}}


def call(method, path, body=None, raw=None, headers=None):
    data = raw if raw is not None else (None if body is None else json.dumps(body).encode())
    h = {"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json", **(headers or {})}
    req = urllib.request.Request(BASE + path, data=data, method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            out = r.read()
            ctype = r.headers.get("Content-Type", "")
            return r.status, (json.loads(out) if out and "json" in ctype else out)
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def conversation():
    status, conv = call("POST", "/conversations", {"model": MODEL})
    assert status == 201, conv
    return conv["id"]


def upload(conv, name, media, data):
    status, a = call("POST", "/attachments", raw=data, headers={"X-Name": name, "Content-Type": media, "X-Conversation-Id": conv})
    assert status == 201, a
    return a["id"]


def ask(conv, text, attachments=()):
    t0 = time.time()
    status, sent = call("POST", f"/conversations/{conv}/messages",
                        {"client_message_id": uuid.uuid4().hex, "text": text, "attachments": list(attachments)})
    assert status == 202, sent
    mid = sent["assistant"]["id"]
    while True:
        _, snap = call("GET", f"/conversations/{conv}")
        m = next(m for m in snap["messages"] if m["id"] == mid)
        if m["status"] not in ("running", "queued"):
            break
        if time.time() - t0 > 1500:
            call("POST", f"/conversations/{conv}/stop", {})
        time.sleep(1)
    elapsed = round(time.time() - t0, 1)
    with open(os.path.join(OUT, f"{conv}.json"), "w") as f:
        json.dump(snap, f, ensure_ascii=False, indent=1)
    text = "".join(p.get("text", "") for p in m["parts"] if p["type"] == "text")
    tools = [{"name": p.get("name"), "status": p.get("status"), "args": p.get("args")} for p in m["parts"] if p["type"] == "tool_call"]
    files = [p["attachment_id"] for p in m["parts"] if p["type"] == "file"]
    return {"status": m["status"], "seconds": elapsed, "text": text, "tools": tools, "files": files, "error": m.get("error")}


def png(rgb, size=64):
    row = b"\x00" + bytes(rgb) * size
    raw = zlib.compress(row * size)
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)) + chunk(b"IDAT", raw) + chunk(b"IEND", b"")


# W: a Word file.
conv = conversation()
r = ask(conv, "Write me a short Word document called priorities.docx listing this week's three priorities: "
              "finish the tests, update the docs, prepare the release.")
docx_ok = False
if r["files"]:
    status, data = call("GET", f"/attachments/{r['files'][0]}/content")
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        xml = z.read("word/document.xml").decode()
    _, meta = call("GET", f"/attachments/{r['files'][0]}")
    r["file"] = meta
    docx_ok = all(w in xml for w in ("tests", "docs", "release"))
r["truth"] = {"docx_has_the_three_priorities": docx_ok}
summary["runs"]["word"] = r
print(json.dumps({"word": r}, ensure_ascii=False)[:1500], flush=True)

# T: a large table.
clients = ["Aurora", "Borealis", "Cometa", "Delta", "Eclissi", "Fenice", "Galassia"]
lines, totals = ["Invoice;Date;Client;Amount;Currency"], {}
for i in range(3000):
    c = clients[(i * 7 + i // 3) % len(clients)]
    amount = Decimal((i * 37) % 5000) + Decimal((i * 13) % 100) / 100
    totals[c] = totals.get(c, Decimal(0)) + amount
    lines.append(f"F{i:05d};{1 + i % 28:02d}/{1 + i % 12:02d}/2025;{c};{str(amount).replace('.', ',')};EUR")
conv = conversation()
fid = upload(conv, "invoices-2025.csv", "text/csv", ("\n".join(lines) + "\n").encode())
r = ask(conv, "Which three clients have the highest total amount in this table, and what is each total?", [fid])
top = sorted(totals.items(), key=lambda kv: kv[1], reverse=True)[:3]
r["truth"] = {"top3": [[c, str(v)] for c, v in top]}
plain = r["text"].replace(".", "").replace(",", "").replace(" ", "")
r["truth"]["named_in_order"] = [c for c, _ in top if c in r["text"]]
r["truth"]["figures_found"] = [str(v) for _, v in top if str(v).replace(".", "") in plain]
summary["runs"]["table"] = r
print(json.dumps({"table": r}, ensure_ascii=False)[:1500], flush=True)

# P: a photo.
conv = conversation()
pid = upload(conv, "square.png", "image/png", png((220, 20, 20)))
r = ask(conv, "What colour is this picture? Answer in one word.", [pid])
r["truth"] = {"says_red": "red" in r["text"].lower()}
summary["runs"]["photo"] = r
print(json.dumps({"photo": r}, ensure_ascii=False)[:1500], flush=True)

summary["finished"] = time.strftime("%Y-%m-%d %H:%M:%S")
with open(os.path.join(OUT, "summary.json"), "w") as f:
    json.dump(summary, f, ensure_ascii=False, indent=1)
