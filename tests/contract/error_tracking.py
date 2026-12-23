"""Checks error-tracking:sentry of one generated app from the outside: what a
fake Sentry ingest endpoint inside this script receives, the app's stdout, and
its HTTP responses. It prints a summary that must be identical for every stack.

Usage: error_tracking.py [OPTIONS] PORT -- COMMAND...
       error_tracking.py --jobs --worker COMMAND --scheduler COMMAND
                         --stop-queue COMMAND PORT

COMMAND starts the app. It must read its listen port from HTTP_PORT or PORT,
which are both set to PORT, and its DSN from SENTRY_DSN.

Options:
  --panic PATH       a POST route that puts its JSON body into the event's
                     context, with the Sentry SDK, and then panics or throws.
  --error PATH       a GET route that fails with an unexpected error: it answers
                     500 with the code internal_error.
  --deliberate PATH  a GET route that answers 500 on purpose, without an error.
  --probe PATH       a cheap route that answers 200 once the app is ready.
  --traces           the app also has the observability feature: a fake OTLP
                     receiver (otlp.py) runs too, and events must carry the
                     trace ID of the request.

With --jobs it checks the worker and the scheduler of an app that also has
observability and a running queue. The app's copy must fail each heartbeat job
with an error first and with a panic when it is retried, and the job's payload
must hold the text of PLANTED_PAYLOAD. --stop-queue stops the queue, so that a
scheduled run fails.

Everything listens on 127.0.0.1, so the run is hermetic.
"""

import argparse
import collections
import http.client
import json
import os
import shlex
import signal
import subprocess
import sys
import threading
import time
import uuid

from ingest import Ingest
from otlp import Receiver

FEATURE = "error-tracking:sentry"
TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736"
TRACEPARENT = f"00-{TRACE_ID}-00f067aa0ba902b7-01"
ENVIRONMENT = "staging"
PLANTED = f"planted-{uuid.uuid4().hex}-credential"
CLIENT = "203.0.113.7"
PLANTED_PAYLOAD = "planted-job-payload"
JOB_TYPE = "system.heartbeat"
# Time without an event after which an app that should send nothing is believed.
QUIET = 1.5
# Everything a client may send for errors alone. Transactions, spans, sessions,
# logs, metrics, profiles, and replays must stay off.
ALLOWED_ITEMS = {"event", "client_report"}

split = sys.argv.index("--") if "--" in sys.argv else len(sys.argv)
parser = argparse.ArgumentParser()
parser.add_argument("--panic")
parser.add_argument("--error")
parser.add_argument("--deliberate")
parser.add_argument("--probe")
parser.add_argument("--traces", action="store_true")
parser.add_argument("--jobs", action="store_true")
parser.add_argument("--worker")
parser.add_argument("--scheduler")
parser.add_argument("--stop-queue")
parser.add_argument("port", type=int)
options = parser.parse_args(sys.argv[1:split])
PORT = options.port
COMMAND = sys.argv[split + 1 :]
problems = []
ingest = Ingest(problems)
receiver = Receiver(problems)


class App:
    """A running app whose stdout and stderr lines are kept."""

    def __init__(self, command=None, **env):
        settings = {
            **os.environ,
            "HTTP_PORT": str(PORT),
            "PORT": str(PORT),
            "APP_ENV": ENVIRONMENT,
            "TRUSTED_PROXIES": "127.0.0.1",
            **env,
        }
        if options.traces or options.jobs:
            settings |= {
                "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint,
                "OTEL_BSP_SCHEDULE_DELAY": "100",
                "OTEL_METRIC_EXPORT_INTERVAL": "300",
            }
        self.process = subprocess.Popen(
            command or COMMAND, env=settings, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
            start_new_session=True,
        )
        self.lines = []
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        for line in self.process.stdout:
            try:
                record = json.loads(line)
            except ValueError:
                record = None
            self.lines.append(record if isinstance(record, dict) else {"msg": line.rstrip("\n")})

    def ready(self):
        for _ in range(150):
            if self.process.poll() is not None:
                return False
            try:
                if call("GET", options.probe)[0] == 200:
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
            problems.append("the app did not stop within 20 seconds of SIGTERM")
            os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait()
        self.reader.join(timeout=5)

    def messages(self, msg):
        return [line for line in self.lines if line.get("msg") == msg]


