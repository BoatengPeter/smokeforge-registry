"""A fake OTLP/HTTP receiver shared by telemetry.py and propagation.py. It
listens on 127.0.0.1 and decodes OTLP protobuf itself, so a run needs no
network and no protobuf package.
"""

import gzip
import http.server
import struct
import threading
import time

WAIT = 15.0

# --- OTLP protobuf -------------------------------------------------------------
#
# A minimal decoder for the wire format: enough of opentelemetry-proto's
# ExportTraceServiceRequest and ExportMetricsServiceRequest to read spans,
# attributes, and metric points. Field numbers come from opentelemetry-proto.


def varint(data, offset):
    value = shift = 0
    while True:
        byte = data[offset]
        offset += 1
        value |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return value, offset
        shift += 7


def fields(data):
    """Decodes one message into {field number: [raw values]}."""
    found = {}
    offset = 0
    while offset < len(data):
        key, offset = varint(data, offset)
        number, wire = key >> 3, key & 7
        if wire == 0:
            value, offset = varint(data, offset)
        elif wire == 1:
            value, offset = data[offset : offset + 8], offset + 8
        elif wire == 2:
            length, offset = varint(data, offset)
            value, offset = data[offset : offset + length], offset + length
        elif wire == 5:
            value, offset = data[offset : offset + 4], offset + 4
        else:
            raise ValueError(f"unsupported wire type {wire}")
        found.setdefault(number, []).append(value)
    return found


def one(message, number, default=None):
    values = message.get(number)
    return values[0] if values else default


def text(message, number):
    return one(message, number, b"").decode()


def signed(value):
    return value - (1 << 64) if value >= 1 << 63 else value


def any_value(data):
    value = fields(data)
    if 1 in value:
        return text(value, 1)
    if 2 in value:
        return bool(one(value, 2))
    if 3 in value:
        return signed(one(value, 3))
    if 4 in value:
        return struct.unpack("<d", one(value, 4))[0]
    return None


def attributes(message, number):
    found = {}
    for raw in message.get(number, []):
        pair = fields(raw)
        found[text(pair, 1)] = any_value(one(pair, 2, b""))
    return found


def decode_spans(body):
    spans = []
    for resource_spans in map(fields, fields(body).get(1, [])):
        resource = attributes(fields(one(resource_spans, 1, b"")), 1)
        for scope_spans in map(fields, resource_spans.get(2, [])):
            for span in map(fields, scope_spans.get(2, [])):
                status = fields(one(span, 15, b""))
                spans.append(
                    {
                        "resource": resource,
                        "trace_id": one(span, 1, b"").hex(),
                        "span_id": one(span, 2, b"").hex(),
                        "parent_span_id": one(span, 4, b"").hex(),
                        "name": text(span, 5),
                        "kind": one(span, 6, 0),
                        "attributes": attributes(span, 9),
                        "status": one(status, 3, 0),
                        "status_message": text(status, 2),
                        "events": len(span.get(11, [])),
                        "links": [
                            {"trace_id": one(link, 1, b"").hex(), "span_id": one(link, 2, b"").hex()}
                            for link in map(fields, span.get(13, []))
                        ],
                    }
                )
    return spans


def number_point(point):
    if 4 in point:
        value = struct.unpack("<d", one(point, 4))[0]
    else:
        value = struct.unpack("<q", one(point, 6, b"\0" * 8))[0]
    return {"attributes": attributes(point, 7), "value": value}


def histogram_point(point):
    # explicit_bounds may arrive packed (one blob) or as repeated doubles.
    bounds = []
    for raw in point.get(7, []):
        bounds.extend(struct.unpack(f"<{len(raw) // 8}d", raw))
    return {
        "attributes": attributes(point, 9),
        "count": struct.unpack("<Q", one(point, 4, b"\0" * 8))[0],
        "bounds": bounds,
    }


def decode_metrics(body):
    metrics = []
    for resource_metrics in map(fields, fields(body).get(1, [])):
        resource = attributes(fields(one(resource_metrics, 1, b"")), 1)
        for scope_metrics in map(fields, resource_metrics.get(2, [])):
            for metric in map(fields, scope_metrics.get(2, [])):
                entry = {"resource": resource, "name": text(metric, 1), "unit": text(metric, 3), "points": []}
                if 5 in metric:
                    entry["type"] = "gauge"
                    entry["points"] = [number_point(fields(p)) for p in fields(one(metric, 5)).get(1, [])]
                elif 7 in metric:
                    data = fields(one(metric, 7))
                    entry["type"] = "counter" if one(data, 3, 0) else "updowncounter"
                    entry["points"] = [number_point(fields(p)) for p in data.get(1, [])]
                elif 9 in metric:
                    entry["type"] = "histogram"
                    entry["points"] = [histogram_point(fields(p)) for p in fields(one(metric, 9)).get(1, [])]
                else:
                    entry["type"] = "other"
                metrics.append(entry)
    return metrics


# --- Fake receiver -----------------------------------------------------------


class Receiver:
    """An OTLP/HTTP receiver on 127.0.0.1 that keeps every decoded export.
    Undecodable exports are appended to problems."""

    def __init__(self, problems):
        self.problems = problems
        self.lock = threading.Lock()
        self.spans = []
        self.metrics = []
        self.requests = []
        receiver = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.body()
                if self.headers.get("Content-Encoding") == "gzip":
                    body = gzip.decompress(body)
                receiver.receive(self.path, self.headers.get("Content-Type"), body)
                self.send_response(200)
                self.send_header("Content-Type", "application/x-protobuf")
                self.send_header("Content-Length", "0")
                self.end_headers()

            def body(self):
                # The Node.js exporters stream, so they send chunks, not a length.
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
        self.endpoint = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def receive(self, path, content_type, body):
        with self.lock:
            self.requests.append((path, content_type))
            if not body:
                self.problems.append(f"{path}: empty export")
            try:
                if path == "/v1/traces":
                    self.spans.extend(decode_spans(body))
                elif path == "/v1/metrics":
                    self.metrics.extend(decode_metrics(body))
            except (ValueError, IndexError, struct.error) as error:
                self.problems.append(f"{path}: undecodable OTLP protobuf: {error}")

    def reset(self):
        with self.lock:
            self.spans, self.metrics, self.requests = [], [], []

    def snapshot(self):
        with self.lock:
            return list(self.spans), list(self.metrics), list(self.requests)

    def wait(self, condition, timeout=WAIT):
        """Polls until condition(spans, metrics) is truthy and returns it."""
        deadline = time.monotonic() + timeout
        while True:
            spans, metrics, _ = self.snapshot()
            found = condition(spans, metrics)
            if found or time.monotonic() > deadline:
                return found
            time.sleep(0.1)
