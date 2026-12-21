"""Checks the observability contract of one generated app from the outside:
what a fake OTLP/HTTP receiver inside this script receives, the app's stdout,
and its HTTP responses. It prints a summary that must be identical for every
stack, except for the "runtime metrics" list.

Usage: telemetry.py [OPTIONS] MODE PORT -- COMMAND...

MODE is one of:
  exporting    the app has the observability feature;
  absent       it does not: it must behave as before and export nothing;
  store-errors it has the feature and its rate-limit store is unreachable.

COMMAND starts the app. It must read its listen port from HTTP_PORT or PORT,
which are both set to PORT, and its OTLP endpoint from
OTEL_EXPORTER_OTLP_ENDPOINT.

Options:
  --service NAME     the service.name the app reports (default SERVICE_NAME).
  --route PATH PATTERN
                     a parameterised GET route answering 2xx; PATH holds "{id}",
                     and its span and metrics must carry PATTERN as http.route.
  --echo PATH        a POST route that binds a JSON object with a "name" field.
  --failing PATH     a GET route that answers 500.
  --runtime-metric NAME
                     a runtime or process metric this stack must export;
                     repeat it for each one.
  --redis-outage     store-errors only: serve a Redis stand-in while the app
                     starts, pass its address as REDIS_URL, and take it down
                     once the app is ready. For apps that choose their
                     rate-limit store at startup.

The receiver is hermetic: it listens on 127.0.0.1 and decodes OTLP protobuf
itself, so the run needs no network and no protobuf package.
"""

import argparse
import gzip
import http.client
import http.server
import json
import os
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
import uuid

TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736"
PARENT_SPAN_ID = "00f067aa0ba902b7"
TRACEPARENT = f"00-{TRACE_ID}-{PARENT_SPAN_ID}-01"
SPAN_KIND_SERVER = 2
# Semantic-convention advisory buckets of http.server.request.duration.
DURATION_BUCKETS = [0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1, 2.5, 5, 7.5, 10]
PROBES = ["/healthz", "/readyz"]
SPAN_STATUS_ERROR = 2
# Export fast so a run takes seconds; the shipped default is one minute.
FAST_EXPORT = {"OTEL_METRIC_EXPORT_INTERVAL": "300", "OTEL_BSP_SCHEDULE_DELAY": "100"}
WAIT = 15.0
# Time without export after which an app that should send nothing is believed.
QUIET = 2.0

split = sys.argv.index("--")
parser = argparse.ArgumentParser()
parser.add_argument("--service", default=os.environ.get("SERVICE_NAME"))
parser.add_argument("--route", nargs=2, metavar=("PATH", "PATTERN"), required=True)
parser.add_argument("--echo", required=True)
parser.add_argument("--failing", required=True)
parser.add_argument("--runtime-metric", action="append", default=[], dest="runtime_metrics")
parser.add_argument("--redis-outage", action="store_true")
parser.add_argument("mode", choices=["exporting", "absent", "store-errors"])
parser.add_argument("port", type=int)
options = parser.parse_args(sys.argv[1:split])
PORT = options.port
COMMAND = sys.argv[split + 1 :]
problems = []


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
    """An OTLP/HTTP receiver on 127.0.0.1 that keeps every decoded export."""

    def __init__(self):
        self.lock = threading.Lock()
        self.spans = []
        self.metrics = []
        self.requests = []
        receiver = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                if self.headers.get("Content-Encoding") == "gzip":
                    body = gzip.decompress(body)
                receiver.receive(self.path, self.headers.get("Content-Type"), body)
                self.send_response(200)
                self.send_header("Content-Type", "application/x-protobuf")
                self.send_header("Content-Length", "0")
                self.end_headers()

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.endpoint = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def receive(self, path, content_type, body):
        with self.lock:
            self.requests.append((path, content_type))
            try:
                if path == "/v1/traces":
                    self.spans.extend(decode_spans(body))
                elif path == "/v1/metrics":
                    self.metrics.extend(decode_metrics(body))
            except (ValueError, IndexError, struct.error) as error:
                problems.append(f"{path}: undecodable OTLP protobuf: {error}")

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


receiver = Receiver()


