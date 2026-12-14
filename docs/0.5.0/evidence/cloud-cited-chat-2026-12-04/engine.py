"""Scripted engine for the cloud turn with a cited chat (stdlib only). Usage: python3 -I engine.py <port> <log>.
Lists three local models and one cloud model, answers every chat with a short text (no tool call), and
writes each /api/chat request whole (model, the cloud pass header, messages) to the log, one JSON line."""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, LOG = int(sys.argv[1]), sys.argv[2]
MODELS = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"]
CLOUD = "cloud/anthropic/claude-sonnet-5-5"

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, obj=None, raw=None):
        data = (raw if raw is not None else json.dumps(obj)).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
    def do_GET(self):
        if self.path.startswith("/api/tags"):
            return self.send({"models": [{"name": m, "model": m, "size": 1, "details": {}} for m in MODELS] + [{"name": CLOUD, "model": CLOUD, "size": 0, "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}}]})
        if self.path.startswith("/api/ps"):
            return self.send({"models": []})
        return self.send({})
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
        if self.path.startswith("/api/chat"):
            with open(LOG, "a") as f:
                f.write(json.dumps({"path": self.path, "model": body.get("model"), "pass": bool(self.headers.get("X-Earendel-Cloud")), "tools": [t.get("function", {}).get("name") for t in body.get("tools") or []], "messages": body.get("messages")}) + "\n")
            text = "Noted: PELICAN-4." if body.get("model") == CLOUD else "Noted."
            if body.get("stream") is False:
                return self.send({"model": body.get("model"), "message": {"role": "assistant", "content": text}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
            lines = json.dumps({"model": body.get("model"), "message": {"role": "assistant", "content": text}, "done": False}) + "\n" + json.dumps({"model": body.get("model"), "message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}) + "\n"
            return self.send(raw=lines)
        if self.path.startswith("/api/show"):
            return self.send({"capabilities": ["completion", "tools"], "model_info": {"general.context_length": 262144}})
        with open(LOG, "a") as f:
            f.write(json.dumps({"path": self.path, "model": body.get("model")}) + "\n")
        return self.send({})

ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
