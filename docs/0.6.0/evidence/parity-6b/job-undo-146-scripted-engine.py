"""A scripted engine for G2's live check: no model. The chat's turn asks start_project; a job writes
files by a fixed script chosen from its request; every other call gets a short answer."""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODELS = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding", "qwen3-embedding:4b"]

PAGE = [
    ("write_file", {"path": "index.html", "content": "<!doctype html>\n<title>Demo</title>\n<p>Hello</p>\n<script src=\"app.js\"></script>\n"}),
    ("write_file", {"path": "app.js", "content": "export const n = 1;\nconsole.log(n);\n"}),
    ("finish", {"summary": "Made index.html and app.js."}),
]
NOTES = [
    ("write_file", {"path": "notes.md", "content": "# Notes\n\nA page that says hello.\n"}),
    ("apply_edit", {"path": "index.html", "old": "<p>Hello</p>", "new": "<p>Hello again</p>"}),
    ("finish", {"summary": "Added notes.md and changed the greeting."}),
]


def call(name, args):
    return {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": args}}]}


def text_of(messages, role):
    return " ".join(str(m.get("content", "")) for m in messages if m.get("role") == role)


def reply(body):
    tools = [t.get("function", {}).get("name") for t in body.get("tools") or []]
    messages = body.get("messages") or []
    if "start_project" in tools:
        if messages and messages[-1].get("role") == "tool":
            return {"role": "assistant", "content": "Done: the job has finished."}
        users = [m for m in messages if m.get("role") == "user"]
        last = str(users[-1].get("content", "")) if users else ""
        task = "add notes and change the greeting" if "note" in last.lower() else "make a hello page"
        return call("start_project", {"task": task, "runtime": "node", "graphical": False, "save_to_desktop": False})
    if "write_file" in tools:
        script = NOTES if "note" in text_of(messages, "user").lower() else PAGE
        step = sum(1 for m in messages if m.get("role") == "tool")
        name, args = script[min(step, len(script) - 1)]
        return call(name, args)
    return {"role": "assistant", "content": "ok"}


class Engine(BaseHTTPRequestHandler):
    def send(self, payload, ndjson=False):
        data = payload.encode() if isinstance(payload, str) else json.dumps(payload).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/x-ndjson" if ndjson else "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path.startswith("/api/tags"):
            return self.send({"models": [{"name": m, "model": m} for m in MODELS]})
        if self.path.startswith("/api/version"):
            return self.send({"version": "0.0.0-scripted"})
        if self.path.startswith("/api/ps"):
            return self.send({"models": []})
        return self.send({})

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        try:
            body = json.loads(self.rfile.read(length) or b"{}")
        except ValueError:
            body = {}
        if not self.path.startswith("/api/chat"):
            return self.send({})
        message = reply(body)
        sys.stderr.write(f"chat tools={[t.get('function', {}).get('name') for t in body.get('tools') or []][:4]} -> {json.dumps(message)[:160]}\n")
        if body.get("stream") is False:
            return self.send({"message": message, "done": True})
        lines = json.dumps({"message": message, "done": False}) + "\n" + json.dumps(
            {"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}) + "\n"
        return self.send(lines, ndjson=True)

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Engine).serve_forever()