class RedisStandIn:
    """Answers every Redis command with OK until close(), then refuses."""

    def __init__(self):
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.url = f"redis://127.0.0.1:{self.listener.getsockname()[1]}/0"
        self.lock = threading.Lock()
        self.connections = []
        self.closed = False
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                connection, _ = self.listener.accept()
            except OSError:
                return
            with self.lock:
                if self.closed:
                    connection.close()
                    return
                self.connections.append(connection)
            threading.Thread(target=self._serve, args=(connection,), daemon=True).start()

    @staticmethod
    def _serve(connection):
        try:
            commands = connection.makefile("rb")
            # A command is "*<count>" followed by <count> bulk strings.
            while header := commands.readline():
                for _ in range(int(header[1:])):
                    commands.read(int(commands.readline()[1:]) + 2)
                connection.sendall(b"+OK\r\n")
        except (OSError, ValueError):
            pass

    def close(self):
        with self.lock:
            self.closed = True
            # shutdown() also wakes a blocked accept(), which close() does not.
            for endpoint in [self.listener, *self.connections]:
                try:
                    endpoint.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
                endpoint.close()


# --- The app -----------------------------------------------------------------


class App:
    """A running app whose stdout lines are kept as parsed JSON objects."""

    def __init__(self, **env):
        settings = {**os.environ, "HTTP_PORT": str(PORT), "PORT": str(PORT), "APP_ENV": "staging", **env}
        self.process = subprocess.Popen(
            COMMAND, env=settings, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True
        )
        self.lines = []
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        for line in self.process.stdout:
            try:
                record = json.loads(line)
            except ValueError:
                record = {"msg": line.rstrip("\n"), "unparsed": True}
            self.lines.append(record if isinstance(record, dict) else {"msg": line})

    def ready(self):
        for _ in range(150):
            if self.process.poll() is not None:
                return False
            try:
                if call("GET", "/healthz")[0] == 200:
                    return True
            except OSError:
                pass
            time.sleep(0.2)
        return False

    def stop(self):
        if self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
        try:
            self.process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait()
        self.reader.join(timeout=5)

    def messages(self, msg):
        return [line for line in self.lines if line.get("msg") == msg]


def call(method, path, headers=None, body=None):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=15)
    connection.request(method, path, body=body, headers=headers or {})
    response = connection.getresponse()
    response.read()
    return response.status, response.getheader("X-Request-ID")


def started(name, env):
    app = App(**env)
    if not app.ready():
        app.stop()
        tail = [line.get("msg") for line in app.lines[-10:]]
        problems.append(f"{name}: app did not become ready: {tail}")
        return None
    return app


def startup_features(app):
    lines = app.messages("server started")
    return lines[0].get("features", "").split(",") if lines else []


# --- Scenarios ---------------------------------------------------------------


def export_disabled(name, env, reason):
    """No export: nothing reaches the receiver and one info line says so."""
    receiver.reset()
    app = started(name, {**FAST_EXPORT, **env})
    if app is None:
        return "not ready"
    call("GET", "/api/v1/ping", {"traceparent": TRACEPARENT})
    time.sleep(QUIET)
    app.stop()
    _, _, requests = receiver.snapshot()
    disabled = app.messages("telemetry export disabled")
    result = {
        "exports received": len(requests),
        "export disabled lines": len(disabled),
        "disabled line level": disabled[0].get("level") if disabled else None,
        "reason names the setting": bool(disabled) and reason in str(disabled[0].get("reason")),
        "trace_id on log lines": any("trace_id" in line for line in app.lines),
    }
    if requests or len(disabled) != 1 or result["disabled line level"] != "info" or not result["reason names the setting"]:
        problems.append(f"{name}: {result}, requests {requests}, lines {disabled}")
    if result["trace_id on log lines"]:
        problems.append(f"{name}: log lines carry trace_id while export is off")
    return result


def server_span(spans, path_pattern):
    for span in spans:
        if span["kind"] == SPAN_KIND_SERVER and span["attributes"].get("http.route") == path_pattern:
            return span
    return None


