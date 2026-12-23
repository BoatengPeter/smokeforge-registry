"""Checks the observability contract of one generated app from the outside:
what a fake OTLP/HTTP receiver inside this script receives, the app's stdout,
and its HTTP responses. It prints a summary that must be identical for every
stack, except for the "runtime metrics" list.

Usage: telemetry.py [OPTIONS] MODE PORT -- COMMAND...

MODE is one of:
  exporting    the app has the observability feature;
  absent       it does not: it must behave as before and export nothing;
  store-errors it has the feature and its rate-limit store is unreachable;
  store-recovery
               as store-errors, until --start-store starts the store: the app
               must then use it without a restart;
  dependencies it has the feature and the dependencies named by --dependency
               are running: each one must produce its client spans.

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
  --probe PATH       a health or readiness route; repeat it for each one
                     (default /healthz and /readyz). The first one tells when
                     the app is ready.
  --framework        the app runs on a framework that emits spans of its own
                     (Next.js). The server span may then descend from the
                     incoming traceparent through those spans, the framework
                     answers unknown methods before the app sees them, and no
                     span may carry a query string.
  --no-hardening     the stack has no rate limiter and no JSON_UNKNOWN_FIELDS
                     setting, so their counters are not checked.
  --start-store COMMAND
                     store-recovery only: starts Redis where REDIS_URL points.
  --dependency NAME  dependencies only: postgres, http, storage, redis, jobs, or
                     search; repeat it for each one. The app's own environment
                     variables point at them.
  --worker COMMAND, --scheduler COMMAND
                     jobs only: the worker and scheduler processes.
  --job-destination NAME
                     jobs only: the messaging.destination.name of a scheduled
                     job. It follows the stack's queue topology: Go publishes
                     to an exchange, Rust to the queue itself. The summary
                     shows it as {destination}.

The receiver (otlp.py) listens on 127.0.0.1, so the run is hermetic.
"""

import argparse
import http.client
import json
import os
import shlex
import signal
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

from otlp import WAIT, Receiver

TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736"
PARENT_SPAN_ID = "00f067aa0ba902b7"
TRACEPARENT = f"00-{TRACE_ID}-{PARENT_SPAN_ID}-01"
SPAN_KIND_INTERNAL, SPAN_KIND_SERVER, SPAN_KIND_CLIENT, SPAN_KIND_PRODUCER, SPAN_KIND_CONSUMER = 1, 2, 3, 4, 5
# Semantic-convention advisory buckets of http.server.request.duration.
DURATION_BUCKETS = [0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1, 2.5, 5, 7.5, 10]
# Semantic-convention advisory buckets of db.client.operation.duration.
DB_DURATION_BUCKETS = [0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1, 5, 10]
SPAN_STATUS_ERROR = 2
# Export fast so a run takes seconds; the shipped default is one minute.
# The runner's own resource attributes must not reach the app.
FAST_EXPORT = {"OTEL_METRIC_EXPORT_INTERVAL": "300", "OTEL_BSP_SCHEDULE_DELAY": "100", "OTEL_RESOURCE_ATTRIBUTES": ""}
# Time without export after which an app that should send nothing is believed.
QUIET = 2.0

split = sys.argv.index("--")
parser = argparse.ArgumentParser()
parser.add_argument("--service", default=os.environ.get("SERVICE_NAME"))
parser.add_argument("--route", nargs=2, metavar=("PATH", "PATTERN"), required=True)
parser.add_argument("--echo", required=True)
parser.add_argument("--failing", required=True)
parser.add_argument("--runtime-metric", action="append", default=[], dest="runtime_metrics")
parser.add_argument("--probe", action="append", default=[], dest="probes")
parser.add_argument("--framework", action="store_true")
parser.add_argument("--no-hardening", action="store_true")
parser.add_argument("--start-store")
parser.add_argument("--dependency", action="append", default=[], dest="dependencies",
                    choices=["postgres", "http", "storage", "redis", "jobs", "search"])
