"""A fake Sentry ingest endpoint used by error_tracking.py. It listens on
127.0.0.1 and records the envelopes it receives, so a run needs no network and
no Sentry account.

It also answers as an HTTP proxy: an app whose HTTP_PROXY and HTTPS_PROXY point
here cannot reach any host without being recorded, even one it has hard-coded.
"""

import gzip
import http.server
import json
import threading
import time
import zlib

WAIT = 15.0


def parse_envelope(body):
    """Splits an envelope into its header and [(item header, payload bytes)].
    See https://develop.sentry.dev/sdk/data-model/envelopes/."""
    line, _, rest = body.partition(b"\n")
    header = json.loads(line)
    items = []
    while rest.strip():
        line, _, rest = rest.partition(b"\n")
        item = json.loads(line)
        if "length" in item:
            payload, rest = rest[: item["length"]], rest[item["length"] :].removeprefix(b"\n")
        else:
            payload, _, rest = rest.partition(b"\n")
        items.append((item, payload))
    return header, items


class Ingest:
    """Keeps every request in requests, and every envelope item in items as
    {"type", "envelope", "payload"}. Undecodable envelopes go to problems."""

    def __init__(self, problems):
        self.problems = problems
        self.lock = threading.Lock()
        self.requests = []
        self.items = []
        # Kept across reset(), for checks that cover the whole run.
        self.raw = []
        self.kinds = set()
        ingest = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                ingest.receive(self.path, self.headers.get("Content-Encoding"), self.body())
                self.reply(200, b'{"id":"00000000000000000000000000000000"}')

            def do_GET(self):
                ingest.receive(self.path, None, b"")
                self.reply(404, b"{}")

            # Only a proxied HTTPS request is a CONNECT: note the host, refuse.
            def do_CONNECT(self):
                ingest.receive(f"CONNECT {self.path}", None, b"")
                self.reply(502, b"")

            def reply(self, status, body):
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def body(self):
                if self.headers.get("Transfer-Encoding", "").lower() != "chunked":
                    return self.rfile.read(int(self.headers.get("Content-Length") or 0))
                chunks = []
                while size := int(self.rfile.readline().split(b";")[0], 16):
                    chunks.append(self.rfile.read(size))
                    self.rfile.readline()
                while self.rfile.readline().strip():
                    pass
                return b"".join(chunks)

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        address = f"127.0.0.1:{self.server.server_address[1]}"
        self.url = f"http://{address}"
        self.dsn = f"http://0123456789abcdef0123456789abcdef@{address}/42"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def receive(self, path, encoding, body):
        with self.lock:
            self.requests.append(path)
            if "/envelope/" not in path:
                return
            try:
                if encoding == "gzip":
                    body = gzip.decompress(body)
                elif encoding == "deflate":
                    body = zlib.decompress(body)
                elif encoding:
                    raise ValueError(f"unsupported Content-Encoding {encoding}")
                self.raw.append(body)
                envelope, items = parse_envelope(body)
                for item, payload in items:
                    kind = item.get("type")
                    self.kinds.add(kind)
                    self.items.append(
                        {
                            "type": kind,
                            "envelope": envelope,
                            "payload": json.loads(payload) if kind == "event" else payload,
                        }
                    )
            except (ValueError, OSError, zlib.error) as error:
                self.problems.append(f"{path}: undecodable envelope: {error}")

    def reset(self):
        with self.lock:
            self.requests, self.items = [], []

    def events(self):
        with self.lock:
            return [item for item in self.items if item["type"] == "event"]

    def wait(self, count, quiet):
        """Waits until count events arrived, then for quiet seconds so that an
        event too many is noticed, and returns the events."""
        deadline = time.monotonic() + WAIT
        while len(self.events()) < count and time.monotonic() < deadline:
            time.sleep(0.05)
        time.sleep(quiet)
        return self.events()

    def contains(self, text):
        """Whether text appears anywhere in anything received so far."""
        with self.lock:
            return any(text.encode() in body for body in self.raw) or any(text in path for path in self.requests)