def call(method, path, headers=None, body=None):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=15)
    connection.request(method, path, body=body, headers=headers or {})
    response = connection.getresponse()
    raw = response.read()
    return response.status, response.getheader("X-Request-ID"), raw


def started(name, env):
    app = App(**env)
    if app.ready():
        return app
    app.stop()
    problems.append(f"{name}: app did not become ready: {[line.get('msg') for line in app.lines[-10:]]}")
    return None


def cause_panic():
    """Panics with a secret in every place a request can carry one."""
    headers = {
        "Authorization": f"Bearer {PLANTED}",
        "Cookie": f"session={PLANTED}",
        "X-Api-Key": PLANTED,
        "Proxy-Authorization": f"Basic {PLANTED}",
        "X-Forwarded-For": CLIENT,
        "Content-Type": "application/json",
        "traceparent": TRACEPARENT,
    }
    body = {
        "note": "kept",
        "Authorization": PLANTED,
        "Profile": {"PassWord": PLANTED, "Nested": [{"Refresh_Token": PLANTED, "api-key": PLANTED}]},
    }
    path = f"{options.panic}?token={PLANTED}"
    return call("POST", path, headers, json.dumps(body).encode())


def expect(name, checks):
    """Records every check that is not True, and returns them all."""
    for check, passed in checks.items():
        if passed is not True:
            problems.append(f"{name}: {check}: {passed}")
    return {check: passed is True for check, passed in checks.items()}


def silent_without_dsn():
    """No DSN: nothing leaves the process, wherever it would go."""
    ingest.reset()
    proxies = {name: ingest.url for name in ("HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy")}
    # NODE_USE_ENV_PROXY makes Node.js honour them too.
    app = started("without a DSN", {**proxies, "SENTRY_DSN": "", "NODE_USE_ENV_PROXY": "1", "NO_PROXY": "127.0.0.1"})
    if app is None:
        return "not ready"
    panicked, _, _ = cause_panic()
    failed, _, _ = call("GET", options.error)
    time.sleep(QUIET)
    app.stop()
    disabled = app.messages("error tracking disabled")
    features = [line.get("features", "").split(",") for line in app.messages("server started")]
    return expect(
        "without a DSN",
        {
            "answers 500": (panicked, failed) == (500, 500) or (panicked, failed),
            "requests sent": not ingest.requests or ingest.requests,
            "one disabled line": len(disabled) == 1 or disabled,
            "its level is info": bool(disabled) and disabled[0].get("level") == "info",
            "its reason names SENTRY_DSN": bool(disabled) and "SENTRY_DSN" in str(disabled[0].get("reason")),
            "features lists the feature": bool(features) and FEATURE in features[0] or features,
        },
    )


def invalid_dsn():
    """A DSN that cannot be parsed stops the app, without printing it."""
    app = App(SENTRY_DSN=f"not-a-dsn-{PLANTED}")
    try:
        status = app.process.wait(timeout=30)
    except subprocess.TimeoutExpired:
        status = None
    app.stop()
    output = "\n".join(json.dumps(line) for line in app.lines)
    return expect(
        "invalid DSN",
        {
            "the app stops": status not in (None, 0) or status,
            "the error names SENTRY_DSN": "SENTRY_DSN" in output or output[-400:],
            "the value is not printed": PLANTED not in output,
        },
    )


def exception(event):
    """The outermost exception: the last one, as the protocol orders them."""
    values = event.get("exception") or {}
    values = values.get("values", []) if isinstance(values, dict) else values
    return values[-1] if values else {}


def check_event(name, app, item, request_id, method, route):
    event = item["payload"]
    versions = {line["version"] for line in app.lines if "version" in line}
    tags = event.get("tags") or {}
    tags = dict(tags) if isinstance(tags, list) else tags
    frames = (exception(event).get("stacktrace") or {}).get("frames") or []
    trace = (event.get("contexts") or {}).get("trace")
    log_traces = {line.get("trace_id") for line in app.lines if line.get("request_id") == request_id}
    checks = {
        "release is the app version": {event.get("release")} == versions or (event.get("release"), versions),
        "environment is APP_ENV": event.get("environment") == ENVIRONMENT or event.get("environment"),
        "has a stack": len(frames) > 0,
        "request_id tag": tags.get("request_id") == request_id or tags,
        "http.route tag": tags.get("http.route") == route or tags,
        "http.request.method tag": tags.get("http.request.method") == method or tags,
        "no user": not event.get("user") or event.get("user"),
        "no request headers, cookies, query, or body": not (
            set(event.get("request") or {}) & {"headers", "cookies", "query_string", "data", "env"}
        )
        or event.get("request"),
    }
    if options.traces:
        checks["trace ID is the request's"] = bool(trace) and trace.get("trace_id") == TRACE_ID or trace
        checks["log lines carry the same trace ID"] = log_traces == {TRACE_ID} or log_traces
        sampling = item["envelope"].get("trace") or {}
        checks["envelope trace ID agrees"] = sampling.get("trace_id") in (None, TRACE_ID) or sampling
    else:
        # A made-up ID would point at a trace that does not exist.
        checks["no trace ID"] = not (trace or {}).get("trace_id") or trace
    return expect(name, checks)


