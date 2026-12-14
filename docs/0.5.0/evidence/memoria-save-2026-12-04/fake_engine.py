"""A loopback engine for the live check of «salva in memoria» and the memory card (1.30.0): lists one
local model, answers every chat with «Ok.», and logs for each request the tools offered and which
memo-NNNN marks its system message carries (never the whole prompt)."""
import json, re, sys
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
        system = next((m.get("content") or "" for m in req.get("messages") or [] if m.get("role") == "system"), "")
        tools = [t["function"]["name"] for t in req.get("tools") or []]
        print(f"chat tools={tools} system_marks={sorted(set(re.findall(r'memo-[0-9]+', system)))} proposal_note={'<memoria>' in system}", file=sys.stderr, flush=True)
        lines = json.dumps({"message": {"role": "assistant", "content": "Ok."}, "done": False}) + "\n" + \
            json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 2}) + "\n"
        self._send(lines, "application/x-ndjson")

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