parser.add_argument("--worker")
parser.add_argument("--scheduler")
parser.add_argument("--job-destination", default="smokeforge.jobs:smokeforge.jobs")
parser.add_argument("mode", choices=["exporting", "absent", "store-errors", "store-recovery", "dependencies"])
parser.add_argument("port", type=int)
options = parser.parse_args(sys.argv[1:split])
PORT = options.port
PROBES = options.probes or ["/healthz", "/readyz"]
COMMAND = sys.argv[split + 1 :]
problems = []


receiver = Receiver(problems)


# --- The app -----------------------------------------------------------------


class App:
    """A running app whose stdout lines are kept as parsed JSON objects."""

    def __init__(self, command=None, **env):
        settings = {**os.environ, "HTTP_PORT": str(PORT), "PORT": str(PORT), "APP_ENV": "staging", **env}
        self.process = subprocess.Popen(
            command or COMMAND, env=settings, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True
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
                if call("GET", PROBES[0])[0] == 200:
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
    """The app's own server span: a framework's span has older attribute names."""
    for span in spans:
        attributes = span["attributes"]
        if (
            span["kind"] == SPAN_KIND_SERVER
            and "http.request.method" in attributes
            and attributes.get("http.route") == path_pattern
        ):
            return span
    return None


def continues_traceparent(span):
    """The span's parent is the incoming traceparent's span. With --framework,
    the framework's own spans may lie between the two."""
    if span["trace_id"] != TRACE_ID:
        return False
    if not options.framework:
        return span["parent_span_id"] == PARENT_SPAN_ID

    def reached(spans, _):
        parents = {candidate["span_id"]: candidate["parent_span_id"] for candidate in spans}
        parent = span["parent_span_id"]
        while parent in parents:
            parent = parents[parent]
        return parent == PARENT_SPAN_ID

    return receiver.wait(reached)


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
        "parented from traceparent": continues_traceparent(span),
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
    if options.framework:
        time.sleep(QUIET)
        measured = any("PURGE" in point["attributes"].values() for entry in receiver.snapshot()[1] for point in entry["points"])
        if status // 100 != 4 or measured:
            problems.append(f"unknown method: status {status}, on a metric {measured}")
        return {"answered by the framework": True, "on a metric": measured}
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
    if options.framework:
        # Framework spans of a probe name its path in older attributes.
        traced = any(probe in str(value) for probe in PROBES for span in spans
                     for value in [span["name"], *span["attributes"].values()])
        result = {
            "traced": traced,
            "measured": any(point["attributes"].get("http.route") in PROBES for point in points),
        }
        if any(result.values()):
            problems.append(f"probes: {result}")
        return result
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


def query_strings():
    """No span, the framework's included, carries a query string."""
    planted = f"planted-{uuid.uuid4().hex}"
    call("GET", f"/api/v1/ping?token={planted}")
    call("GET", f"/?token={planted}")
    time.sleep(QUIET)
    leaks = [(span["name"], span["attributes"]) for span in receiver.snapshot()[0]
             if planted in span["name"] or planted in str(span["attributes"])]
    if leaks:
        problems.append(f"query strings on spans: {leaks}")
    return {"on a span": bool(leaks)}


def instance_ids(spans, metrics):
    """Every service.instance.id the exports carry; None for a missing one."""
    return {entry["resource"].get("service.instance.id") for entry in [*spans, *metrics]}


def is_random_uuid(value):
    try:
        return uuid.UUID(value).version == 4 and str(uuid.UUID(value)) == value
    except (TypeError, ValueError):
        return False


def replica_ids(name, attributes=""):
    """The instance IDs of one more process, from its spans and its metrics."""
    receiver.reset()
    app = started(name, {
        **FAST_EXPORT, "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint, "OTEL_SDK_DISABLED": "false",
        "OTEL_TRACES_SAMPLER_ARG": "1.0", "OTEL_RESOURCE_ATTRIBUTES": attributes,
    })
    if app is None:
        return set()
    call("GET", "/api/v1/ping")
    receiver.wait(lambda spans, metrics: spans and metrics)
    app.stop()
    spans, metrics, _ = receiver.snapshot()
    return instance_ids(spans, metrics) if spans and metrics else set()


def resource_attributes():
    """OTEL_RESOURCE_ATTRIBUTES adds attributes and may set the instance ID, also
    to nothing, but replaces nothing else. Malformed entries are skipped."""
    receiver.reset()
    entries = [
        "contract.team=core", "novalue", "contract.city=S%C3%A3o%20Paulo", "contract.bad=%zz", "service.instance.id=",
        "service.name=x", "service.version=x", "deployment.environment.name=x", "telemetry.sdk.name=x",
    ]
    app = started("resource attributes", {
        **FAST_EXPORT, "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint, "OTEL_SDK_DISABLED": "false",
        "OTEL_TRACES_SAMPLER_ARG": "1.0", "OTEL_RESOURCE_ATTRIBUTES": ",".join(entries),
    })
    if app is None:
        return {}
    call("GET", "/api/v1/ping")
    receiver.wait(lambda spans, metrics: spans and metrics)
    app.stop()
    spans, metrics, _ = receiver.snapshot()
    resources = [entry["resource"] for entry in [*spans, *metrics]]
    versions = {line["version"] for line in app.lines if "version" in line}
    ignored = app.messages("ignored malformed OTEL_RESOURCE_ATTRIBUTES entry")

    def everywhere(**wanted):
        return bool(spans and metrics) and all(
            resource.get(key.replace("__", ".")) == value for resource in resources for key, value in wanted.items())

    result = {
        "added and percent-decoded": everywhere(contract__team="core", contract__city="São Paulo"),
        "malformed entries are skipped": not any("novalue" in r or "contract.bad" in r for r in resources),
        "an empty instance ID stays empty": everywhere(service__instance__id=""),
        "the app's own attributes stay": everywhere(
            service__name=options.service, deployment__environment__name="staging", telemetry__sdk__name="opentelemetry")
        and {resource.get("service.version") for resource in resources} == versions,
        "warnings": sorted((line.get("level"), line.get("position"), line.get("reason")) for line in ignored),
        "warnings quote nothing": "novalue" not in json.dumps(ignored) and "%zz" not in json.dumps(ignored),
    }
    result["warnings"] = [list(warning) for warning in result["warnings"]]
    return verdict("OTEL_RESOURCE_ATTRIBUTES", result, {
        **{name: True for name in result},
        "warnings": [["warn", 2, "not key=value"], ["warn", 4, "invalid percent-encoding"]],
    })


def service_instance(first):
    """Each process names itself with one random service.instance.id, so the
    metrics of replicas do not collide; OTEL_RESOURCE_ATTRIBUTES overrides it.
    first holds the IDs the exporting app sent."""
    second = replica_ids("second replica")
    overridden = replica_ids("named replica", "service.instance.id=replica-7,contract.extra=kept")
    result = {
        "one random UUID per process": all(len(ids) == 1 and is_random_uuid(*ids) for ids in (first, second)),
        "replicas differ": bool(first and second) and first.isdisjoint(second),
        "OTEL_RESOURCE_ATTRIBUTES wins": overridden == {"replica-7"},
    }
    if not all(result.values()):
        problems.append(f"service.instance.id: {result}, first {first}, second {second}, overridden {overridden}")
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
    if not options.no_hardening:
        results["unknown JSON fields"] = unknown_fields()
    results["failing request"] = failing_request()
    results["unknown method"] = unknown_method()
    results["probes"] = probes()
    if not options.no_hardening:
        results["rate limits"] = rate_limits()
    if options.framework:
        results["query strings"] = query_strings()
    results["app metrics"] = app_metrics()
    app.stop()
    results["export routes"] = no_log_export()
    results["service.instance.id"] = service_instance(instance_ids(*receiver.snapshot()[:2]))
    results["OTEL_RESOURCE_ATTRIBUTES"] = resource_attributes()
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
    app = started("store errors", env)
    if app is None:
        return {}
    statuses = [call("GET", "/api/v1/ping")[0] for _ in range(3)]
    counted = receiver.wait(
        lambda _, metrics: counter_value(metrics, "http.server.rate_limit.store_errors", {"policy": "anonymous"})
    )
    app.stop()
    result = {"requests allowed": statuses == [200] * 3, "store errors counted by policy": bool(counted)}
    if not all(result.values()):
        problems.append(f"store errors: statuses {statuses}, {result}")
    return result


def store_recovery():
    """An app that started without its store uses it once it is up."""
    receiver.reset()
    app = started("store recovery", {
        **FAST_EXPORT, "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint, "OTEL_SDK_DISABLED": "false",
        "OTEL_TRACES_SAMPLER_ARG": "1.0",
    })
    if app is None:
        return {}

    def errors(metrics):
        return counter_value(metrics, "http.server.rate_limit.store_errors", {"policy": "anonymous"})

    def shared(spans, _=None):
        return any(s["attributes"].get("db.operation.name") == "EVALSHA" and s["status"] != SPAN_STATUS_ERROR for s in spans)

    statuses = [call("GET", "/api/v1/ping")[0] for _ in range(3)]
    counted = receiver.wait(lambda _, metrics: errors(metrics) >= 3)
    before = shared(receiver.snapshot()[0])
    warnings = [line for line in app.lines if str(line.get("msg")).startswith("cache unavailable")]

    subprocess.run(shlex.split(options.start_store), check=True, stdout=subprocess.DEVNULL)
    deadline = time.monotonic() + 60
    while not shared(receiver.snapshot()[0]) and time.monotonic() < deadline:
        statuses.append(call("GET", "/api/v1/ping")[0])
        time.sleep(0.5)
    recovered = shared(receiver.snapshot()[0])
    time.sleep(QUIET)
    settled = errors(receiver.snapshot()[1])
    statuses += [call("GET", "/api/v1/ping")[0] for _ in range(5)]
    time.sleep(QUIET)
    after = errors(receiver.snapshot()[1])
    running = app.process.poll() is None
    app.stop()
    result = {
        "every request allowed": set(statuses) == {200},
        "each request counted while down": bool(counted),
        "one warning at startup": [line.get("level") for line in warnings] == ["warn"],
        "store not used while down": not before,
        "store used once it is up": recovered,
        "no store errors afterwards": after == settled,
        "without a restart": running,
    }
    if not all(result.values()):
        problems.append(f"store recovery: {result}, statuses {statuses}, errors {settled} then {after}, lines {app.lines[-10:]}")
    return result


# --- Dependencies ------------------------------------------------------------
#
# Every value planted below is unique to the run, so a span or metric holding
# one leaked it.


def exchange(method, url, headers=None, body=None):
    """One request of the harness itself: (status, headers, body)."""
    request = urllib.request.Request(url, data=body, method=method, headers=headers or {})
    try:
        with NO_REDIRECT.open(request, timeout=30) as response:
            return response.status, response.headers, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


NO_REDIRECT = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)