def reporting():
    """With a DSN: one event per panic and per unexpected error, nothing else."""
    ingest.reset()
    receiver.reset()
    app = started("with a DSN", {"SENTRY_DSN": ingest.dsn})
    if app is None:
        return "not ready"
    summary = {}

    statuses = [call("GET", path)[0] for path in ("/api/v1/does-not-exist", options.deliberate)]
    events = ingest.wait(0, QUIET)
    summary["not reported"] = expect(
        "not reported", {"404 and deliberate 500": (statuses, len(events)) == ([404, 500], 0) or (statuses, events)}
    )

    _, request_id, body = cause_panic()
    events = ingest.wait(1, QUIET)
    summary["panic events"] = len(events)
    if len(events) != 1:
        problems.append(f"panic: want one event, got {len(events)}: {json.dumps([e['payload'] for e in events])[:2000]}")
    if events:
        event = events[0]["payload"]
        summary["panic"] = check_event("panic", app, events[0], request_id, "POST", options.panic)
        extra = json.dumps({"contexts": event.get("contexts"), "extra": event.get("extra")})
        summary["panic context"] = expect(
            "panic context",
            {
                "keeps ordinary keys": '"kept"' in extra or extra[:1000],
                "censors secret keys": extra.count("[REDACTED]") == 3 or extra[:1000],
                "drops credential headers": '"Authorization"' not in extra,
            },
        )
        summary["event_id not in the response"] = event["event_id"] not in body.decode()

    ingest.reset()
    _, request_id, _ = call("GET", options.error, {"traceparent": TRACEPARENT})
    events = ingest.wait(1, QUIET)
    summary["error events"] = len(events)
    if len(events) != 1:
        problems.append(f"error: want one event, got {len(events)}: {json.dumps([e['payload'] for e in events])[:2000]}")
    if events:
        summary["error"] = check_event("error", app, events[0], request_id, "GET", options.error)

    # A panic right before SIGTERM must still be delivered.
    ingest.reset()
    cause_panic()
    app.stop()
    summary["events flushed on shutdown"] = len(ingest.events())
    if len(ingest.events()) != 1:
        problems.append(f"shutdown: want one event, got {len(ingest.events())}")

    enabled = app.messages("error tracking enabled")
    output = json.dumps(app.lines)
    summary["process"] = expect(
        "with a DSN",
        {
            "one enabled line": len(enabled) == 1 or enabled,
            "the DSN is not logged": ingest.dsn not in output,
            "only error items": ingest.kinds <= ALLOWED_ITEMS or sorted(ingest.kinds),
            "no planted secret": not ingest.contains(PLANTED),
            "no client address": not ingest.contains(CLIENT),
        },
    )

    if options.traces:
        spans, _, _ = receiver.snapshot()
        reported = [span["name"] for span in spans if "envelope" in json.dumps(span)]
        servers = [span for span in spans if span["trace_id"] == TRACE_ID and span["attributes"].get("http.route") == options.panic]
        summary["traces"] = expect(
            "traces",
            {
                "the panicking requests are still exported": len(servers) >= 2 or len(servers),
                "Sentry's own requests are not traced": not reported or reported,
            },
        )
    return summary


def tags_of(event):
    tags = event.get("tags") or {}
    return dict(tags) if isinstance(tags, list) else tags


def trace_of(event):
    return ((event.get("contexts") or {}).get("trace") or {}).get("trace_id")


def until(condition, timeout=60):
    deadline = time.monotonic() + timeout
    while not condition() and time.monotonic() < deadline:
        time.sleep(0.1)
    return condition()