def traced_request(app):
    """The server span continues the incoming traceparent, carries the route
    pattern, and its IDs are on the request's log lines."""
    request_id = f"telemetry-{uuid.uuid4().hex}"
    status, _ = call("GET", "/api/v1/ping", {"traceparent": TRACEPARENT, "X-Request-ID": request_id})
    span = receiver.wait(lambda spans, _: server_span(spans, "/api/v1/ping"))
    if not span:
        problems.append(f"no server span with http.route /api/v1/ping arrived: {receiver.snapshot()[0]}")
        return {"server span": False}
    lines = [line for line in app.lines if line.get("request_id") == request_id]
    request_lines = [line for line in lines if line.get("msg") == "http request"]
    result = {
        "server span": True,
        "name": span["name"],
        "attributes": sorted(span["attributes"]),
        "parented from traceparent": span["trace_id"] == TRACE_ID and span["parent_span_id"] == PARENT_SPAN_ID,
        "http.route": span["attributes"].get("http.route"),
        "http.request.method": span["attributes"].get("http.request.method"),
        "http.response.status_code": span["attributes"].get("http.response.status_code"),
        "service.name": span["resource"].get("service.name") == options.service,
        "log lines carry the span": bool(lines)
        and all(line.get("trace_id") == span["trace_id"] and line.get("span_id") == span["span_id"] for line in lines),
        "request line carries trace_id": len(request_lines) == 1 and request_lines[0].get("trace_id") == TRACE_ID,
    }
    wanted = sorted(
        ["client.address", "http.request.method", "http.response.status_code", "http.route",
         "network.protocol.version", "url.path", "url.scheme"]
    )
    if status != 200 or not all(result.values()) or result["name"] != "GET /api/v1/ping" or result["attributes"] != wanted:
        problems.append(f"traced request: status {status}, {result}, span {span}, lines {lines}")
    return result


def route_span():
    path, pattern = options.route
    raw = uuid.uuid4().hex
    status, _ = call("GET", path.replace("{id}", raw))
    span = receiver.wait(lambda spans, _: server_span(spans, pattern))
    result = {
        "http.route is the pattern": bool(span),
        "raw path in http.route": any(raw in str(s["attributes"].get("http.route")) for s in receiver.snapshot()[0]),
    }
    if status // 100 != 2 or not span or result["raw path in http.route"]:
        problems.append(f"route span: status {status}, {result}")
    return result


def failing_request():
    """A 5xx sets error.type and status Error on the span and the metric."""
    status, _ = call("GET", options.failing)
    span = receiver.wait(lambda spans, _: server_span(spans, options.failing))
    counted = receiver.wait(lambda _, metrics: duration_point(metrics, {"http.route": options.failing}))
    result = {
        "span status is error": bool(span) and span["status"] == SPAN_STATUS_ERROR,
        "span error.type": span["attributes"].get("error.type") if span else None,
        "metric error.type": counted[1]["attributes"].get("error.type") if counted else None,
    }
    if status != 500 or result != {"span status is error": True, "span error.type": "500", "metric error.type": "500"}:
        problems.append(f"failing request: status {status}, {result}")
    return result


def unknown_method():
    """A method outside the known set is recorded as _OTHER."""
    status, _ = call("PURGE", "/api/v1/ping")
    wanted = {"http.request.method": "_OTHER"}
    span = receiver.wait(lambda spans, _: next((s for s in spans if wanted.items() <= s["attributes"].items()), None))
    counted = receiver.wait(lambda _, metrics: duration_point(metrics, wanted))
    result = {
        "span method is _OTHER": bool(span),
        "span keeps the original method": bool(span) and span["attributes"].get("http.request.method_original") == "PURGE",
        "metric method is _OTHER": bool(counted),
        "original method on a metric": any(
            "PURGE" in point["attributes"].values() for entry in receiver.snapshot()[1] for point in entry["points"]
        ),
    }
    if result.pop("original method on a metric") or not all(result.values()):
        problems.append(f"unknown method: status {status}, {result}")
    return result


def probes():
    """Probes are neither traced nor measured."""
    for path in PROBES:
        call("GET", path)
    time.sleep(QUIET)
    spans, metrics, _ = receiver.snapshot()
    points = [point for entry in metrics for point in entry["points"]]
    result = {
        "traced": any(span["attributes"].get("url.path") in PROBES or "http.route" not in span["attributes"]
                      for span in spans if span["kind"] == SPAN_KIND_SERVER
                      and span["attributes"].get("http.request.method") != "_OTHER"),
        "measured": any(point["attributes"].get("http.route") in PROBES for point in points),
    }
    if any(result.values()):
        problems.append(f"probes: {result}")
    return result