def api(method, path, body=None, headers=None):
    """A traced API request: (status, headers, decoded body, trace ID)."""
    trace_id = uuid.uuid4().hex
    settings = {"traceparent": f"00-{trace_id}-{PARENT_SPAN_ID}-01", **(headers or {})}
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        settings["Content-Type"] = "application/json"
    status, received, raw = exchange(method, f"http://127.0.0.1:{PORT}{path}", settings, data)
    try:
        decoded = json.loads(raw)
    except ValueError:
        decoded = {}
    return status, received, decoded, trace_id


def described(span, server=None, planted=()):
    """What every stack must agree on about one dependency span."""
    result = {
        "name": span["name"],
        "kind": span["kind"],
        "attributes": sorted(span["attributes"]),
        "error": span["status"] == SPAN_STATUS_ERROR,
        "events": span["events"],
        "leaks": leaks([span], planted),
    }
    if server:
        result["child of the server span"] = (
            span["trace_id"] == server["trace_id"] and span["parent_span_id"] == server["span_id"]
        )
    return result


def leaks(spans, planted):
    """How many planted values appear anywhere in the spans."""
    recorded = json.dumps([[s["name"], s["attributes"], s["status_message"]] for s in spans])
    return sum(value in recorded for value in planted)


def dependency_span(trace_id, wanted):
    """The server span of a trace and its first CLIENT span with the wanted attributes."""

    def find(spans, _):
        trace = [span for span in spans if span["trace_id"] == trace_id]
        server = next((span for span in trace if span["kind"] == SPAN_KIND_SERVER), None)
        client = next(
            (span for span in trace if span["kind"] == SPAN_KIND_CLIENT and wanted.items() <= span["attributes"].items()),
            None,
        )
        return (server, client) if server and client else None

    return receiver.wait(find)