def job_processes(dsn):
    # Go and Rust name the schedule differently. One retry shows both attempts.
    env = {
        "SENTRY_DSN": dsn, "SCHEDULER_HEARTBEAT": "@every 1s", "SCHEDULER_INTERVAL_SECONDS": "1",
        "RABBITMQ_MAX_RETRIES": "1", "OTEL_TRACES_SAMPLER_ARG": "1.0",
    }
    return App([options.worker], **env), App([options.scheduler], **env)


def failures(worker):
    return [line for line in worker.lines if str(line.get("msg")).startswith("job failed")]


def silent_jobs():
    """No DSN: jobs fail, and nothing is sent."""
    ingest.reset()
    worker, scheduler = job_processes("")
    failed = until(lambda: len(failures(worker)) >= 2)
    time.sleep(QUIET)
    scheduler.stop()
    worker.stop()
    return expect("jobs without a DSN", {
        "jobs failed": failed or worker.lines[-5:],
        "requests sent": not ingest.requests or ingest.requests,
    })


def failing_jobs():
    """One event for each failed attempt, and for each failed scheduled run."""
    ingest.reset()
    worker, scheduler = job_processes(ingest.dsn)
    until(lambda: {tags_of(e["payload"]).get("app.job.attempt") for e in ingest.events()} >= {"0", "1"})
    # The worker first: the scheduler goes on alone.
    worker.stop()
    events = [item["payload"] for item in ingest.wait(0, QUIET)]
    failed = failures(worker)
    # The Rust SDK leaves the level out when it is the default, error.
    kinds = {(tags_of(event).get("app.job.attempt"), event.get("level", "error")) for event in events}
    results = {"jobs": expect("failed jobs", {
        "one event per failed attempt": len(events) == len(failed) >= 2 or (len(events), failed),
        "an error, then a panic": kinds == {("0", "error"), ("1", "fatal")} or kinds,
        "app.job.type tag": {tags_of(event).get("app.job.type") for event in events} == {JOB_TYPE},
        "transaction is the job type": {event.get("transaction") for event in events} == {JOB_TYPE},
        "trace IDs are the jobs'": collections.Counter(map(trace_of, events))
        == collections.Counter(line.get("trace_id") for line in failed) or [trace_of(event) for event in events],
        "no request tags": not any("request_id" in tags_of(event) for event in events),
        "release and environment": {(event.get("release"), event.get("environment")) for event in events}
        == {(line["version"], ENVIRONMENT) for line in failed},
    })}

    ingest.reset()
    subprocess.run(shlex.split(options.stop_queue), check=True, stdout=subprocess.DEVNULL)
    ingest.wait(1, QUIET)
    # The Rust scheduler stops at the first failed run; Go logs each and goes on.
    stopped = scheduler.process.poll() is not None
    scheduler.stop()
    events = [item["payload"] for item in ingest.events()]
    runs = 1 if stopped else len(scheduler.messages("scheduled run failed"))
    traces = [trace_of(event) for event in events]
    results["scheduled runs"] = expect("failed scheduled runs", {
        "one event per failed run": len(events) == runs >= 1 or (len(events), runs, scheduler.lines[-5:]),
        "tags": {(tags_of(e).get("app.job.type"), tags_of(e).get("app.job.attempt")) for e in events} == {(JOB_TYPE, "0")},
        "each has the trace ID of its run": len(set(traces)) == len(events) and None not in traces or traces,
    })
    exported, _, _ = receiver.snapshot()
    named = {span["trace_id"] for span in exported if span["name"] == f"run {JOB_TYPE}"}
    results["process"] = expect("jobs", {
        "the runs' traces are exported": set(traces) <= named or (traces, named),
        "one enabled line each": [len(app.messages("error tracking enabled")) for app in (worker, scheduler)] == [1, 1],
        "only error items": ingest.kinds <= ALLOWED_ITEMS or sorted(ingest.kinds),
        "no payload": not ingest.contains(PLANTED_PAYLOAD),
    })
    return results


def main():
    results = {"without a DSN": silent_jobs(), "with a DSN": failing_jobs()} if options.jobs else {
        "without a DSN": silent_without_dsn(),
        "invalid DSN": invalid_dsn(),
        "with a DSN": reporting(),
    }
    print(json.dumps(results, indent=2, sort_keys=True))
    for line in problems:
        print(line, file=sys.stderr)
    return 1 if problems else 0


sys.exit(main())
