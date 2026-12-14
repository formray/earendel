"""A loopback engine for the live check: the chat's turn gets one start_project call, everything else
a short text answer, so a real job starts and ends without a model."""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

asked = {"done": False}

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
            return self._send(200, json.dumps({"models": [{"name": n, "model": n} for n in ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"]]}))
        self._send(200, "{}")
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        req = json.loads(self.rfile.read(n) or b"{}")
        if not self.path.startswith("/api/chat"):
            return self._send(200, "{}")
        tools = [t.get("function", {}).get("name") for t in req.get("tools") or []]
        if "start_project" in tools and not asked["done"]:
            asked["done"] = True
            msg = {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project", "arguments": {"task": "hello script", "runtime": "python"}}}]}
        else:
            msg = {"role": "assistant", "content": "done"}
        sys.stderr.write(f"chat tools={tools[:4]} -> {'start_project' if msg.get('tool_calls') else 'text'}\n")
        if req.get("stream") is False:
            return self._send(200, json.dumps({"message": msg, "done": True, "done_reason": "stop"}))
        lines = json.dumps({"message": msg, "done": False}) + "\n" + json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}) + "\n"
        self._send(200, lines, "application/x-ndjson")

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