def missing(name, trace_id, status):
    trace = [span for span in receiver.snapshot()[0] if span["trace_id"] == trace_id]
    problems.append(f"{name}: no client span in the request's trace: status {status}, spans {trace}")
    return {"client span": False}


def verdict(name, result, wanted):
    if result != wanted:
        problems.append(f"{name}: {json.dumps(result)}, want {json.dumps(wanted)}")
    return result


def client(name, attributes, error=False):
    """The description every healthy client span in a request must have."""
    return {
        "name": name, "kind": SPAN_KIND_CLIENT, "attributes": sorted(attributes), "error": error,
        "events": 0, "leaks": 0, "child of the server span": True,
    }


DB_ATTRIBUTES = ["db.namespace", "db.operation.name", "db.system.name", "server.address", "server.port"]


def account(email=None):
    email = email or f"planted-{uuid.uuid4().hex}@example.com"
    password = f"Planted-{uuid.uuid4().hex}!"
    status, _, _, trace_id = api("POST", "/api/v1/auth/register", {"email": email, "password": password})
    return email, password, status, trace_id


def postgres(_app):
    """Statements are client spans with placeholders, never values; a rejected
    one carries its SQLSTATE; the pool is measured."""
    email, password, status, trace_id = account()
    planted = (email, password)
    insert = {"db.system.name": "postgresql", "db.operation.name": "INSERT"}
    found = dependency_span(trace_id, insert)
    if status != 201 or not found:
        return missing("postgres", trace_id, status)
    server, span = found
    result = {"span": described(span, server, planted)}
    result["query text has placeholders"] = "$1" in str(span["attributes"].get("db.query.text"))
    trace = [s for s in receiver.snapshot()[0] if s["trace_id"] == trace_id]
    result["values anywhere in the trace"] = leaks(trace, planted)

    # The same address again: PostgreSQL answers unique_violation.
    _, _, status, trace_id = account(email)
    found = dependency_span(trace_id, {**insert, "error.type": "23505"})
    if not found:
        return missing("postgres unique violation", trace_id, status)
    result["rejected statement"] = described(found[1], found[0], planted)

    entry = receiver.wait(lambda _, metrics: db_duration(metrics, insert))
    pool = receiver.wait(lambda _, metrics: pool_metrics(metrics))
    result["db.client.operation.duration"] = entry
    result["pool"] = pool
    return verdict("postgres", result, {
        "span": client("INSERT", [*DB_ATTRIBUTES, "db.query.text"]),
        "query text has placeholders": True,
        "values anywhere in the trace": 0,
        "rejected statement": client(
            "INSERT", [*DB_ATTRIBUTES, "db.query.text", "db.response.status_code", "error.type"], error=True),
        "db.client.operation.duration": {
            "type": "histogram", "unit": "s", "advisory buckets": True, "attributes": sorted(DB_ATTRIBUTES)},
        "pool": {
            "db.client.connection.count": {
                "type": "updowncounter", "unit": "{connection}", "states": ["idle", "used"],
                "attributes": ["db.client.connection.pool.name", "db.client.connection.state"]},
            "db.client.connection.limit": {
                "type": "updowncounter", "unit": "{connection}", "value": 7,
                "attributes": ["db.client.connection.pool.name"]},
        },
    })