def app_metrics():
    """Every metric the app itself defines, with its type, unit, and keys."""
    _, metrics, _ = receiver.snapshot()
    found = {}
    for entry in metrics:
        if entry["name"].startswith(("http.server.", "app.")):
            keys = {key for point in entry["points"] for key in point["attributes"]}
            known = found.setdefault(entry["name"], {"type": entry["type"], "unit": entry["unit"], "attributes": []})
            known["attributes"] = sorted(keys.union(known["attributes"]))
    return found


def metric(metrics, name):
    """The latest export of a metric."""
    found = [entry for entry in metrics if entry["name"] == name]
    return found[-1] if found else None


def counter_value(metrics, name, wanted):
    entry = metric(metrics, name)
    if not entry:
        return 0
    return sum(
        point["value"]
        for point in entry["points"]
        if all(point["attributes"].get(key) == value for key, value in wanted.items())
    )


def duration_point(metrics, wanted):
    entry = metric(metrics, "http.server.request.duration")
    if not entry:
        return None
    for point in entry["points"]:
        if wanted.items() <= point["attributes"].items() and point["count"] >= 1:
            return entry, point
    return None


def request_metrics():
    """http.server.request.duration, active requests, and runtime metrics."""
    found = receiver.wait(lambda _, metrics: duration_point(metrics, {"http.route": "/api/v1/ping"}))
    _, metrics, _ = receiver.snapshot()
    if not found:
        problems.append(f"http.server.request.duration for /api/v1/ping never arrived: {[m['name'] for m in metrics]}")
        return {"http.server.request.duration": False}
    entry, point = found
    active = metric(metrics, "http.server.active_requests")
    result = {
        "http.server.request.duration": {
            "type": entry["type"],
            "unit": entry["unit"],
            "advisory buckets": point["bounds"] == DURATION_BUCKETS,
            "attributes": sorted(point["attributes"]),
            "values": {
                key: point["attributes"].get(key)
                for key in ("http.request.method", "url.scheme", "http.response.status_code")
            },
        },
        "http.server.active_requests": active["type"] if active else None,
        "runtime metrics": [name for name in options.runtime_metrics if metric(metrics, name)],
        "app.ping.calls": counter_value(metrics, "app.ping.calls", {"outcome": "success"}) >= 1,
        "service.name": entry["resource"].get("service.name") == options.service,
    }
    wanted = {
        "type": "histogram",
        "unit": "s",
        "advisory buckets": True,
        "attributes": sorted(
            ["http.request.method", "url.scheme", "http.route", "http.response.status_code", "network.protocol.version"]
        ),
        "values": {"http.request.method": "GET", "url.scheme": "http", "http.response.status_code": 200},
    }
    if (
        result["http.server.request.duration"] != wanted
        or result["http.server.active_requests"] != "updowncounter"
        or result["runtime metrics"] != options.runtime_metrics
        or not result["app.ping.calls"]
        or not result["service.name"]
    ):
        problems.append(f"request metrics: {result}, want duration {wanted}")
    return result


def unknown_fields():
    """JSON_UNKNOWN_FIELDS=log counts each undeclared field as logged."""
    body = json.dumps({"name": "a", "undeclared": True}).encode()
    status, _ = call("POST", options.echo, {"Content-Type": "application/json"}, body)
    counted = receiver.wait(
        lambda _, metrics: counter_value(metrics, "http.server.unknown_json_fields", {"outcome": "logged"})
    )
    if status // 100 != 2 or not counted:
        problems.append(f"unknown JSON field: status {status}, counted {counted}")
    return {"status class": f"{status // 100}xx", "outcome=logged counted": bool(counted)}


def rate_limits():
    """Allowed and limited decisions are counted by policy."""
    statuses = [call("GET", "/api/v1/ping")[0] for _ in range(15)]

    def decisions(_, metrics):
        allowed = counter_value(metrics, "http.server.rate_limit.decisions", {"policy": "anonymous", "outcome": "allowed"})
        limited = counter_value(metrics, "http.server.rate_limit.decisions", {"policy": "anonymous", "outcome": "limited"})
        return (allowed, limited) if allowed and limited else None

    counted = receiver.wait(decisions)
    result = {"limited responses": 429 in statuses, "allowed and limited counted by policy": bool(counted)}
    if not all(result.values()):
        problems.append(f"rate limits: statuses {statuses}, {result}")
    return result


def no_log_export():
    _, _, requests = receiver.snapshot()
    paths = sorted({path for path, _ in requests})
    content_types = sorted({content_type for _, content_type in requests})
    if "/v1/logs" in paths or content_types != ["application/x-protobuf"]:
        problems.append(f"exports went to {paths} as {content_types}")
    return {"paths": paths, "content types": content_types}


