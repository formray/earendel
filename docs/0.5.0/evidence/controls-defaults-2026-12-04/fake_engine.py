"""A loopback engine for the live check of the person's Controls defaults (1.33.0): lists one local
model and logs, for each chat request, what follows the date line's «Coming days» in the system
message (the person's or the chat's prompt, when there is one) and the request's `options`. It
answers with the word a system message asks for in «Rispondi solo: WORD.», else «Ok.», so a prompt
that reaches the model changes the answer."""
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
        m = re.search(r"Coming days:[^\n]*", system)
        after = system[m.end():] if m else system[-200:]
        asked = re.search(r"Rispondi solo: ([^.\s]+)\.", system)
        answer = asked.group(1) if asked else "Ok."
        print(f"chat after_date={after!r} options={json.dumps(req.get('options'), sort_keys=True)} answer={answer!r}", file=sys.stderr, flush=True)
        lines = json.dumps({"message": {"role": "assistant", "content": answer}, "done": False}) + "\n" + \
            json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 2}) + "\n"
        self._send(lines, "application/x-ndjson")

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