def db_duration(metrics, wanted):
    entry = metric(metrics, "db.client.operation.duration")
    for point in entry["points"] if entry else []:
        if wanted.items() <= point["attributes"].items() and "error.type" not in point["attributes"]:
            return {
                "type": entry["type"], "unit": entry["unit"],
                "advisory buckets": point["bounds"] == DB_DURATION_BUCKETS,
                "attributes": sorted(point["attributes"]),
            }
    return None


def pool_metrics(metrics):
    count, limit = metric(metrics, "db.client.connection.count"), metric(metrics, "db.client.connection.limit")
    if not count or not limit:
        return None
    return {
        "db.client.connection.count": {
            "type": count["type"], "unit": count["unit"],
            "states": sorted(str(p["attributes"].get("db.client.connection.state")) for p in count["points"]),
            "attributes": sorted({key for p in count["points"] for key in p["attributes"]}),
        },
        "db.client.connection.limit": {
            "type": limit["type"], "unit": limit["unit"], "value": limit["points"][0]["value"],
            "attributes": sorted(limit["points"][0]["attributes"]),
        },
    }


class RefusingProxy:
    """An HTTPS proxy that answers every CONNECT with 502, so a request to a
    real provider stays on this machine and fails."""

    def __init__(self):
        self.targets = []
        proxy = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_CONNECT(self):
                proxy.targets.append(self.path)
                self.send_error(502)

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


