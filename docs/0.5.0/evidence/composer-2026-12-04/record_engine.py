"""A loopback engine for the composer's oracle (1.37.0): lists two local models, answers every chat
with «Ok.» (or, for a last user message holding `[fetch:URL]`, with a `fetch_url` call of URL, to
record the tool's answer in the next request; `[call:NAME {json}]` the same for any tool) and appends each `/api/chat` request body, whole, as one JSON line to the file named by
its second argument (each `/api/embed` call, with its inputs, to the same name + `.embed`). An
embedding is a bag of the input's words hashed into 64 numbers, so texts that share words are near and
a search ranks the chunks that share the question's words first. With `EMBED_UPSTREAM` set (an engine
URL, in an engine window only) every embedding is the real engine's instead, the body logged whole. What Open WebUI sends the engine for
a turn is the truth the bridge's `prepare` must reproduce; no model runs."""
import json
import math
import os
import re
import sys
import urllib.request
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, LOG = int(sys.argv[1]), sys.argv[2]
MODELS = ["qwen3.5:9b", "qwen3-embedding:4b"]
UPSTREAM = os.environ.get("EMBED_UPSTREAM", "").rstrip("/")


def embed(text):
    v = [0.0] * 64
    for w in re.findall(r"\w+", str(text).lower()):
        v[zlib.crc32(w.encode()) % 64] += 1.0
    n = math.sqrt(sum(x * x for x in v)) or 1.0
    return [x / n for x in v]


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
            return self._send(json.dumps({"models": [{"name": m, "model": m, "details": {"format": "gguf"}} for m in MODELS]}))
        if self.path.startswith("/api/version"):
            return self._send(json.dumps({"version": "0.0.0"}))
        if self.path.startswith("/api/ps"):
            return self._send(json.dumps({"models": []}))
        self._send("{}")

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n) or b"{}"
        try:
            req = json.loads(raw)
        except ValueError:
            req = {"unparsed": raw.decode("utf-8", "replace")}
        if self.path.startswith("/api/embed"):
            inputs = req.get("input") or [""]
            inputs = inputs if isinstance(inputs, list) else [inputs]
            with open(LOG + ".embed", "a", encoding="utf-8") as out:
                out.write(json.dumps({"path": self.path, "inputs": len(inputs), "texts": inputs, "body": req if UPSTREAM else None}) + "\n")
            if UPSTREAM:
                up = urllib.request.Request(UPSTREAM + self.path, data=raw, headers={"Content-Type": "application/json"}, method="POST")
                with urllib.request.urlopen(up, timeout=600) as answer:
                    return self._send(answer.read().decode())
            return self._send(json.dumps({"embeddings": [embed(x) for x in inputs]}))
        if self.path.startswith("/api/show"):
            return self._send(json.dumps({"capabilities": ["completion", "tools"], "model_info": {}}))
        if not self.path.startswith("/api/chat"):
            return self._send("{}")
        with open(LOG, "a", encoding="utf-8") as out:
            out.write(json.dumps({"path": self.path, "body": req}, sort_keys=True) + "\n")
        msgs = req.get("messages") or []
        last = msgs[-1] if msgs else {}
        text = str(last.get("content")) if last.get("role") == "user" else ""
        call = None
        if "[fetch:" in text:
            url = text.split("[fetch:", 1)[1].split("]", 1)[0]
            call = {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "fetch_url", "arguments": {"url": url}}}]}
        elif "[call:" in text:  # [call:NAME {json arguments}]: that tool call, to record its answer next
            name, _, rest = text.split("[call:", 1)[1].partition(" ")
            args, _ = json.JSONDecoder().raw_decode(rest)  # the tail Earendel adds may follow the directive
            call = {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": args}}]}
        if call is not None:
            return self._send(json.dumps({"message": call, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 2}) + "\n", "application/x-ndjson")
        if req.get("stream") is False:
            return self._send(json.dumps({"message": {"role": "assistant", "content": "Ok."}, "done": True, "done_reason": "stop"}))
        lines = json.dumps({"message": {"role": "assistant", "content": "Ok."}, "done": False}) + "\n" + \
            json.dumps({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 2}) + "\n"
        self._send(lines, "application/x-ndjson")


ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
