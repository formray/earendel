"""Rerun a recorded request as a saved chat on the rig's b17 Open WebUI, as the page does:
create the chat with the question and an empty answer, send the completion with its ids, wait
for the answer to be saved, print the saved question and answer messages from webui.db."""
import json, sys, time, subprocess, urllib.request, sqlite3, uuid, os
REQ, TAG, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
R = "/private/tmp/claude-501/s/344057003687/scratchpad/e2e/oracle"
W = "/Users/user/Repos/Formray/earendel/.claude/worktrees/loving-bhaskara-62679e"
OW = "http://127.0.0.1:47522"
BIN = os.path.join(os.environ.get("CARGO_TARGET_DIR") or f"{W}/host/target", "debug")
token = subprocess.run([f"{BIN}/earendel-setup", "session-token"], env={"EARENDEL_ROOT": R, "PATH": "/usr/bin:/bin"}, capture_output=True, text=True).stdout.strip()
def api(method, path, body=None):
    req = urllib.request.Request(OW + path, method=method, data=None if body is None else json.dumps(body).encode(),
                                 headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()
body = json.load(open(REQ))
u, a = f"u-{TAG}", f"a-{TAG}"
now = int(time.time())
question = dict(body["user_message"], id=u, parentId=None, childrenIds=[a], timestamp=now, models=[body["model"]])
answer = {"id": a, "parentId": u, "childrenIds": [], "role": "assistant", "content": "", "model": body["model"], "modelName": body["model"], "modelIdx": 0, "timestamp": now, "done": False}
chat = {"id": "", "title": f"oracle {TAG}", "models": [body["model"]], "params": {}, "history": {"messages": {u: question, a: answer}, "currentId": a},
        "messages": [question, answer], "tags": [], "timestamp": now * 1000}
chat_id = json.loads(api("POST", "/api/v1/chats/new", {"chat": chat}))["id"]
body.update({"chat_id": chat_id, "id": a, "parent_id": None, "session_id": "oracle-socket"})
body["user_message"] = dict(body["user_message"], id=u)
raw = api("POST", "/api/chat/completions", body)
db = sqlite3.connect(f"file:{R}/open-webui/webui.db?mode=ro", uri=True)
for _ in range(60):
    saved = json.loads(db.execute("SELECT chat FROM chat WHERE id=?", (chat_id,)).fetchone()[0])
    m = saved["history"]["messages"].get(a, {})
    if m.get("done") or m.get("content"):
        break
    time.sleep(1)
rows = [dict(zip(["id", "role", "content", "files", "sources", "done"], r)) for r in
        db.execute("SELECT id, role, substr(content,1,200), files, sources, done FROM chat_message WHERE chat_id=?", (chat_id,))] if db.execute("SELECT count(*) FROM pragma_table_info('chat_message') WHERE name='sources'").fetchone()[0] else []
json.dump({"chat_id": chat_id, "completion_answer": raw.decode()[:2000], "history": {u: saved["history"]["messages"].get(u), a: m}, "chat_message_rows": rows}, open(OUT, "w"), indent=1, ensure_ascii=False)
print(chat_id, "sources" in m, len(m.get("sources") or []))
