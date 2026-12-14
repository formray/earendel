"""Scripted engine for the cloud consent card live check (stdlib only), from cloud-v1-2026-12-04's.
Usage: python3 -I engine.py <port> <log>. Besides the chat it answers the engine's job hold
(`POST /earendel/cloud/job`: `{id: hold-N}`, or 409 with the reason after `POST /test/refuse
{"reason": …}`; `{"reason": null}` takes holds again) and its release, and logs both.
The reply depends on the tools offered: the chat model calls start_project once per conversation, the
job's tool loop writes hello.py, runs a command and finishes. A request whose text says SLOW runs
`sleep 30` instead, so the job can be stopped while it works."""
import json, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, LOG = int(sys.argv[1]), sys.argv[2]
steps, started, lock = {}, set(), threading.Lock()
holds, refuse = [0], [None]
MODELS = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"]
CLOUD = "cloud/anthropic/claude-sonnet-5-5"
NOTICE = "_Risposta da Claude Sonnet 5.5 (Anthropic): la conversazione è uscita dal Mac._\n\n"

def call(name, args):
    return {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": args}}]}

def reply_for(body):
    names = [t.get("function", {}).get("name") for t in body.get("tools") or []]
    text = json.dumps(body.get("messages", []))
    first_user = next((m.get("content", "") for m in body.get("messages", []) if m.get("role") == "user"), "")
    slow = "SLOW" in text
    if "start_project" in names:
        key = first_user[:200]
        with lock:
            if key not in started and not any(m.get("role") == "tool" for m in body.get("messages", [])):
                started.add(key)
                return call("start_project", {"task": "slow job" if slow else "hello", "runtime": "python"})
        return {"role": "assistant", "content": "The job ran; see its delivery above."}
    if "finish" not in names and "report" in names:
        # A helper (its tools have no finish): slow on its first answer, so it can be stopped.
        with lock:
            first = "helper" not in steps; steps["helper"] = 1
        if first:
            time.sleep(8)
        return {"role": "assistant", "content": "hello.py prints the greeting on line 1."}
    if "finish" in names:
        key = first_user[:200]
        with lock:
            n = steps.get(key, 0); steps[key] = n + 1
        if "HELPER" in first_user:
            n -= 1
            if n == -1:
                return call("delegate", {"task": "Find where hello.py prints its greeting.", "kind": "explore"})
        if n == 0 and "PAGE" in first_user:
            return call("write_file", {"path": "index.html", "content": "<!doctype html><html><head><title>N75 page</title></head><body><h1>Memory</h1></body></html>\n"})
        if n == 0:
            return call("write_file", {"path": "hello.py", "content": "print('hello from the v1 job')\n"})
        if n == 1:
            return call("run_command", {"command": "sleep 30" if slow else ("ls" if "PAGE" in first_user else "python3 hello.py")})
        return call("finish", {"summary": "Wrote hello.py and ran it."})
    return {"role": "assistant", "content": json.dumps({"goal": "Write hello.py", "summary": "Write hello.py that prints hello."})}

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, obj, ndjson=None):
        data = (ndjson if ndjson is not None else json.dumps(obj)).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
    def do_GET(self):
        if self.path.startswith("/api/tags"):
            return self.send({"models": [{"name": m, "model": m, "size": 1, "details": {}} for m in MODELS] + [{"name": CLOUD, "model": CLOUD, "size": 0, "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}}]})
        if self.path.startswith("/api/ps"):
            return self.send({"models": []})
        return self.send({})
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
        with open(LOG, "a") as f:
            f.write(json.dumps({"path": self.path, "model": body.get("model"), "pass": bool(self.headers.get("X-Earendel-Cloud")), "system": ((body.get("messages") or [{}])[0].get("content") or "")[:90], "tool_results": [m.get("content") for m in body.get("messages", []) if m.get("role") == "tool"], "tools": [t.get("function", {}).get("name") for t in body.get("tools") or []], "stream": body.get("stream")})[:1500] + "\n")
        if self.path.startswith("/test/refuse"):
            refuse[0] = body.get("reason")
            return self.send({})
        if self.path.startswith("/earendel/cloud/job/release"):
            with open(LOG, "a") as f: f.write(json.dumps({"release": body.get("id")}) + "\n")
            return self.send({})
        if self.path.startswith("/earendel/cloud/job"):
            if refuse[0]:
                with open(LOG, "a") as f: f.write(json.dumps({"hold_refused": body.get("model"), "reason": refuse[0]}) + "\n")
                data = json.dumps({"reason": refuse[0]}).encode()
                self.send_response(409); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
                return
            with lock:
                holds[0] += 1; hid = f"hold-{holds[0]}"
            with open(LOG, "a") as f: f.write(json.dumps({"hold": hid, "model": body.get("model"), "admin": self.headers.get("Authorization", "")[:13]}) + "\n")
            return self.send({"id": hid, "estimate_usd": 0.12})
        if self.path.startswith("/api/chat"):
            msg = reply_for(body)
            with open(LOG, "a") as f: f.write("  -> " + json.dumps(msg)[:200] + "\n")
            if body.get("stream") is False:
                return self.send({"model": body.get("model"), "message": msg, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
            lines = (json.dumps({"model": body.get("model"), "message": {"role": "assistant", "content": NOTICE}, "done": False}) + "\n" if body.get("model") == CLOUD else "") + json.dumps({"model": body.get("model"), "message": msg, "done": False}) + "\n" + json.dumps({"model": body.get("model"), "message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}) + "\n"
            return self.send(None, lines)
        if self.path.startswith("/api/show"):
            return self.send({"capabilities": ["completion", "tools"], "model_info": {"general.context_length": 262144}})
        return self.send({})

ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
