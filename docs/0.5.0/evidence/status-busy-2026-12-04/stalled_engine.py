"""A loopback engine that holds every /api/chat open (the answer stays «running») and answers the rest
with {}: the status bar is read while the new chat works, with no model."""
import sys, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", "2"); self.end_headers(); self.wfile.write(b"{}")
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0); self.rfile.read(n)
        if self.path.startswith("/api/chat"):
            sys.stderr.write("chat held\n"); sys.stderr.flush()
            threading.Event().wait(600)
            return
        self.do_GET()

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