def outgoing_http(_app):
    """The Google OAuth code exchange is a client span without the code. The
    proxy refuses it, so it is also the failure case."""
    status, headers, _, _ = api("GET", "/api/v1/auth/oauth/google")
    location = urllib.parse.urlsplit(headers.get("Location", ""))
    state = urllib.parse.parse_qs(location.query).get("state", [""])[0]
    cookies = "; ".join(value.split(";")[0] for value in headers.get_all("Set-Cookie", []))
    code = f"planted-{uuid.uuid4().hex}"
    query = urllib.parse.urlencode({"state": state, "code": code})
    status, _, _, trace_id = api("GET", f"/api/v1/auth/oauth/google/callback?{query}", headers={"Cookie": cookies})
    found = dependency_span(trace_id, {"server.address": "oauth2.googleapis.com"})
    if not found or not proxy.targets:
        return missing(f"outgoing http (proxy saw {proxy.targets})", trace_id, status)
    server, span = found
    result = {"span": described(span, server, (code, state)), "url.full": span["attributes"].get("url.full")}
    return verdict("outgoing http", result, {
        "span": client(
            "POST", ["error.type", "http.request.method", "server.address", "server.port", "url.full"], error=True),
        "url.full": "https://oauth2.googleapis.com/token",
    })


def storage(_app):
    """Checking and deleting an uploaded object are client spans without the
    object key, which holds the owner's ID."""
    email, password, _, _ = account()
    _, _, tokens, _ = api("POST", "/api/v1/auth/login", {"email": email, "password": password})
    bearer = {"Authorization": f"Bearer {tokens.get('access_token')}"}
    image = b"planted image"
    status, _, upload, trace_id = api(
        "POST", "/api/v1/media/uploads",
        {"filename": "a.png", "content_type": "image/png", "size_bytes": len(image)}, bearer)
    if status != 201:
        return missing("storage upload reservation", trace_id, status)
    status, _, answer = exchange("PUT", upload["upload_url"], upload["upload_headers"], image)
    if status != 200:
        problems.append(f"storage: the upload was refused: {status} {answer[:300]}")
    media = upload["media"]["id"]
    result = {}
    for operation, method, path in [
        ("HeadObject", "POST", f"/api/v1/media/{media}/complete"), ("DeleteObject", "DELETE", f"/api/v1/media/{media}")
    ]:
        status, _, _, trace_id = api(method, path, headers=bearer)
        found = dependency_span(trace_id, {"rpc.method": operation})
        if status // 100 != 2 or not found:
            return missing(f"storage {operation}", trace_id, status)
        result[operation] = described(found[1], found[0], (media, "users/"))
    attributes = ["aws.s3.bucket", "cloud.region", "rpc.method", "rpc.system.name", "server.address", "server.port"]
    return verdict("storage", result, {
        operation: client(f"S3.{operation}", attributes) for operation in ("HeadObject", "DeleteObject")
    })


