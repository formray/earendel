"""A loopback engine for the live check of a temporary chat (1.39.0), from the one of 1.36.0: lists one local model;
when the system message carries a referenced chat (`resource-type="chat"`) it answers with the codes
it finds there, else that it sees no other chat. Logs the system message's last lines it saw, and whether the person's prompt («Speak plainly.») was in
it."""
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
        messages = req.get("messages") or []
        system = messages[0].get("content") or "" if messages and messages[0].get("role") == "system" else ""
        context = system.split("<context>\n", 1)[1] if 'resource-type="chat"' in system else ""
        codes = sorted(set(re.findall(r"[A-Z]{4}-\d+", context)))
        text = f"The other chat says: {', '.join(codes)} [1]." if context else "I see no other chat."
        tail = system[system.find("<context>"):] if context else "(no <context>)"
        print(f"--- the person's prompt in the system message: {'Speak plainly.' in system}", file=sys.stderr, flush=True)
        print(f"--- system message from <context>:\n{tail}\n--- answer: {text}", file=sys.stderr, flush=True)
        lines = json.dumps({"message": {"role": "assistant", "content": text}, "done": False}) + "\n" + \
            json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 2}) + "\n"
        self._send(lines, "application/x-ndjson")

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