def exporting():
    results = {
        "no endpoint": export_disabled("no endpoint", {"OTEL_EXPORTER_OTLP_ENDPOINT": ""}, "OTEL_EXPORTER_OTLP_ENDPOINT"),
        "OTEL_SDK_DISABLED=true": export_disabled(
            "OTEL_SDK_DISABLED", {"OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint, "OTEL_SDK_DISABLED": "true"},
            "OTEL_SDK_DISABLED",
        ),
    }
    receiver.reset()
    app = started(
        "exporting",
        {
            **FAST_EXPORT,
            "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint,
            "OTEL_SDK_DISABLED": "false",
            "OTEL_TRACES_SAMPLER_ARG": "1.0",
            "JSON_UNKNOWN_FIELDS": "log",
            # Go and Rust name these settings differently.
            "RATE_LIMIT_RPS": "0.5",
            "RATE_LIMIT_PER_SECOND": "0.5",
            "RATE_LIMIT_BURST": "10",
            "RATE_LIMIT_WRITE_RPS": "0",
            "RATE_LIMIT_WRITE_PER_SECOND": "0",
        },
    )
    if app is None:
        return results
    results["startup features include observability"] = "observability" in startup_features(app)
    results["export enabled lines"] = len(app.messages("telemetry export enabled"))
    results["traced request"] = traced_request(app)
    results["route"] = route_span()
    results["request metrics"] = request_metrics()
    results["unknown JSON fields"] = unknown_fields()
    results["failing request"] = failing_request()
    results["unknown method"] = unknown_method()
    results["probes"] = probes()
    results["rate limits"] = rate_limits()
    results["app metrics"] = app_metrics()
    app.stop()
    results["export routes"] = no_log_export()
    if not results["startup features include observability"] or results["export enabled lines"] != 1:
        problems.append(f"startup: features {startup_features(app)}, enabled lines {results['export enabled lines']}")
    return results


def absent():
    """Without the feature, an endpoint and a traceparent change nothing."""
    receiver.reset()
    app = started("absent", {**FAST_EXPORT, "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint})
    if app is None:
        return {}
    request_id = f"absent-{uuid.uuid4().hex}"
    status, _ = call("GET", "/api/v1/ping", {"traceparent": TRACEPARENT, "X-Request-ID": request_id})
    time.sleep(QUIET)
    app.stop()
    _, _, requests = receiver.snapshot()
    result = {
        "status": status,
        "exports received": len(requests),
        "trace_id on log lines": any("trace_id" in line for line in app.lines),
        "telemetry lines": len([line for line in app.lines if str(line.get("msg", "")).startswith("telemetry")]),
        "request line": len([line for line in app.lines if line.get("request_id") == request_id and line.get("msg") == "http request"]),
        "startup features include observability": "observability" in startup_features(app),
    }
    wanted = {**result, "status": 200, "exports received": 0, "trace_id on log lines": False, "telemetry lines": 0,
              "request line": 1, "startup features include observability": False}
    if result != wanted:
        problems.append(f"without observability: {result}, want {wanted}")
    return result


def store_errors():
    """A rate-limit store outage fails open and counts the error by policy."""
    receiver.reset()
    env = {**FAST_EXPORT, "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint, "OTEL_SDK_DISABLED": "false"}
    redis = RedisStandIn() if options.redis_outage else None
    if redis:
        env["REDIS_URL"] = redis.url
    app = started("store errors", env)
    if app is None:
        return {}
    if redis:
        redis.close()
    statuses = [call("GET", "/api/v1/ping")[0] for _ in range(3)]
    counted = receiver.wait(
        lambda _, metrics: counter_value(metrics, "http.server.rate_limit.store_errors", {"policy": "anonymous"})
    )
    app.stop()
    result = {"requests allowed": statuses == [200] * 3, "store errors counted by policy": bool(counted)}
    if not all(result.values()):
        problems.append(f"store errors: statuses {statuses}, {result}")
    return result


def main():
    scenario = {"exporting": exporting, "absent": absent, "store-errors": store_errors}[options.mode]
    results = scenario()
    print(json.dumps(results, indent=2, sort_keys=True))
    for line in problems:
        print(line, file=sys.stderr)
    return 1 if problems else 0


sys.exit(main())
