"""A loopback engine for the live checks of Memoria in the turn (1.24.2) and of its per-chat switch (1.25.0): lists a local model and a cloud one, answers
every chat with a short text, and logs for each request the model and whether its system message carries
the person's confirmed entry and the proposal, never the whole prompt."""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CLOUD = "cloud/anthropic/claude-sonnet-5-5"

class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def _send(self, code, body, ctype="application/json"):
        data = body.encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def do_GET(self):
        if self.path.startswith("/api/tags"):
            models = [{"name": n, "model": n, "details": {"format": "gguf"}} for n in ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"]]
            models.append({"name": CLOUD, "model": CLOUD, "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}})
            return self._send(200, json.dumps({"models": models}))
        self._send(200, "{}")
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        req = json.loads(self.rfile.read(n) or b"{}")
        if not self.path.startswith("/api/chat"):
            return self._send(200, "{}")
        users = [m for m in req.get("messages") or [] if m.get("role") == "user"]
        last = users[-1]["content"] if users else ""
        system = (req.get("messages") or [{}])[0].get("content", "")
        carried = {"memo-5521 in the system message": "memo-5521" in system, "memo-0000 (a proposal) in it": "memo-0000" in system}
        sys.stderr.write(f"chat model={req.get('model')} pass={'yes' if self.headers.get('x-earendel-cloud') else 'no'} carried={json.dumps(carried)}\n")
        msg = {"role": "assistant", "content": "done"}
        lines = ""
        if str(req.get("model", "")).startswith("cloud/"):
            # The engine's gate opens a cloud answer with its notice, as the real one does.
            lines += json.dumps({"message": {"role": "assistant", "content": "_Answer from Claude Sonnet 5.5 (Anthropic): the conversation left the Mac._\n\n"}, "done": False}) + "\n"
        lines += json.dumps({"message": msg, "done": False}) + "\n" + json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}) + "\n"
        self._send(200, lines, "application/x-ndjson")

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
