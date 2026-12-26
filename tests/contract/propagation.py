"""Checks that one request through a workspace's web app is one trace that
spans web and API, that a third party never sees that trace, and that the web
app exports what is pending when it is stopped. It also checks that this web app, like
every one in a workspace, asks search engines not to list it.

Usage: propagation.py WEB_DIR API_DIR

WEB_DIR and API_DIR hold the built apps, each started with ./serve. The web app
must serve /api/contract/wrapped (a withApi Route Handler) and
/api/contract/plain (one without withApi, like the auth BFF's). Both fetch
API_URL/api/v1/ping and then THIRD_PARTY_URL. The run is hermetic: the OTLP
receiver and the third party listen on 127.0.0.1.
"""

import http.client
import http.server
import json
import os
import signal
import subprocess
import sys
import threading
import time

import search_visibility
from otlp import Receiver

WEB_DIR, API_DIR = sys.argv[1:]
WEB_PORT = int(os.environ.get("WEB_PORT", "18095"))
API_PORT = int(os.environ.get("API_PORT", "18096"))
TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736"
PARENT_SPAN_ID = "00f067aa0ba902b7"
TRACE_HEADERS = ("traceparent", "tracestate", "baggage")
SPAN_KIND_SERVER = 2
# Next.js traces its own startup, outside any request, as traces of one span.
STARTUP_SPANS = {"load instrumentation module", "register instrumentation", "load route module"}
problems = []


class ThirdParty(http.server.BaseHTTPRequestHandler):
    """An origin that is not the API; it keeps the headers it receives."""

    requests = []

    def do_GET(self):
        self.requests.append(dict(self.headers))
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


def get(port, path, headers=None):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
    connection.request("GET", path, headers=headers or {})
    response = connection.getresponse()
    response.read()
    return response.status


def start(directory, service, port, probe, **env):
    settings = {
        **os.environ,
        "APP_ENV": "staging",
        "HOSTNAME": "127.0.0.1",
        "HTTP_PORT": str(port),
        "PORT": str(port),
        "OTEL_SERVICE_NAME": service,
        "OTEL_EXPORTER_OTLP_ENDPOINT": receiver.endpoint,
        "OTEL_BSP_SCHEDULE_DELAY": "100",
        **env,
    }
    process = subprocess.Popen(["./serve"], cwd=directory, env=settings, stdout=sys.stderr, start_new_session=True)
    for _ in range(150):
        try:
            if get(port, probe) == 200:
                return process
        except OSError:
            pass
        if process.poll() is not None:
            break
        time.sleep(0.2)
    stop(process)
    sys.exit(f"{service} did not become ready")


def stop(process):
    if process.poll() is None:
        process.send_signal(signal.SIGTERM)
    try:
        process.wait(timeout=15)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)


def one_trace(path, headers):
    """Sends one request and checks the spans that arrive because of it."""
    receiver.reset()
    ThirdParty.requests.clear()
    status = get(WEB_PORT, path, headers)

    def api_span(spans, _):
        return next((s for s in spans if s["resource"].get("service.name") == "api" and s["kind"] == SPAN_KIND_SERVER), None)

    api = receiver.wait(api_span)
    # The web spans above the API's end later: wait until the batch is in.
    time.sleep(1)
    spans = [
        span for span in receiver.snapshot()[0] if span["parent_span_id"] or span["name"] not in STARTUP_SPANS
    ]
    by_id = {span["span_id"]: span for span in spans}
    ancestors = []
    parent = api and api["parent_span_id"]
    while parent in by_id:
        ancestors.append(by_id[parent])
        parent = by_id[parent]["parent_span_id"]
    result = {
        "status": status,
        "traces": len({span["trace_id"] for span in spans}),
        "services": sorted({str(span["resource"].get("service.name")) for span in spans}),
        "api span": api and api["name"],
        "api span is below a web span": bool(ancestors)
        and all(span["resource"].get("service.name") == "web" for span in ancestors),
        "trace starts at": "the caller" if parent == PARENT_SPAN_ID and api["trace_id"] == TRACE_ID
        else "the web app" if parent == "" else parent,
        "third party called": len(ThirdParty.requests),
        "trace headers sent to the third party": sorted(
            name for request in ThirdParty.requests for name in map(str.lower, request) if name in TRACE_HEADERS
        ),
    }
    wanted = {
        "status": 200,
        "traces": 1,
        "services": ["api", "web"],
        "api span": "GET /api/v1/ping",
        "api span is below a web span": True,
        "trace starts at": "the caller" if headers else "the web app",
        "third party called": 1,
        "trace headers sent to the third party": [],
    }
    if result != wanted:
        problems.append(f"{path} {headers}: {result}, want {wanted}, spans {[(s['name'], s['trace_id'][:6]) for s in spans]}")
    return result


def flushed_on_shutdown():
    """Stops a web app that would otherwise export in a minute."""
    receiver.reset()
    process = start(WEB_DIR, "web", WEB_PORT, "/api/health", OTEL_BSP_SCHEDULE_DELAY="60000")
    try:
        get(WEB_PORT, "/api/v1/unknown")
        early = len(receiver.snapshot()[0])
    finally:
        stop(process)
    spans, metrics, _ = receiver.snapshot()
    result = {"spans before SIGTERM": early, "spans flushed": bool(spans), "metrics flushed": bool(metrics)}
    if result != {"spans before SIGTERM": 0, "spans flushed": True, "metrics flushed": True}:
        problems.append(f"SIGTERM: {result}")
    return result


receiver = Receiver(problems)
third_party = http.server.ThreadingHTTPServer(("127.0.0.1", 0), ThirdParty)
threading.Thread(target=third_party.serve_forever, daemon=True).start()

processes = []
try:
    processes.append(start(API_DIR, "api", API_PORT, "/healthz"))
    processes.append(
        start(
            WEB_DIR, "web", WEB_PORT, "/api/health",
            API_URL=f"http://127.0.0.1:{API_PORT}",
            THIRD_PARTY_URL=f"http://127.0.0.1:{third_party.server_address[1]}/",
        )
    )
    caller = {"traceparent": f"00-{TRACE_ID}-{PARENT_SPAN_ID}-01"}
    results = {
        f"{path}, {name}": one_trace(path, headers)
        for path in ("/api/contract/wrapped", "/api/contract/plain")
        for name, headers in (("no traceparent", {}), ("incoming traceparent", caller))
    }
    # This is the one workspace whose web app CI builds and runs, and such an app is
    # private by default, so its search visibility is checked here too.
    problems += search_visibility.problems(f"http://127.0.0.1:{WEB_PORT}", "private")
finally:
    for process in processes:
        stop(process)

results["SIGTERM"] = flushed_on_shutdown()

print(json.dumps(results, indent=2))
for line in problems:
    print(line, file=sys.stderr)
sys.exit(1 if problems else 0)
