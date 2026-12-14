"""Upload files to the rig's b17 Open WebUI as the page does, wait until processed, and write a
completion request (request-5.json's shape) carrying them. argv: out.json file [file...];
a name prefixed with 'pending:' is set back to status pending in the rig's own webui.db after
processing, as a file whose index is still being built. QUESTION in the environment: the question.
Used for the saved cases of FILES.md and case 24 (case24.sh)."""
import json, sys, time, subprocess, urllib.request, sqlite3, uuid, os
R = "/private/tmp/claude-501/s/344057003687/scratchpad/e2e/oracle"
W = "/Users/user/Repos/Formray/earendel/.claude/worktrees/loving-bhaskara-62679e"
OW = "http://127.0.0.1:47522"
BIN = os.path.join(os.environ.get("CARGO_TARGET_DIR") or f"{W}/host/target", "debug")
token = subprocess.run([f"{BIN}/earendel-setup", "session-token"], env={"EARENDEL_ROOT": R, "PATH": "/usr/bin:/bin"}, capture_output=True, text=True).stdout.strip()
def get(path):
    req = urllib.request.Request(OW + path, headers={"Authorization": f"Bearer {token}"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())
out, specs = sys.argv[1], sys.argv[2:]
items = []
for n, spec in enumerate(specs, 1):
    pending = spec.startswith("pending:")
    path = spec.removeprefix("pending:")
    up = json.loads(subprocess.run(["curl", "-s", "-H", f"Authorization: Bearer {token}", "-F", f"file=@{path}", f"{OW}/api/v1/files/"], capture_output=True, text=True).stdout)
    fid = up["id"]
    for _ in range(240):
        f = get(f"/api/v1/files/{fid}")
        if (f.get("data") or {}).get("status") in ("completed", "failed"):
            break
        time.sleep(1)
    if pending:
        db = sqlite3.connect(f"{R}/open-webui/webui.db")
        data = json.loads(db.execute("SELECT data FROM file WHERE id=?", (fid,)).fetchone()[0])
        data["status"] = "pending"
        db.execute("UPDATE file SET data=? WHERE id=?", (json.dumps(data), fid)); db.commit(); db.close()
        f = get(f"/api/v1/files/{fid}")
    print(os.path.basename(path), fid, f["data"].get("status"), len(f["data"].get("content") or ""))
    items.append({"type": "file", "file": f, "id": fid, "url": fid, "name": os.path.basename(path), "collection_name": f"file-{fid}",
                  "status": "uploaded", "size": os.path.getsize(path), "error": "", "itemId": f"item-{n}"})
body = json.load(open(f"{W}/docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/request-5.json"))
if os.environ.get("QUESTION"):  # another question than case 5's
    q = os.environ["QUESTION"]
    body["messages"] = [{"role": "user", "content": q}]
    body["user_message"] = dict(body["user_message"], content=q)
body["files"] = items
body["user_message"]["files"] = [{k: v for k, v in i.items()} for i in items]
json.dump(body, open(out, "w"), ensure_ascii=False)
