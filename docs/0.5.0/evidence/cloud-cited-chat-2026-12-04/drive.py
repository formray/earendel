"""Drives a cloud turn whose question cites another chat, over HTTP, against the isolated host (stdlib only).
Usage: python3 -I drive.py <host base> <session token> <engine log>. Prints what was sent and checks it."""
import json, sys, time, urllib.request, urllib.error

HOST, TOKEN, LOG = sys.argv[1:4]
V1 = HOST + "/earendel/chat/v1"
CLOUD = "cloud/anthropic/claude-sonnet-5-5"
failures = []

def req(method, url, body=None):
    r = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(), method=method)
    r.add_header("Content-Type", "application/json"); r.add_header("Authorization", "Bearer " + TOKEN)
    try:
        with urllib.request.urlopen(r, timeout=30) as resp:
            raw = resp.read(); return resp.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        raw = e.read(); return e.code, (json.loads(raw) if raw else None)

def chats():
    with open(LOG) as f:
        return [json.loads(l) for l in f if '"messages"' in l]

def check(ok, what):
    print(("   ok   " if ok else "   FAIL ") + what)
    if not ok: failures.append(what)

def ask(conv, cid, text, **extra):
    n0 = len(chats())
    s, sent = req("POST", f"{V1}/conversations/{conv}/messages", {"client_message_id": cid, "text": text, "attachments": [], "references": [], **extra})
    assert s == 202, (s, sent)
    mid = sent["assistant"]["id"]
    for _ in range(600):
        snap = req("GET", f"{V1}/conversations/{conv}")[1]
        m = next(m for m in snap["messages"] if m["id"] == mid)
        if m["status"] not in ("running", "queued"):
            return m, snap, chats()[n0:]
        time.sleep(0.2)
    raise SystemExit("the turn did not end")

print("== 1. A local chat to cite")
s, a = req("POST", f"{V1}/conversations", {"model": "qwen3.5:9b"}); a = a["id"]
m, snap, _ = ask(a, "a1", "Remember this: the launch code is PELICAN-4.")
title = snap["conversation"]["title"]
print(f"   chat {a} title={title!r} answer={m['status']}")

print("== 2. A cloud chat whose question cites it")
s, b = req("POST", f"{V1}/conversations", {"model": CLOUD}); b = b["id"]
m, snap, calls = ask(b, "b1", "What is the launch code in that chat?", references=[{"conversation_id": a}])
cloud = [c for c in calls if c["model"] == CLOUD]
print(f"   answer status={m['status']} chat requests={[(c['model'], c['pass']) for c in calls]}")
check(len(cloud) >= 1, "the turn reached the cloud model through the engine")
if cloud:
    c = cloud[0]
    system = c["messages"][0]["content"]
    user = [x for x in c["messages"] if x["role"] == "user"][-1]["content"]
    print("   system tail:", json.dumps(system[-420:]))
    print("   user:", json.dumps(user))
    check(c["pass"], "sent with the engine's cloud pass header")
    check(f'<source id="1" name="{title}" resource-type="chat" resource-id="{a}">' in system, "the cited chat is <source id=\"1\"> of the RAG template")
    check("PELICAN-4" in system.split("### Task:")[-1], "its text is in the template")
    check(user.startswith(f'<attached_files>\n<file type="chat" id="{a}" name="{title}"/>\n</attached_files>\n\n'), "the question opens with b17's list of what it carries")
    check("What is the launch code in that chat?" in user, "then the person's words")
parts = [p for p in m["parts"] if p["type"] == "sources"]
check(parts and parts[0]["sources"] == [{"index": 1, "kind": "chat", "conversation_id": a, "title": title}], f"the answer's [1] names the chat: {parts}")
check(not [x for x in snap.get("approvals", []) if x["kind"] == "cloud_consent"], "no consent card: a chat turn, not a project (cloud-models.md §5 rule 3)")
check(m["status"] == "complete", "the answer completed")

print("== 3. A later cloud turn of the branch reads it again")
m2, snap2, calls2 = ask(b, "b2", "And again?")
cloud2 = [c for c in calls2 if c["model"] == CLOUD]
check(bool(cloud2) and f'resource-id="{a}"' in cloud2[0]["messages"][0]["content"], "the chat is still a source of the template")
print("RESULT", "all ok" if not failures else f"{len(failures)} failed: {failures}")
