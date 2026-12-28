"""Serves the page for try-low-end.ps1 and try-memory-limit.ps1 on port 9335, and a file that takes 90 seconds to download."""
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# The page asks for /tick twice a second, which the log shows for as long as the page runs.
PAGE = b"""<!doctype html><title>Low end</title><script>
  const name = location.search.slice(1);
  const say = (what) => fetch(`/${what}?${name}`, { cache: "no-store" });
  say(matchMedia("(prefers-reduced-motion: reduce)").matches ? "still" : "moving");
  setInterval(() => say("tick"), 500);
  if (name === "download") setTimeout(() => (location.href = "/slow.bin"), 500);
</script>"""
SECONDS = 90


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        slow = self.path == "/slow.bin"
        page = self.path.startswith("/page")
        # An empty answer would count as a broken site icon.
        self.send_response(404 if self.path == "/favicon.ico" else 200)
        self.send_header("Content-Type", "application/octet-stream" if slow else "text/html")
        self.send_header("Content-Length", str(SECONDS * 1024 if slow else len(PAGE) if page else 0))
        self.end_headers()
        if page:
            self.wfile.write(PAGE)
        for _ in range(SECONDS if slow else 0):
            self.wfile.write(bytes(1024))
            time.sleep(1)

    def log_message(self, _format, *args):
        print(f"{time.time():.1f} {args[0]}", flush=True)


ThreadingHTTPServer(("127.0.0.1", 9335), Handler).serve_forever()