def redis_cache(_app):
    """The shared rate limiter's Redis call is a client span without the key."""
    api("GET", "/api/v1/ping")  # The first call loads the script.
    status, _, _, trace_id = api("GET", "/api/v1/ping")
    found = dependency_span(trace_id, {"db.system.name": "redis", "db.operation.name": "EVALSHA"})
    if status != 200 or not found:
        return missing("redis", trace_id, status)
    server, span = found
    result = {"span": described(span, server, ("ratelimit:",)), "db.namespace": span["attributes"].get("db.namespace")}
    return verdict("redis", result, {"span": client("EVALSHA", DB_ATTRIBUTES), "db.namespace": "0"})


def search(_app):
    """A search is a client span without the search term."""
    term = f"planted{uuid.uuid4().hex}"
    status, _, _, trace_id = api("GET", f"/api/v1/search?q={term}")
    found = dependency_span(trace_id, {"db.system.name": "meilisearch"})
    if status != 200 or not found:
        return missing("search", trace_id, status)
    server, span = found
    result = {
        "span": described(span, server, (term,)),
        "db.response.status_code": span["attributes"].get("db.response.status_code"),
    }
    return verdict("search", result, {
        "span": client("search documents", [
            "db.collection.name", "db.operation.name", "db.response.status_code", "db.system.name",
            "http.request.method", "server.address", "server.port", "url.full"]),
        "db.response.status_code": "200",
    })


