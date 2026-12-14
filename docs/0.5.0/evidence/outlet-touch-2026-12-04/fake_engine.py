"""A loopback engine for the live check of the answer's last step (1.32.0) and of which PATCH fields
touch a chat (1.32.1): lists one local model; to «18 più 30» it answers a wrong sum, to «Ricorda»
it claims a save it cannot make, to anything else «Ok.». Logs the last user words it saw."""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def _send(self, body, ctype="application/json"):
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def do_GET(self):
        if self.path.startswith("/api/tags"):
            return self._send(json.dumps({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf"}}]}))
        self._send("{}")
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        req = json.loads(self.rfile.read(n) or b"{}")
        if not self.path.startswith("/api/chat"):
            return self._send("{}")
        last = next((m.get("content") or "" for m in reversed(req.get("messages") or []) if m.get("role") == "user"), "")
        if "18 più 30" in last:
            text = "Fa 50."
        elif last.startswith("Ricorda"):
            text = "Ho salvato in memoria che bevi il tè verde."
        else:
            text = "Ok."
        print(f"chat last_user={last[:60]!r} -> {text!r}", file=sys.stderr, flush=True)
        lines = json.dumps({"message": {"role": "assistant", "content": text}, "done": False}) + "\n" + \
            json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 2}) + "\n"
        self._send(lines, "application/x-ndjson")

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