def jobs(app):
    """A scheduler run is a root span, its publish a child, and the worker's
    span starts its own trace with a link to the publish."""
    # Go and Rust name this setting differently.
    env = {**app.env, "SCHEDULER_HEARTBEAT": "@every 1s", "SCHEDULER_INTERVAL_SECONDS": "1"}
    worker = App([options.worker], **env)
    scheduler = App([options.scheduler], **env)

    def find(spans, _):
        for process in spans:
            links = [(link["trace_id"], link["span_id"]) for link in process["links"]]
            publish = next((s for s in spans if (s["trace_id"], s["span_id"]) in links), None)
            run = publish and next((s for s in spans if s["span_id"] == publish["parent_span_id"]), None)
            if process["kind"] == SPAN_KIND_CONSUMER and run:
                return run, publish, process
        return None

    found = receiver.wait(find, timeout=2 * WAIT)
    # The API, the worker, and the scheduler share a service name here.
    receiver.wait(lambda spans, metrics: len(instance_ids(spans, metrics)) >= 3)
    instances = instance_ids(*receiver.snapshot()[:2])
    worker.stop()
    scheduler.stop()
    if not found:
        kinds = [(s["name"], s["kind"], s["links"]) for s in receiver.snapshot()[0]]
        problems.append(
            f"jobs: no worker span links to a scheduled publish: spans {kinds}, "
            f"worker {worker.lines[-5:]}, scheduler {scheduler.lines[-5:]}")
        return {"linked worker span": False}
    run, publish, process = found
    lines = [line for line in worker.lines
             if str(line.get("msg")).endswith("heartbeat received") and line.get("trace_id") == process["trace_id"]]

    def message(span):
        named = span["attributes"].get("messaging.destination.name") == options.job_destination
        return {**described(span), "name": span["name"].replace(options.job_destination, "{destination}"),
                "destination": named}

    result = {
        "run": described(run),
        "run is a root span": not run["parent_span_id"] and not run["links"],
        "publish": message(publish),
        "publish is a child of the run": publish["trace_id"] == run["trace_id"],
        "process": message(process),
        "process is a root span": not process["parent_span_id"] and process["trace_id"] != run["trace_id"],
        "links on process": len(process["links"]),
        "worker log line carries the span": any(line.get("span_id") == process["span_id"] for line in lines),
        "enabled lines": [len(a.messages("telemetry export enabled")) for a in (worker, scheduler)],
        "each process has its own instance ID": len(instances) == 3 and all(map(is_random_uuid, instances)),
    }
    messaging = [
        "app.job.type", "messaging.destination.name", "messaging.message.id", "messaging.operation.name",
        "messaging.operation.type", "messaging.system.name", "rabbitmq.destination.routing_key", "server.address",
        "server.port",
    ]

    def healthy(name, kind, attributes):
        return {"name": name, "kind": kind, "attributes": sorted(attributes), "error": False, "events": 0, "leaks": 0}

    return verdict("jobs", result, {
        "run": healthy("run system.heartbeat", SPAN_KIND_INTERNAL, ["app.job.schedule", "app.job.type"]),
        "run is a root span": True,
        "publish": {**healthy("publish {destination}", SPAN_KIND_PRODUCER, messaging), "destination": True},
        "publish is a child of the run": True,
        "process": {
            **healthy("process {destination}", SPAN_KIND_CONSUMER,
                      [*messaging, "app.job.attempt", "rabbitmq.message.delivery_tag"]),
            "destination": True},
        "process is a root span": True,
        "links on process": 1,
        "worker log line carries the span": True,
        "enabled lines": [1, 1],
        "each process has its own instance ID": True,
    })


def orphans():
    """Work outside a request or job (startup checks, health checks, lease
    renewals) makes no client span: each would be a trace of its own."""
    found = sorted({s["name"] for s in receiver.snapshot()[0]
                    if s["kind"] == SPAN_KIND_CLIENT and not s["parent_span_id"]})
    if found:
        problems.append(f"client spans without a parent: {found}")
    return found


proxy = None


def dependencies():
    global proxy
    proxy = RefusingProxy()
    receiver.reset()
    env = {
        **FAST_EXPORT,
        "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint,
        "OTEL_SDK_DISABLED": "false",
        "OTEL_TRACES_SAMPLER_ARG": "1.0",
        # Go and Rust name this setting differently.
        "DATABASE_MAX_CONNS": "7",
        "DATABASE_MAX_CONNECTIONS": "7",
        "GOOGLE_CLIENT_ID": "contract",
        "GOOGLE_CLIENT_SECRET": "contract-secret",
        "HTTPS_PROXY": proxy.url,
        "COOKIE_SECURE": "false",
        "REQUIRE_EMAIL_VERIFICATION": "false",
    }
    app = started("dependencies", env)
    if app is None:
        return {}
    app.env = env
    scenarios = {
        "postgres": postgres, "http": outgoing_http, "storage": storage, "redis": redis_cache, "search": search,
        "jobs": jobs,
    }
    results = {name: scenarios[name](app) for name in options.dependencies}
    app.stop()
    results["client spans without a parent"] = orphans()
    return results


def main():
    scenario = {
        "exporting": exporting, "absent": absent, "store-errors": store_errors,
        "store-recovery": store_recovery, "dependencies": dependencies,
    }[options.mode]
    results = scenario()
    print(json.dumps(results, indent=2, sort_keys=True))
    for line in problems:
        print(line, file=sys.stderr)
    return 1 if problems else 0


sys.exit(main())
